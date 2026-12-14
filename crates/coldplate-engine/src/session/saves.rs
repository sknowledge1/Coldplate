use std::time::{Duration, Instant};

use coldplate_device::octo::{Error as DeviceError, SAVE_DELAY};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, hex};
use coldplate_proto::octo::{Names, Settings};

use std::collections::HashSet;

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
    due: Due,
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

    pub(super) fn lift_change_hold(&mut self, held: &mut HashSet<String>) -> bool {
        if !self.save_held || !self.held_by_change {
            return false;
        }
        self.save_held = false;
        self.held_by_change = false;
        held.remove(&self.info.serial);
        true
    }

    pub(super) fn hold_for_change(&mut self, held: &mut HashSet<String>) {
        self.save_held = true;
        self.held_by_change = true;
        held.insert(self.info.serial.clone());
    }
}

impl Session {
    pub(super) fn park_save(&mut self) {
        if let Some(device) = &mut self.device
            && let Some(due) = device.save_at.take()
        {
            self.parked_saves.insert(
                device.info.serial.clone(),
                Owed {
                    settings: device.settings.clone(),
                    names: device.names.clone(),
                    due,
                },
            );
        }
    }

    pub(super) fn resume_save(&mut self) {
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
            device.save_at = Some(owed.due);
            return;
        }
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
        if let Some(port) = port
            && !self.listening.pending()
            && !self.alarms_pending()
            && self.restart_pending.is_none_or(guard::Held::settled)
            && let Some(device) = &mut self.device
            && !device.save_held
            && let Some(due) = device.save_at.clone().filter(|due| now >= due.at)
        {
            let found = (port.read_settings()?, port.read_names()?);
            if found != (due.settings, due.names) {
                return Ok(self.hold_changed_save(found));
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "the save owed after the last write, once the OCTO still holds what was written"
            )]
            port.save()?;
            device.save_at = None;
            device.saved = device.written.back().map(|checksum| (now, *checksum));
        }
        Ok(Vec::new())
    }

    pub fn save_now(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        let mut events = Vec::new();
        if !self.listening.pending() {
            events = self.alarms_back(port);
        }
        self.keep_state();
        if !self.listening.pending()
            && !self.alarms_pending()
            && self.restart_pending.is_none_or(guard::Held::settled)
            && let Some(device) = &mut self.device
            && !device.save_held
            && let Some(due) = device.save_at.clone()
        {
            let found = (port.read_settings()?, port.read_names()?);
            if found != (due.settings, due.names) {
                events.extend(self.hold_changed_save(found));
                return Ok(events);
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "the save owed, made at once, once the OCTO still holds what was written"
            )]
            port.save()?;
            device.save_at = None;
        }
        Ok(events)
    }

    pub(super) fn hold_changed_save(&mut self, (settings, names): (Settings, Names)) -> Vec<Event> {
        let Some(device) = self.device.as_mut() else {
            return Vec::new();
        };
        device.save_at = None;
        device.saved = None;
        device.told = None;
        device.settings = settings;
        device.names = names;
        device.hold_for_change(&mut self.held_saves);
        let mut events = Self::settings_events(device);
        events.push(Event::Names {
            report: hex::encode(device.names.as_report()),
        });
        events.push(Event::OctoSaveHeld { held: true });
        // i18n: a line of the event log; the System page is a page of the window
        let line = tr(
            "The OCTO no longer held the settings and names Coldplate wrote when their save was due, so Coldplate did not save. Check its settings and names, then retry the save on the System page or with coldplatectl retry-save.",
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
