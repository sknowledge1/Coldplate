use std::time::{Duration, Instant};

use coldplate_device::octo::{Error as DeviceError, SAVE_DELAY};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, hex};
use coldplate_proto::octo::{Names, Setting, Settings};

use std::collections::HashSet;

use super::connection::Readback;
use super::{Device, Port, Session};
use crate::guard;

const SAVE_SHOWN_WITHIN: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(super) struct Due {
    at: Instant,
    settings: Settings,
    names: Names,
}

pub(super) struct Owed {
    settings: Settings,
    names: Names,
    written: bool,
    due: Due,
}

pub(super) struct HeldChange {
    settings: Settings,
    names: Names,
    pub(super) wrote: Names,
}

impl HeldChange {
    fn matches(&self, settings: &Settings, names: &Names) -> bool {
        self.settings == *settings && self.names == *names
    }
}

impl Device {
    pub(super) fn owe_save(&mut self, now: Instant) {
        self.save_at = Some(Due {
            at: now + SAVE_DELAY,
            settings: self.settings.clone(),
            names: self.names.clone(),
        });
    }

    pub(super) fn owed_settings(&self) -> Option<&Settings> {
        self.save_at.as_ref().map(|due| &due.settings)
    }

    pub(super) fn owed_names(&self) -> Option<&Names> {
        self.save_at.as_ref().map(|due| &due.names)
    }

    pub(super) fn pending_mismatch(&self) -> bool {
        self.save_at
            .as_ref()
            .is_some_and(|due| due.settings != self.settings || due.names != self.names)
    }

    pub(super) fn lift_change_hold(&mut self, held: &mut HashSet<String>) -> Option<Names> {
        if self.pending_mismatch() {
            return self.save_at.take().map(|due| due.names);
        }
        let change = self.held_by_change.take()?;
        if !change.matches(&self.settings, &self.names) {
            return None;
        }
        self.save_held = false;
        held.remove(&self.info.serial);
        Some(change.wrote)
    }

    pub(super) fn hold_for_change(&mut self, held: &mut HashSet<String>, wrote: Names) {
        self.save_held = true;
        self.held_by_change = Some(HeldChange {
            settings: self.settings.clone(),
            names: self.names.clone(),
            wrote,
        });
        held.insert(self.info.serial.clone());
    }
}

impl Session {
    pub(super) fn park_connection(&mut self) {
        self.park_save();
        if let Some(device) = self.device.as_mut()
            && device.save_held
            && let Some(change) = device.held_by_change.take()
            && change.matches(&device.settings, &device.names)
        {
            self.parked_changes
                .insert(device.info.serial.clone(), change);
        }
    }

    pub(super) fn returning_change(
        &mut self,
        serial: &str,
        settings: &Settings,
        names: &Names,
    ) -> Option<HeldChange> {
        self.parked_changes
            .remove(serial)
            .filter(|held| self.held_saves.contains(serial) && held.matches(settings, names))
    }

    pub(super) fn park_save(&mut self) {
        if let Some(device) = &mut self.device
            && let Some(due) = device.save_at.take()
        {
            self.parked_saves.insert(
                device.info.serial.clone(),
                Owed {
                    written: device.written.back() == Some(&due.settings.checksum()),
                    settings: device.settings.clone(),
                    names: device.names.clone(),
                    due,
                },
            );
        }
    }

    pub(super) fn resume_save(&mut self, events: &mut Vec<Event>) {
        if self.alarms_pending() {
            return;
        }
        let Some(device) = &mut self.device else {
            return;
        };
        if device.save_held {
            return;
        }
        let Some(owed) = self.parked_saves.remove(&device.info.serial) else {
            return;
        };
        if owed.settings == device.settings && owed.names == device.names {
            if owed.written
                && device.written.is_empty()
                && owed.due.settings == device.settings
                && owed.due.names == device.names
            {
                device.written.push_back(device.settings.checksum());
            }
            device.save_at = Some(owed.due);
            return;
        }
        device.save_held = true;
        device.held_by_change = None;
        self.held_saves.insert(device.info.serial.clone());
        self.listening.checked_at = Some(Instant::now());
        events.push(Event::OctoSaveHeld { held: true });
        // i18n: a line of the event log
        let line = tr(
            "The OCTO came back with other settings or names than it had when Coldplate lost it, so Coldplate did not save its last change. Check its settings and names.",
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
    }

    pub fn tick(
        &mut self,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Result<Vec<Event>, DeviceError> {
        if let Err(error) = self.state.save_if_due(now) {
            eprintln!("cannot keep the state: {error}");
        }
        let Some(port) = port else {
            return Ok(Vec::new());
        };
        match self.save_due(port, Some(now)) {
            Err(error) if error.sent_nothing() => {
                self.listening.reports = Some(Readback::Save);
                if let Some(due) = self
                    .device
                    .as_mut()
                    .and_then(|device| device.save_at.as_mut())
                {
                    due.at = now.max(Instant::now()) + SAVE_DELAY;
                }
                Ok(Vec::new())
            }
            result => result,
        }
    }

    fn save_due(
        &mut self,
        port: &mut dyn Port,
        timer: Option<Instant>,
    ) -> Result<Vec<Event>, DeviceError> {
        if !self.listening.firmware.pending()
            && !self.alarms_pending()
            && self.restart_pending.is_none_or(guard::Held::settled)
            && let Some(device) = &mut self.device
            && !device.save_held
            && !self.listening.status_pending
            && (matches!(self.listening.reports, None | Some(Readback::Save))
                || timer.is_none() && self.listening.reports == Some(Readback::Status))
            && let Some(due) = &device.save_at
            && timer.is_none_or(|now| now >= due.at)
        {
            let (settings, names) = self.listening.read_pair(port, Readback::Save)?;
            self.listening.reports_checked();
            if settings != due.settings || names != due.names {
                let wrote = due.names.clone();
                return Ok(self.hold_changed_save((settings, names), wrote));
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "the save owed after the last write, once the OCTO still holds both reports"
            )]
            if let Err(error) = port.save() {
                if !error.sent_nothing() {
                    device.save_at = None;
                    device.saved = None;
                    device.save_held = true;
                    device.held_by_change = None;
                    self.held_saves.insert(device.info.serial.clone());
                    self.events.note_as(
                        coldplate_ipc::Category::Warning.name(),
                        &Self::save_held_message(),
                    );
                }
                return Err(error);
            }
            let checksum = settings.checksum();
            let mut events = self.accept_reports(settings, names);
            if let Some(device) = &mut self.device {
                device.save_at = None;
                if device.written.back() != Some(&checksum) {
                    device.written.clear();
                    device.written.push_back(checksum);
                }
                device.saved = timer.map(|now| (now, checksum));
            }
            if !events.is_empty() {
                self.listening.checked_at = Some(Instant::now());
                self.observe_alarm(&mut events);
            }
            let cleared = self.saved_profile(Instant::now());
            if !cleared.is_empty() {
                events.retain(|event| !matches!(event, Event::DeviceChanged { .. }));
                events.extend(cleared);
            }
            return Ok(events);
        }
        Ok(Vec::new())
    }

    pub(super) fn saved_profile(&mut self, now: Instant) -> Vec<Event> {
        if let Some(notice) = self.unresolved_profile()
            && let Some(device) = &self.device
            && device.settings.get(Setting::ActiveProfile) == i32::from(notice.profile)
            && matches!(
                Self::profiles_event(device),
                Event::Profiles {
                    device_matches_active: true,
                    ..
                }
            )
        {
            return self.set_changed_notice(None, now);
        }
        Vec::new()
    }

    pub fn save_now(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        self.flush_save(port, false)
    }

    pub(super) fn flush_save(
        &mut self,
        port: &mut dyn Port,
        sleeping: bool,
    ) -> Result<Vec<Event>, DeviceError> {
        let mut events = Vec::new();
        if !self.listening.firmware.pending() {
            events = self.restore_before_stop(port);
        }
        self.report_unrestored_alarm(&mut events);
        if (self.listening.status_pending
            || self.restart_pending.is_some_and(|held| !held.settled()))
            && self
                .device
                .as_ref()
                .is_some_and(|device| !device.save_held && device.save_at.is_some())
        {
            // i18n: a line of the event log, at sleep or when the service stops
            let line = tr(
                "Coldplate did not save the OCTO's last change: the OCTO may have just started again, and that was not yet confirmed. Check its settings and names.",
            );
            self.events
                .note_as(coldplate_ipc::Category::Warning.name(), &line);
        }
        let result = self.save_due(port, None);
        self.keep_state();
        match result {
            Ok(saved) => events.extend(saved),
            Err(error) if sleeping && error.sent_nothing() => {
                self.listening.reports = Some(Readback::Save);
                self.events
                    .note_as(coldplate_ipc::Category::Warning.name(), &error.to_string());
            }
            Err(error) => return Err(error),
        }
        Ok(events)
    }

    pub(super) fn hold_changed_save(
        &mut self,
        (settings, names): (Settings, Names),
        wrote: Names,
    ) -> Vec<Event> {
        let answering = self.changed_notice().is_some();
        let Some(device) = self.device.as_mut() else {
            return Vec::new();
        };
        self.listening.checked_at = Some(Instant::now());
        let superseded = answering && (device.settings != settings || device.names != names);
        device.save_at = None;
        device.saved = None;
        device.told = None;
        device.observe_settings(settings);
        device.names = names;
        device.hold_for_change(&mut self.held_saves, wrote);
        if superseded {
            device.held_by_change = None;
        }
        let mut events = Self::settings_events(device);
        events.push(Event::Names {
            report: hex::encode(device.names.as_report()),
        });
        events.push(Event::OctoSaveHeld { held: true });
        // i18n: a line of the event log; the System page is a page of the window
        let line = tr(
            "The OCTO's settings or names changed before Coldplate could save them. Check both, then choose Retry Save on the System page or run coldplatectl retry-save.",
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        events
    }

    pub(super) fn passed_change_hold(
        &mut self,
        wrote: Names,
        mut events: Vec<Event>,
    ) -> Vec<Event> {
        let Some(device) = self.device.as_mut() else {
            return events;
        };
        if device.names == wrote {
            events.push(Event::OctoSaveHeld { held: false });
            return events;
        }
        device.save_at = None;
        device.hold_for_change(&mut self.held_saves, wrote);
        events.push(Event::OctoSaveHeld { held: true });
        // i18n: a line of the event log; the System page is a page of the window
        let line = tr(
            "Coldplate put the profile back but did not save it, because another program changed the OCTO's names. Check its names, then retry the save on the System page or with coldplatectl retry-save.",
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        events
    }

    pub(super) fn watch_save(&mut self, shown: u16, now: Instant) {
        let Some(device) = &mut self.device else {
            return;
        };
        let Some((at, checksum)) = device.saved else {
            return;
        };
        let replaced =
            device.written.back() != Some(&checksum) || device.settings.checksum() != checksum;
        if shown == checksum || replaced {
            device.saved = None;
            return;
        }
        if now.saturating_duration_since(at) < SAVE_SHOWN_WITHIN {
            return;
        }
        device.saved = None;
        // i18n: a line of the event log; {0} is a number of seconds
        let line = trf(
            "The OCTO's status report still does not show the checksum of the settings saved {0} s ago. They may not survive a power cut.",
            &[&SAVE_SHOWN_WITHIN.as_secs()],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
    }
}
