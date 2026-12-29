use std::time::Duration;

use coldplate_device::octo::parse_serial;
use coldplate_ipc::i18n::{trf, trn};
use coldplate_ipc::{Deed, Event, OctoChoice, OverrideReset, Unfed};
use coldplate_proto::octo::{
    FIRST_STRIP_CHANNEL, Fan, FanMode, OVERRIDE_CHANNELS, Override, Setting, Status, USB_PRODUCT_ID,
};
use coldplate_proto::versions::OCTO_OVERRIDE_FROM;

use super::{
    Config, Device, Instant, OctoBinding, Outcome, Port, SOFTWARE_SOURCE_FIRST, Session, State, tr,
};

const RESET_WAIT: Duration = Duration::from_secs(3);

fn untargeted(config: &Config) -> bool {
    config.software_sensors.iter().any(Option::is_some)
        || !config.play.overrides.is_empty()
        || config
            .play
            .profiles
            .profiles
            .iter()
            .flat_map(|p| &p.actions)
            .chain(config.play.hotkeys.iter().flat_map(|h| &h.actions))
            .any(|action| matches!(action, Deed::DeviceProfile { serial, .. } if serial.is_empty()))
}

pub(super) fn initial(config: &Config, state: &State) -> OctoChoice {
    let history = &state.stored.devices;
    let selected = match &config.service.octo {
        Some(serial) => parse_serial(serial).ok(),
        None if history.len() == 1 => history.keys().next().and_then(|s| parse_serial(s).ok()),
        None => None,
    };
    OctoChoice {
        needs_choice: selected.is_none()
            && (config.service.octo.is_some()
                || !history.is_empty()
                || state.holds_settings()
                || !state.stored.alarms_off.is_empty()
                || untargeted(config)),
        selected,
        ..OctoChoice::default()
    }
}

impl Session {
    pub fn fix_octo(&mut self, serial: String) -> Result<(), String> {
        let serial = parse_serial(&serial)?;
        let choice = &mut self.octo_choice;
        choice.needs_choice = self
            .config
            .service
            .octo
            .as_ref()
            .or(choice.selected.as_ref())
            .is_some_and(|saved| *saved != serial);
        choice.selected = Some(serial);
        choice.fixed = true;
        Ok(())
    }

    pub(crate) fn instance_folders(&self, serial: &str) -> Option<coldplate_ipc::folders::Folders> {
        self.folders.octo_instance(serial)
    }

    pub(crate) fn show_instances(&mut self, serials: Vec<String>) -> Option<Event> {
        if self.octo_choice.separate == serials {
            return None;
        }
        self.octo_choice.separate = serials;
        Some(self.service_event())
    }

    pub(crate) fn separate_recovery(&self, serial: &str) -> bool {
        let Some(folders) = self.instance_folders(serial) else {
            return false;
        };
        if folders.root.join("enabled").is_file()
            || super::saves::Marker::new(&folders, serial).pending()
        {
            return true;
        }
        let state = State::load(Some(folders.state));
        state.holds_settings() || state.stored.alarms_off.contains_key(serial)
    }

    pub(crate) fn can_open_separately(&self, serial: &str) -> Result<(), String> {
        parse_serial(serial)?;
        let choice = &self.octo_choice;
        if choice.fixed
            || choice.needs_choice
            || self.octo_retry.is_some()
            || choice
                .selected
                .as_deref()
                .is_none_or(|selected| selected == serial)
        {
            return Err(tr("Choose a different primary OCTO first."));
        }
        self.can_release_octo(serial)
    }

    pub(super) fn can_release_octo(&self, serial: &str) -> Result<(), String> {
        if super::saves::Marker::new(&self.folders, serial).pending()
            || self.parked_saves.contains_key(serial)
            || self.held_saves.contains(serial)
            || self.state.stored.alarms_off.contains_key(serial)
        {
            return Err(tr(
                "Finish the pending save or alarm recovery on this OCTO first.",
            ));
        }
        Ok(())
    }

    pub(crate) fn octo_choice(&self) -> &OctoChoice {
        &self.octo_choice
    }

    pub(super) fn reviewed_choice(&self) -> OctoChoice {
        let mut choice = self.octo_choice.clone();
        choice.unsaved = self.octo_retry.is_some();
        choice.reset = self.reset_preview().filter(|_| !choice.fixed);
        if choice.fixed || !untargeted(&self.config) {
            return choice;
        }
        let play = &self.config.play;
        choice.fan_overrides = play
            .overrides
            .iter()
            .take(super::FIRST_STRIP_CHANNEL)
            .enumerate()
            .filter(|(_, rule)| !rule.is_none())
            .map(|(index, _)| (index + 1) as u8)
            .collect();
        let data = (
            &play.overrides,
            &self.config.software_sensors,
            &self.config.software_scaling,
            &play.profiles,
            &play.hotkeys,
        );
        if let Ok(bytes) = serde_json::to_vec(&data) {
            let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &bytes);
            choice.review = Some(coldplate_ipc::hex::encode(&hash.as_ref()[..16]));
        }
        choice
    }

    fn store_octo(&mut self, serial: String) -> Result<Event, String> {
        if let Some(path) = self.config_path.as_deref() {
            Config::save_octo(path, self.config.service.octo.as_deref(), &serial).map_err(
                |error| {
                    // i18n: {0} is a file, {1} what the system said went wrong
                    coldplate_ipc::i18n::trf("Cannot save {0}: {1}", &[&path.display(), &error])
                },
            )?;
        }
        self.config.service.octo = Some(serial.clone());
        self.octo_choice.selected = Some(serial);
        self.octo_choice.needs_choice = false;
        self.octo_retry = None;
        Ok(self.service_event())
    }

    pub(super) fn retry_octo(&mut self, now: Instant) -> Option<Event> {
        if now < self.octo_retry? {
            return None;
        }
        self.octo_retry = Some(now + Duration::from_secs(30));
        self.store_octo(self.octo_choice.selected.clone()?).ok()
    }

    pub(crate) fn claim_octo(&mut self, serial: &str) -> Result<Option<Event>, String> {
        let serial = parse_serial(serial)?;
        if self.octo_choice.needs_choice
            || self
                .octo_choice
                .selected
                .as_ref()
                .is_some_and(|s| *s != serial)
        {
            return Err(Self::other_octo());
        }
        if self.octo_choice.fixed || self.config.service.octo.as_ref() == Some(&serial) {
            return Ok(None);
        }
        self.octo_choice.selected = Some(serial.clone());
        match self.store_octo(serial) {
            Ok(event) => Ok(Some(event)),
            Err(message) => {
                if self.octo_retry.is_none() {
                    self.note(&message);
                }
                self.octo_retry = Some(Instant::now() + Duration::from_secs(30));
                Ok(Some(self.service_event()))
            }
        }
    }

    pub(super) fn reset_preview(&self) -> Option<OverrideReset> {
        let device = self.device.as_ref()?;
        let status = self.reading.0.as_ref()?;
        let reported = status.overrides();
        let sent = self
            .overrides_unseen
            .unwrap_or([Override::NONE; OVERRIDE_CHANNELS]);
        let mut held = [false; OVERRIDE_CHANNELS];
        for (index, held) in held.iter_mut().enumerate() {
            *held = reported[index] != Override::NONE || sent[index] != Override::NONE;
        }
        let fans: Vec<Fan> = Fan::all().filter(|fan| held[fan.index()]).collect();
        let mut pumps: Vec<u8> = self
            .reaching_pumps(device, &fans)
            .into_iter()
            .map(|(_, fan)| fan.number() as u8)
            .collect();
        pumps.sort_unstable();
        pumps.dedup();
        let mut reset = OverrideReset {
            octo: device.info.serial.clone(),
            firmware: device.info.firmware,
            fans: fans.iter().map(|fan| fan.number() as u8).collect(),
            strips: (1..)
                .zip(&held[FIRST_STRIP_CHANNEL..])
                .filter(|(_, strip)| **strip)
                .map(|(number, _)| number)
                .collect(),
            pumps,
            unfed: self.unfed(device),
            code: String::new(),
        };
        let sent_held: Vec<bool> = sent.iter().map(|sent| *sent != Override::NONE).collect();
        let tie = (
            &reset,
            sent_held,
            status.serial,
            status.hardware,
            status.firmware,
            status.starts,
            self.octo_connection,
        );
        let bytes = serde_json::to_vec(&tie).ok()?;
        let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &bytes);
        reset.code = coldplate_ipc::hex::encode(&hash.as_ref()[..16]);
        Some(reset)
    }

    fn unfed(&self, device: &Device) -> Vec<Unfed> {
        let settings = &device.settings;
        let fed_sensor = |fan: Fan| -> Option<u8> {
            let reads = matches!(
                settings.mode(fan),
                FanMode::Curve | FanMode::TargetTemperature | FanMode::Unknown(_)
            );
            let index = settings
                .get(Setting::Source(fan))
                .checked_sub(SOFTWARE_SOURCE_FIRST)
                .and_then(|index| usize::try_from(index).ok())?;
            (reads && *self.sent_software.get(index)?).then(|| index as u8 + 1)
        };
        let mut unfed = Vec::new();
        for fan in Fan::all() {
            let mut controller = Some(fan);
            for _ in 0..Fan::COUNT {
                match controller.and_then(|each| settings.mode(each).leader()) {
                    Some(leader) => controller = Some(leader),
                    None => break,
                }
            }
            let Some(controller) =
                controller.filter(|each| settings.mode(*each).leader().is_none())
            else {
                continue;
            };
            if let Some(sensor) = fed_sensor(controller) {
                unfed.push(Unfed {
                    output: fan.number() as u8,
                    sensor,
                    fallback: u16::try_from(settings.get(Setting::FallbackPower(controller)))
                        .unwrap_or(0),
                    pump: !self.reaching_pumps(device, &[fan]).is_empty(),
                });
            }
        }
        unfed
    }

    pub(super) fn tell_reset_preview(&mut self) -> Option<Event> {
        let preview = self.reset_preview();
        if preview == self.reset_shown {
            return None;
        }
        self.reset_shown = preview;
        Some(self.service_event())
    }

    fn reset_overrides(&mut self, port: &mut dyn Port, preview: &OverrideReset) -> String {
        let octo = &preview.octo;
        if preview.firmware < OCTO_OVERRIDE_FROM {
            // i18n: {0} is a USB serial number, {1} a version number such as 1017
            return trf(
                "The service let go of OCTO {0} without resetting overrides: Coldplate sends overrides only from firmware {1} on.",
                &[octo, &OCTO_OVERRIDE_FROM],
            );
        }
        let Some(mut last) = self.reading.0.clone().filter(|_| preview.sends()) else {
            // i18n: {0} is a USB serial number
            return trf(
                "OCTO {0} held no overrides when the service let go of it.",
                &[octo],
            );
        };
        self.octo_choice.reset_unconfirmed = true;
        #[expect(
            clippy::disallowed_methods,
            reason = "neutral overrides for the OCTO the service lets go of, after the user confirmed the preview that names them"
        )]
        let sent = port.send_overrides(&[Override::NONE; OVERRIDE_CHANNELS]);
        if let Err(error) = sent {
            // i18n: {0} is a USB serial number, {1} what went wrong
            return trf(
                "Sending neutral overrides to OCTO {0} failed: {1}. The service switched anyway. The overrides on OCTO {0} may still be in effect.",
                &[octo, &error],
            );
        }
        let seconds = usize::try_from(RESET_WAIT.as_secs()).unwrap_or(usize::MAX);
        let until = Instant::now() + RESET_WAIT;
        let mut heard = false;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match port.read_status(left) {
                Ok(Some(status)) => {
                    if !same_run(&last, &status) {
                        // i18n: {0} is a USB serial number
                        return trf(
                            "OCTO {0} restarted or changed after the reset was sent. The service switched anyway. Its overrides are unknown.",
                            &[octo],
                        );
                    }
                    heard = true;
                    let done = status.overrides() == [Override::NONE; OVERRIDE_CHANNELS];
                    last = status;
                    if done {
                        self.octo_choice.reset_unconfirmed = false;
                        // i18n: {0} is a USB serial number
                        return trf(
                            "OCTO {0} confirmed neutral overrides before the service let go of it.",
                            &[octo],
                        );
                    }
                }
                Ok(None) => {}
                Err(_) => break,
            }
        }
        if !heard {
            // i18n: {n} is a number of seconds, {0} a USB serial number
            return trn(
                "OCTO {0} sent no status within {n} second of the reset. The service switched anyway. Its overrides are unknown.",
                "OCTO {0} sent no status within {n} seconds of the reset. The service switched anyway. Its overrides are unknown.",
                seconds,
                &[octo],
            );
        }
        // i18n: {n} is a number of seconds, {0} a USB serial number, {1} lists the overrides the OCTO reported
        trn(
            "OCTO {0} did not confirm the reset within {n} second. The service switched anyway. It last reported {1}.",
            "OCTO {0} did not confirm the reset within {n} seconds. The service switched anyway. It last reported {1}.",
            seconds,
            &[octo, &held_text(&last.overrides())],
        )
    }

    pub(super) fn remember_octo(
        &mut self,
        serial: String,
        asked: Asked<'_>,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        if self.octo_choice.fixed {
            return Outcome::failed(tr(
                "Start the service without --octo to choose another OCTO.",
            ));
        }
        let open = self.has_device();
        if open && asked.reset.is_none() {
            return Outcome::failed(tr("Disconnect the open OCTO before choosing another one."));
        }
        if asked.connection != self.octo_connection
            || asked.replacing != self.octo_choice.selected.as_deref()
        {
            return Outcome::failed(Self::other_octo());
        }
        if Some(serial.as_str()) == asked.replacing {
            return Outcome::failed(tr("That OCTO is already selected."));
        }
        if asked.review != self.reviewed_choice().review.as_deref()
            || (asked.review.is_none() && untargeted(&self.config))
        {
            return Outcome::failed(tr(
                "The computer settings need a new review. Check the OCTO choice again.",
            ));
        }
        if let Err(message) = parse_serial(&serial) {
            return Outcome::failed(message);
        }
        if self
            .seen
            .iter()
            .filter(|d| d.product == USB_PRODUCT_ID && d.serial == serial)
            .count()
            != 1
        {
            return Outcome::failed(tr("Connect the chosen OCTO and try again."));
        }
        if self.state.blocked() {
            return Outcome::failed(self.alarm_blocked());
        }
        let letting_go = if open {
            let Some(port) = port else {
                return Outcome::failed(tr(
                    "The open OCTO may have restarted. Nothing was sent or chosen. Wait a few seconds and choose again.",
                ));
            };
            let Some(preview) = self
                .reset_preview()
                .filter(|preview| Some(preview.code.as_str()) == asked.reset)
            else {
                return Outcome::failed(stale_reset());
            };
            if let Some(device) = &self.device {
                if device.save_held {
                    return Outcome::failed(tr(
                        "The open OCTO has a save that did not finish, so the service keeps it. Retry the save on the System page, or disconnect that OCTO and choose again.",
                    ));
                }
                if device.save_at.is_some() {
                    return Outcome::failed(tr(
                        "The open OCTO is about to save a change. Wait a few seconds and choose again.",
                    ));
                }
                if let Err(message) = self.can_release_octo(&device.info.serial) {
                    return Outcome::failed(message);
                }
            }
            Some((preview, port))
        } else if asked.reset.is_some() {
            return Outcome::failed(tr(
                "The OCTO the question named is no longer open. Nothing was sent or chosen. Check the choice again.",
            ));
        } else {
            None
        };
        if let Err(message) = self.store_octo(serial) {
            return Outcome::failed(message);
        }
        self.note(&tr(
            "The service will use the OCTO chosen for this computer.",
        ));
        let mut events = Vec::new();
        self.octo_choice.reset_result = String::new();
        self.octo_choice.reset_unconfirmed = false;
        if let Some((preview, port)) = letting_go {
            let result = self.reset_overrides(port, &preview);
            self.note(&result);
            self.octo_choice.reset_result = result;
            events.extend(
                self.disconnected()
                    .into_iter()
                    .filter(|event| !matches!(event, Event::Device { .. })),
            );
        }
        self.pending_profiles.remove("");
        self.clear_readings();
        self.octo_connection += 1;
        self.octo_changed = Some(now);
        self.octo_clients
            .values_mut()
            .for_each(|binding| *binding = OctoBinding::Refused);
        self.device_problem = None;
        events.insert(0, self.service_event());
        events.push(Event::Device {
            device: None,
            connection: self.octo_connection,
        });
        Outcome::done(events)
    }
}

pub(super) struct Asked<'a> {
    pub(super) replacing: Option<&'a str>,
    pub(super) connection: u64,
    pub(super) review: Option<&'a str>,
    pub(super) reset: Option<&'a str>,
}

fn stale_reset() -> String {
    tr(
        "The open OCTO or its overrides changed since the preview. Nothing was sent or chosen. Check the choice again.",
    )
}

fn same_run(last: &Status, now: &Status) -> bool {
    last.serial == now.serial
        && last.hardware == now.hardware
        && last.firmware == now.firmware
        && last.starts == now.starts
        && last.uptime_deciseconds <= now.uptime_deciseconds
}

fn held_text(held: &[Override; OVERRIDE_CHANNELS]) -> String {
    let mut parts = Vec::new();
    for (index, channel) in held.iter().enumerate() {
        if *channel == Override::NONE {
            continue;
        }
        let scale = format!("{:.3}", f64::from(channel.output_scale as u16) / 1000.0);
        parts.push(if index < FIRST_STRIP_CHANNEL {
            // i18n: one override the OCTO reported; {0} is an output number, {1} and {2} offsets, {3} a scale factor
            trf(
                "output {0} with input offset {1}, output offset {2} and scale {3}",
                &[
                    &(index + 1),
                    &format!("{:.2}", f64::from(channel.input_offset) / 100.0),
                    &format!("{:.2}", f64::from(channel.output_offset) / 100.0),
                    &scale,
                ],
            )
        } else {
            // i18n: one override the OCTO reported; {0} is an LED strip number, {1} a scale factor
            trf(
                "LED strip {0} with scale {1}",
                &[&(index + 1 - FIRST_STRIP_CHANNEL), &scale],
            )
        });
    }
    if parts.is_empty() {
        // i18n: what the OCTO reported when it holds no override
        return tr("no overrides");
    }
    parts.join("; ")
}

impl Session {
    pub fn followed_aquaero(&self) -> Option<&str> {
        self.config.service.aquaero.as_deref()
    }

    fn store_aquaero(&mut self, serial: &str) -> Result<(), String> {
        if let Some(path) = self.config_path.as_deref() {
            Config::save_aquaero(path, self.config.service.aquaero.as_deref(), serial).map_err(
                |error| {
                    coldplate_ipc::i18n::trf("Cannot save {0}: {1}", &[&path.display(), &error])
                },
            )?;
        }
        self.config.service.aquaero = Some(serial.to_owned());
        self.aquaero_unsaved = false;
        Ok(())
    }

    pub fn stamp_aquaero(&mut self, serial: &str) -> Option<Event> {
        if self.config.service.aquaero.is_some() {
            return None;
        }
        match self.store_aquaero(serial) {
            Ok(()) => {
                // i18n: a line of the event log; {0} is an aquaero's USB serial number
                self.note(&trf(
                    "Coldplate now follows aquaero {0} for readings, pages and edits that name no aquaero. Choose another on its System page.",
                    &[&serial],
                ));
                Some(self.service_event())
            }
            Err(message) => {
                if !std::mem::replace(&mut self.aquaero_unsaved, true) {
                    self.note(&message);
                }
                None
            }
        }
    }

    pub(super) fn follow_aquaero(&mut self, serial: String, replacing: Option<&str>) -> Outcome {
        if replacing != self.config.service.aquaero.as_deref() {
            return Outcome::failed(tr(
                "Another aquaero was chosen in the meantime. Check the System page and try again.",
            ));
        }
        if Some(serial.as_str()) == replacing {
            return Outcome::failed(tr("Coldplate already follows that aquaero."));
        }
        let mut matching = self.seen.iter().filter(|d| {
            d.product == coldplate_proto::aquaero::USB_PRODUCT_ID && d.serial == serial
        });
        let live = matching.next().is_some_and(|d| {
            !d.unreachable && (d.aquaero.is_some() || d.aquaero_monitor.is_some())
        });
        if serial.trim().is_empty() || !live || matching.next().is_some() {
            return Outcome::failed(tr(
                "Wait for live readings from the chosen aquaero and try again.",
            ));
        }
        if let Err(message) = self.store_aquaero(&serial) {
            return Outcome::failed(message);
        }
        self.note(&tr(
            "Readings, pages and edits that name no aquaero now follow the chosen one.",
        ));
        Outcome::done(vec![self.service_event()])
    }
}
