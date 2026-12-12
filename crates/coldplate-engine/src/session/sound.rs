use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AudioFilter, Event, SoundSource};
use coldplate_proto::octo::LedController;

use super::{DeviceError, Outcome, Port, Session};
use crate::audio::{self, Frame};

const SOUND_EVERY: Duration = Duration::from_millis(32);
const QUIET_EVERY: Duration = Duration::from_millis(620);
const QUIET_AFTER: u32 = 49;
const RETRY_AFTER: Duration = Duration::from_secs(5);
const HEARD_FOR: Duration = Duration::from_millis(250);

type Levels = [u8; LedController::COUNT];

#[derive(Debug, Default)]
pub(super) struct Sound {
    next: Option<Instant>,
    quiet: u32,
    lit: bool,
    failed: bool,
}

fn levels_of(sources: &[SoundSource], frame: Option<&Frame>, filters: &[AudioFilter]) -> Levels {
    let mut levels = [0; LedController::COUNT];
    let Some(frame) = frame else {
        return levels;
    };
    for (level, source) in levels.iter_mut().zip(sources) {
        *level = match source {
            SoundSource::None => 0,
            SoundSource::Both => audio::volume_byte(frame.both),
            SoundSource::Left => audio::volume_byte(frame.left),
            SoundSource::Right => audio::volume_byte(frame.right),
            SoundSource::Filter(id) => filters
                .iter()
                .find(|filter| filter.id == *id)
                .map_or(0, |filter| {
                    audio::filter_byte(audio::filter_level(filter, &frame.bands))
                }),
        };
    }
    levels
}

impl Session {
    pub(super) fn sound_sources(&self) -> Vec<SoundSource> {
        let chosen = self
            .device
            .as_ref()
            .and_then(|device| self.config.sound_sources.get(&device.info.serial));
        LedController::all()
            .map(|controller| {
                chosen
                    .and_then(|chosen| chosen.get(&(controller.number() as u8)).copied())
                    .unwrap_or_default()
            })
            .collect()
    }

    pub(super) fn sound_sources_event(&self) -> Event {
        Event::SoundSources {
            sources: self.sound_sources(),
        }
    }

    fn sound_heard(&self) -> Option<Vec<SoundSource>> {
        let device = self.device.as_ref()?;
        if !self.config.service.audio.enabled
            || self.config.service.safe_mode
            || self.asleep
            || self.standing_by
        {
            return None;
        }
        let mut sources = self.sound_sources();
        let mut any = false;
        for (controller, source) in LedController::all().zip(&mut sources) {
            let record = device.settings.led_record(controller);
            if !record.present()
                || !record
                    .known_effect()
                    .is_some_and(|effect| effect.follows_sound())
            {
                *source = SoundSource::None;
            }
            any |= *source != SoundSource::None;
        }
        any.then_some(sources)
    }

    pub fn sound_due(&self) -> Option<Instant> {
        if self.sound_heard().is_some() {
            Some(self.sound.next.unwrap_or_else(Instant::now))
        } else {
            self.sound.lit.then(Instant::now)
        }
    }

    pub fn send_sound(
        &mut self,
        heard: Option<(&Frame, Instant)>,
        port: &mut dyn Port,
        now: Instant,
    ) {
        let Some(sources) = self.sound_heard() else {
            self.let_go_of_sound(port);
            return;
        };
        let frame = heard
            .filter(|(_, at)| now.saturating_duration_since(*at) <= HEARD_FOR)
            .map(|(frame, _)| frame);
        let levels = levels_of(&sources, frame, &self.config.service.audio.filters);
        let loud = levels.iter().any(|level| *level > 0);
        let quiet = self.sound.quiet >= QUIET_AFTER;
        if self
            .sound
            .next
            .is_some_and(|next| now < next && !(loud && quiet))
        {
            return;
        }
        if let Err(error) = port.send_sound(&levels) {
            if !self.sound.failed {
                self.note_sound_error(&error);
            }
            self.sound.failed = true;
            self.sound.quiet = 0;
            self.sound.next = Some(now + RETRY_AFTER);
            return;
        }
        self.sound.failed = false;
        self.sound.quiet = if loud {
            0
        } else {
            self.sound.quiet.saturating_add(1)
        };
        self.sound.lit = loud;
        let every = if self.sound.quiet >= QUIET_AFTER {
            QUIET_EVERY
        } else {
            SOUND_EVERY
        };
        let from = self
            .sound
            .next
            .filter(|next| *next <= now && now < *next + every)
            .unwrap_or(now);
        self.sound.next = Some(from + every);
    }

    fn note_sound_error(&self, error: &DeviceError) {
        // i18n: event log, {0} is the USB error
        self.note(&trf(
            "Could not send sound levels to the OCTO. {0}",
            &[error],
        ));
    }

    pub(super) fn let_go_of_sound(&mut self, port: &mut dyn Port) {
        if std::mem::take(&mut self.sound).lit
            && let Err(error) = port.send_sound(&[0; LedController::COUNT])
        {
            self.note_sound_error(&error);
        }
    }

    pub(super) fn set_sound_source(&mut self, led: u8, source: SoundSource) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        if LedController::from_number(usize::from(led)).is_none() {
            // i18n: {0} is the number the request named
            return Outcome::failed(trf("There is no LED controller {0}.", &[&led]));
        }
        if let SoundSource::Filter(id) = source
            && !self
                .config
                .service
                .audio
                .filters
                .iter()
                .any(|filter| filter.id == id)
        {
            return Outcome::failed(tr(
                "This filter is not in the audio analysis. Choose another source.",
            ));
        }
        let serial = device.info.serial.clone();
        let mut changed = self.config.clone();
        let sources = changed.sound_sources.entry(serial.clone()).or_default();
        if source == SoundSource::default() {
            sources.remove(&led);
        } else {
            sources.insert(led, source);
        }
        if sources.is_empty() {
            changed.sound_sources.remove(&serial);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        Outcome::done(vec![self.sound_sources_event()])
    }
}
