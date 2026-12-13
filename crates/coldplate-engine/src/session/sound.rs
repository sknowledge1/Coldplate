use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AudioFilter, Event, SoundSource};
use coldplate_proto::octo::{Effect, LedController};

use super::{DeviceError, Outcome, Port, Session};
use crate::audio::{self, Frame};
use crate::config::SoundInputs;

const SOUND_EVERY: Duration = Duration::from_millis(32);
const QUIET_EVERY: Duration = Duration::from_millis(620);
const QUIET_AFTER: u32 = 49;
const RETRY_AFTER: Duration = Duration::from_secs(5);
const HEARD_FOR: Duration = Duration::from_millis(250);

type Levels = [[u8; 4]; LedController::COUNT];
type Controllers = [Option<(Effect, SoundInputs)>; LedController::COUNT];

#[derive(Debug, Default)]
pub(super) struct Sound {
    next: Option<Instant>,
    quiet: u32,
    lit: bool,
    failed: bool,
    response: Response,
}

#[derive(Debug, Default)]
struct Response {
    gain: f64,
    filters: BTreeMap<u32, (u8, Instant)>,
}

impl Response {
    fn levels(
        &mut self,
        controllers: &Controllers,
        frame: Option<&Frame>,
        filters: &[AudioFilter],
        now: Instant,
    ) -> Levels {
        let mut levels = [[0; 4]; LedController::COUNT];
        let Some(frame) = frame else {
            *self = Self::default();
            return levels;
        };
        let mut heard = false;
        let mut volume = |peak| {
            let level = audio::volume_byte(peak);
            heard |= level != 0;
            [((0.65 + self.gain) * f64::from(level)).round() as u8, level]
        };
        self.filters
            .retain(|id, _| filters.iter().any(|f| f.id == *id));
        for (bytes, controller) in levels.iter_mut().zip(controllers) {
            let Some((effect, inputs)) = controller else {
                continue;
            };
            for &slot in effect.sound_slots() {
                let [pulse, level] = match inputs.0[slot] {
                    SoundSource::None => continue,
                    SoundSource::Both => volume(frame.both),
                    SoundSource::Left => volume(frame.left),
                    SoundSource::Right => volume(frame.right),
                    SoundSource::Filter(id) => {
                        let Some(filter) = filters.iter().find(|filter| filter.id == id) else {
                            continue;
                        };
                        let level = audio::filter_byte(audio::filter_level(filter, &frame.bands));
                        let (previous, until) = self.filters.entry(id).or_insert((0, now));
                        if previous.abs_diff(level) >= 20 {
                            *until = now + Duration::from_millis(160);
                        }
                        *previous = level;
                        [if now < *until { 255 } else { 0 }, level]
                    }
                };
                match effect {
                    Effect::SoundBars => bytes[slot] = level,
                    Effect::SoundShift => bytes[slot..slot + 2].copy_from_slice(&[pulse, level]),
                    _ => bytes[slot] = pulse,
                }
            }
        }
        if heard {
            self.gain = (self.gain + 0.005).min(0.75);
        } else {
            self.gain = (self.gain - 0.001).max(0.0);
        }
        levels
    }
}

impl Session {
    fn sound_sources(&self) -> [SoundInputs; LedController::COUNT] {
        let chosen = self
            .device
            .as_ref()
            .and_then(|device| self.config.sound_sources.get(&device.info.serial));
        std::array::from_fn(|i| {
            chosen
                .and_then(|map| map.get(&((i + 1) as u8)).copied())
                .unwrap_or_default()
        })
    }

    pub(super) fn sound_sources_event(&self) -> Event {
        let inputs = self.sound_sources();
        Event::SoundSources {
            sources: inputs.iter().map(|i| i.0[0]).collect(),
            extra: inputs
                .iter()
                .map(|SoundInputs([_, b, c, d])| [*b, *c, *d])
                .collect(),
        }
    }

    fn sound_heard(&self) -> Option<Controllers> {
        let device = self.device.as_ref()?;
        if !self.config.service.audio.enabled
            || self.config.service.safe_mode
            || self.asleep
            || self.standing_by
        {
            return None;
        }
        let mut active = [None; LedController::COUNT];
        for (controller, sources) in LedController::all().zip(self.sound_sources()) {
            let record = device.settings.led_record(controller);
            if let Some(effect) = record.known_effect()
                && effect
                    .sound_slots()
                    .iter()
                    .any(|&slot| sources.0[slot] != SoundSource::None)
            {
                active[controller.index()] = Some((effect, sources));
            }
        }
        active.iter().any(Option::is_some).then_some(active)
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
        let quiet = self.sound.quiet >= QUIET_AFTER;
        if !quiet && self.sound.next.is_some_and(|next| now < next) {
            return;
        }
        let levels =
            self.sound
                .response
                .levels(&sources, frame, &self.config.service.audio.filters, now);
        let loud = levels.as_flattened().iter().any(|level| *level > 0);
        if self.sound.next.is_some_and(|next| now < next && !loud) {
            return;
        }
        #[expect(
            clippy::disallowed_methods,
            reason = "sound levels for the LED controllers"
        )]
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

    #[expect(
        clippy::disallowed_methods,
        reason = "sound levels set to zero when the effect is let go"
    )]
    pub(super) fn let_go_of_sound(&mut self, port: &mut dyn Port) {
        if std::mem::take(&mut self.sound).lit
            && let Err(error) = port.send_sound(&[[0; 4]; LedController::COUNT])
        {
            self.note_sound_error(&error);
        }
    }

    pub(super) fn set_sound_source(&mut self, led: u8, slot: u8, source: SoundSource) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        if let Some(controller) = LedController::from_number(usize::from(led)) {
            if slot != 0
                && !device
                    .settings
                    .led_record(controller)
                    .known_effect()
                    .is_some_and(|effect| effect.sound_slots().contains(&usize::from(slot)))
            {
                return Outcome::failed(tr("This sound effect has no such input."));
            }
        } else {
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
        let inputs = sources.entry(led).or_default();
        inputs.0[usize::from(slot)] = source;
        if *inputs == SoundInputs::default() {
            sources.remove(&led);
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
