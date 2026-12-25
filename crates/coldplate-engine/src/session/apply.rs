use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::octo::{Alarm, Change, Review, touched};
use coldplate_ipc::{Event, Request, hex, is_pump, pumps};
use coldplate_proto::octo::{
    Fan, NameSlot, Names, OVERRIDE_CHANNELS, Override, Settings, Status, alarm_settings_differ,
    alarms_raised_at_once,
};

use super::writes::{Keeping, keep_before};
use super::{Device, Outcome, Port, Session};
use crate::config::Config;
use crate::guard;

struct Candidate {
    settings: Settings,
    names: Names,
    retry: bool,
}

fn stale() -> String {
    tr(
        "The OCTO, its settings, its names or the alarms have changed. Review the current values and try again.",
    )
}

fn rename(names: &mut Names, slot: &str, name: &str) -> Result<(), String> {
    let slot = slot
        .parse::<NameSlot>()
        .map_err(|error| error.to_string())?;
    names.set(slot, name).map_err(|error| error.to_string())
}

fn reports(device: &Device) -> Vec<Event> {
    let mut events = Session::settings_events(device);
    events.push(Event::Names {
        report: hex::encode(device.names.as_report()),
    });
    events.push(Event::OctoSaveHeld {
        held: device.save_held,
    });
    events
}

impl Session {
    pub(super) fn save_held_message() -> String {
        tr(
            "The OCTO may lose changes at power off. Check its settings and names, then retry the save on the System page or with coldplatectl retry-save.",
        )
    }

    pub(super) fn checked_settings(device: &Device, report: &str) -> Result<Settings, String> {
        let bytes =
            hex::decode(report).ok_or_else(|| tr("The settings are not valid hex text."))?;
        let settings = Settings::from_report(&bytes).map_err(|error| error.to_string())?;
        let refused = settings.refused_changes(&device.settings);
        if !refused.is_empty() {
            return Err(refused
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "));
        }
        Ok(settings)
    }

    pub(super) fn reaching_pumps(&self, device: &Device, changes: &[Fan]) -> Vec<(Fan, Fan)> {
        let marks = self.config.pump_marks.get(&device.info.serial);
        let mut reached = Vec::new();
        for pump in Fan::all() {
            let mark = marks.and_then(|m| m.get(&(pump.number() as u8))).copied();
            if !is_pump(mark, &device.names.get(NameSlot::Fan(pump))) {
                continue;
            }
            for fan in pumps::chain(&device.settings, pump) {
                if changes.contains(&fan) {
                    reached.push((pump, fan));
                }
            }
        }
        reached
    }

    fn check_pumps(&self, device: &Device, settings: &Settings) -> Result<(), String> {
        let changes = touched(&device.settings, settings);
        match self.reaching_pumps(device, &changes).first() {
            // i18n: {0} is the number of a pump output on the OCTO
            Some((pump, _)) => Err(trf(
                "This would change pump output {0}. Check the file before using --force.",
                &[&pump.number()],
            )),
            None => Ok(()),
        }
    }

    fn prepare(
        &self,
        device: &Device,
        change: Change,
        config: &Config,
    ) -> Result<Candidate, String> {
        if device.pending_mismatch() {
            return Err(stale());
        }
        let retry = change == Change::RetrySave;
        if device.save_held != retry {
            return Err(if retry {
                stale()
            } else {
                Self::save_held_message()
            });
        }
        let mut settings = device.settings.clone();
        let mut names = device.names.clone();
        let risks = |after: &Settings| {
            alarms_raised_at_once(&device.settings, after, self.reading.0.as_ref())
        };
        match change {
            Change::Import {
                settings: report,
                names: incoming,
                lower,
                floors: seen,
                alarms,
            } => {
                settings = Self::checked_settings(device, &report)?;
                let shown = self.reading.0.as_ref().map(Status::overrides);
                let held = self.overrides_unseen.or(shown).unwrap_or_default();
                let floors = guard::import_floors(&device.settings, &settings, &held);
                let seen = match (lower, seen.is_empty()) {
                    (false, _) => Vec::new(),
                    (true, false) => seen,
                    (true, true) => {
                        let neutral = [Override::NONE; OVERRIDE_CHANNELS];
                        guard::import_floors(&device.settings, &settings, &neutral)
                    }
                };
                if guard::unseen_floor(&seen, &floors)
                    || risks(&settings).iter().map(Alarm::from).ne(alarms)
                {
                    return Err(stale());
                }
                if let Some(incoming) = incoming {
                    let bytes = hex::decode(&incoming)
                        .ok_or_else(|| tr("The names are not valid hex text."))?;
                    let incoming = Names::from_report(&bytes).map_err(|error| error.to_string())?;
                    for slot in NameSlot::all() {
                        if slot == NameSlot::SecondFlow {
                            continue;
                        }
                        let name = incoming.get(slot);
                        if name != names.get(slot) {
                            names.set(slot, &name).map_err(|error| error.to_string())?;
                        }
                    }
                }
            }
            Change::Restore {
                settings: report,
                force,
                alarm_now,
            } => {
                settings = Self::checked_settings(device, &report)?;
                if !force {
                    self.check_pumps(device, &settings)?;
                }
                if !alarm_now
                    && alarm_settings_differ(&device.settings, &settings)
                    && !risks(&settings).is_empty()
                {
                    return Err(stale());
                }
            }
            Change::Rename { changes } => {
                for (slot, name) in changes {
                    rename(&mut names, &slot, &name)?;
                }
                self.check_pump_name(device, &names)?;
            }
            Change::RetrySave => {}
        }
        if !retry {
            self.check_remote_settings(config, Some(&settings), Some(&names))?;
        }
        Ok(Candidate {
            settings,
            names,
            retry,
        })
    }

    pub(super) fn changed_before_write(&mut self, settings: Settings, names: Names) -> Vec<Event> {
        let answering = self.changed_notice().is_some();
        let Some(device) = self.device.as_mut() else {
            return Vec::new();
        };
        self.listening.checked_at = Some(Instant::now());
        let mut events = if let Some(due) = device.owed_names()
            && (*due != names || device.owed_settings() != Some(&settings))
        {
            let wrote = due.clone();
            self.hold_changed_save((settings, names), wrote)
        } else {
            if answering {
                device.held_by_change = None;
            }
            device.observe_settings(settings);
            device.names = names;
            device.saved = None;
            device.told = None;
            let mut events = reports(device);
            events.extend(self.retire_question());
            events
        };
        events.extend(self.mark_named_pumps());
        events
    }

    pub(super) fn apply_octo(
        &mut self,
        request: Request,
        selection: Option<&Config>,
        port: &mut dyn Port,
        now: Instant,
    ) -> Outcome {
        let Some(device) = self.device.as_mut() else {
            return Outcome::failed(tr("No device is connected."));
        };
        let waiting = self
            .start_profile
            .and_then(|start| start.checked_sub(1))
            .and_then(|index| self.config.play.profiles.profiles.get(usize::from(index)))
            .is_some_and(|profile| {
                profile.actions.iter().any(|action| {
                    matches!(action, coldplate_ipc::Deed::DeviceProfile { serial, .. }
                        if serial.is_empty() || *serial == device.info.serial)
                })
            })
            && self.config.service.running().profiles;
        let change = match request {
            Request::ApplyOcto { review, change } => {
                if review.device != device.info
                    || (change == Change::RetrySave
                        && (waiting || self.restart_pending.is_some_and(|held| !held.settled())))
                {
                    return Outcome::failed(stale());
                }
                let current = self
                    .listening
                    .read_pair(port, super::connection::Readback::Status);
                let (settings, names) = match current {
                    Ok(current) => current,
                    Err(error) => return Outcome::failed(error.to_string()),
                };
                if device.settings != settings || device.names != names {
                    return Outcome {
                        broadcast: self.changed_before_write(settings, names),
                        ..Outcome::failed(stale())
                    };
                }
                if *review != Review::new(&device.info, &device.settings, &device.names) {
                    return Outcome {
                        broadcast: reports(device),
                        ..Outcome::failed(stale())
                    };
                }
                change
            }
            Request::SetName { slot, name } => Change::Rename {
                changes: vec![(slot, name)],
            },
            _ => return Outcome::failed(stale()),
        };
        let Some(device) = self.device.as_ref() else {
            return Outcome::failed(stale());
        };
        let replaces_settings = matches!(change, Change::Import { .. } | Change::Restore { .. });
        let wanted = match self.prepare(device, change, selection.unwrap_or(&self.config)) {
            Ok(wanted) => wanted,
            Err(message) => return Outcome::failed(message),
        };
        if let Err(message) = Self::keep_before_transfer(device, &wanted) {
            return Outcome::failed(message);
        }
        let marked = match self.keep_pumps_marked(&wanted.names) {
            Ok(marked) => marked,
            Err(message) => return Outcome::failed(message),
        };
        if replaces_settings {
            self.cancel_device_profile();
        }
        let mut outcome = self.transfer(port, wanted, now);
        outcome.broadcast.splice(..0, marked);
        outcome
    }

    fn keep_before_transfer(device: &Device, wanted: &Candidate) -> Result<(), String> {
        for (before, after, names) in [
            (device.names.as_report(), wanted.names.as_report(), true),
            (
                device.settings.as_report(),
                wanted.settings.as_report(),
                false,
            ),
        ] {
            if before != after {
                keep_before(
                    &device.kept,
                    &device.info.serial,
                    before,
                    names,
                    Keeping::Needed,
                )?;
            }
        }
        Ok(())
    }

    fn keep_pumps_marked(&mut self, names: &Names) -> Result<Vec<Event>, String> {
        let Some(device) = &self.device else {
            return Ok(Vec::new());
        };
        let serial = device.info.serial.clone();
        let marks = self.config.pump_marks.get(&serial);
        let renamed: Vec<Fan> = Fan::all()
            .filter(|&fan| {
                let mark = marks.and_then(|m| m.get(&(fan.number() as u8))).copied();
                let slot = NameSlot::Fan(fan);
                is_pump(mark, &device.names.get(slot)) && !is_pump(mark, &names.get(slot))
            })
            .collect();
        if renamed.is_empty() {
            return Ok(Vec::new());
        }
        let said: Vec<String> = renamed
            .iter()
            .map(|&fan| device.names.get(NameSlot::Fan(fan)))
            .collect();
        let said = said.join(", ");
        let mut changed = self.config.clone();
        let marks = changed.pump_marks.entry(serial).or_default();
        for fan in &renamed {
            marks.insert(fan.number() as u8, true);
        }
        self.commit(changed).map_err(|error| {
            // i18n: why new OCTO names are refused; {0} names fan outputs, {1} says what went wrong
            trf(
                "The names were not changed: {0} would no longer be taken for a pump by its name, and Coldplate could not mark it as a pump. {1}",
                &[&said, &error],
            )
        })?;
        // i18n: a line of the event log; {0} names fan outputs
        self.events.note(&trf(
            "{0} keeps its pump protection under its new name: Coldplate marked it as a pump. Change that on the Fans page.",
            &[&said],
        ));
        Ok(vec![self.pump_marks_event()])
    }

    fn transfer(&mut self, port: &mut dyn Port, wanted: Candidate, now: Instant) -> Outcome {
        self.raise_before_write(&wanted.settings, port);
        let Some(device) = self.device.as_mut() else {
            return Outcome::failed(stale());
        };
        let before = (device.settings.clone(), device.names.clone());
        let write = wanted.settings != device.settings;
        let rename = wanted.names != device.names;
        if !write && !rename && !wanted.retry {
            return Outcome::done(Vec::new());
        }
        if write {
            let keep = Self::kept_profile(device, &wanted.settings);
            let keeping = keep.as_ref().map_or(Keeping::Needed, Keeping::InProfile);
            if let Err(error) = Self::write_settings(device, port, wanted.settings, keeping) {
                let mut broadcast = Vec::new();
                let message = error.recover(self, port, None, &mut broadcast);
                return Outcome {
                    broadcast,
                    ..Outcome::failed(message)
                };
            }
            device.owe_save(now);
            self.keep_in_profile(keep.as_ref());
        }
        let Some(device) = self.device.as_mut() else {
            return Outcome::failed(stale());
        };
        if rename {
            if !write && let Err(error) = device.stage_save(None) {
                return Outcome::failed(error);
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "names that differ from the OCTO's are written"
            )]
            if let Err(error) = port.write_names(&wanted.names) {
                return self.transfer_failed(port, before, error.to_string());
            }
            device.names = wanted.names;
        }
        if rename {
            let expected = device.owed_settings().unwrap_or(&device.settings);
            match port
                .read_settings()
                .and_then(|settings| Ok((settings, port.read_names()?)))
            {
                Ok((settings, names)) if settings == *expected && names == device.names => {}
                Ok(found) => {
                    let wrote = device.names.clone();
                    let mut broadcast = self.hold_changed_save(found, wrote);
                    broadcast.extend(self.mark_named_pumps());
                    // i18n: the answer to a rename; the text after it says what to do
                    let written = tr(
                        "The names were written, but the OCTO’s settings or names changed before the save. Coldplate did not save.",
                    );
                    return Outcome {
                        broadcast,
                        ..Outcome::failed(format!("{written} {}", Self::save_held_message()))
                    };
                }
                Err(error) => return self.transfer_failed(port, before, error.to_string()),
            }
        }
        let Some(device) = self.device.as_mut() else {
            return Outcome::failed(stale());
        };
        let keep = device
            .save_marker
            .for_device(&device.info)
            .and_then(|record| record.keep)
            .filter(|_| wanted.retry);
        if wanted.retry
            && let Err(error) = device.stage_save(keep.as_ref())
        {
            return Outcome::failed(error);
        }
        if rename || wanted.retry {
            #[expect(
                clippy::disallowed_methods,
                reason = "the save after a names write, or one tried again"
            )]
            if let Err(error) = port.save() {
                device.save_held = true;
                return self.transfer_failed(port, before, error.to_string());
            }
            if device.save_at.take().is_some() {
                device.saved = device.written.back().map(|checksum| (now, *checksum));
            }
            device.save_marker.clear(&self.events);
            device.save_held = false;
            device.held_by_change = None;
            self.held_saves.remove(&device.info.serial);
        }
        self.keep_in_profile(keep.as_ref());
        let Some(device) = self.device.as_ref() else {
            return Outcome::failed(stale());
        };
        let mut events = reports(device);
        if wanted.retry {
            self.cancel_device_profile();
        }
        if rename || wanted.retry {
            events.extend(self.saved_profile(now));
        }
        if rename {
            if !write {
                self.resume_question();
            }
            events.extend(self.mark_named_pumps());
        }
        self.renew_question(&before.0, &before.1);
        Outcome::done(events)
    }

    fn transfer_failed(
        &mut self,
        port: &mut dyn Port,
        before: (Settings, Names),
        error: String,
    ) -> Outcome {
        let mut broadcast = Vec::new();
        let message = self.check_failed_transfer(port, before, error, &mut broadcast);
        Outcome {
            broadcast,
            ..Outcome::failed(message)
        }
    }

    pub(super) fn check_failed_transfer(
        &mut self,
        port: &mut dyn Port,
        before: (Settings, Names),
        error: String,
        broadcast: &mut Vec<Event>,
    ) -> String {
        let Some(device) = self.device.as_mut() else {
            return error;
        };
        let settings = port.read_settings();
        let names = port.read_names();
        let known = settings.is_ok() && names.is_ok();
        device.recovered_reports = known;
        self.listening.checked_at = Some(Instant::now());
        if let Ok(settings) = settings {
            device.observe_settings(settings);
            device.told = None;
            broadcast.extend(Self::settings_events(device));
        }
        if let Ok(names) = names {
            device.names = names;
            broadcast.push(Event::Names {
                report: hex::encode(device.names.as_report()),
            });
        }
        let changed = (device.settings != before.0, device.names != before.1);
        let message = if !known || changed.0 || changed.1 || device.save_held {
            device.save_at = None;
            device.saved = None;
            device.save_held = true;
            device.held_by_change = None;
            self.held_saves.insert(device.info.serial.clone());
            broadcast.push(Event::OctoSaveHeld { held: true });
            let result = if !known {
                self.listening.reports = Some(super::connection::Readback::Reopen);
                self.reopen = true;
                tr(
                    "Coldplate could not read back both reports. Reconnect the OCTO to check what changed.",
                )
            } else {
                match changed {
                    (true, true) => tr("The settings and names changed."),
                    (true, false) => tr("Only the settings changed."),
                    (false, true) => tr("Only the names changed."),
                    (false, false) => tr("The save is still unconfirmed."),
                }
            };
            format!("{result} {} {error}", Self::save_held_message())
        } else {
            if device.save_at.is_none() {
                device.save_marker.clear(&self.events);
            }
            // i18n: {0} is the error while writing to the device
            trf(
                "The OCTO still holds the previous settings and names. {0}",
                &[&error],
            )
        };
        if changed.1 {
            broadcast.extend(self.mark_named_pumps());
        }
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &message);
        message
    }
}
