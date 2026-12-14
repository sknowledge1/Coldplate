use std::time::{Duration, Instant};

use coldplate_device::octo::Error as DeviceError;
use coldplate_ipc::Event;
use coldplate_ipc::i18n::trf;
use coldplate_proto::octo::{Names, Settings};

use super::{Port, Session};

const SAVE_SHOWN_WITHIN: Duration = Duration::from_secs(5);

pub(super) struct Owed {
    settings: Settings,
    names: Names,
    due: Instant,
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
        if !self.alarms_pending()
            && let Some(device) = &mut self.device
            && !device.save_held
            && let Some(owed) = self.parked_saves.remove(&device.info.serial)
            && owed.settings == device.settings
            && owed.names == device.names
        {
            device.save_at = Some(owed.due);
        }
    }

    pub fn tick(&mut self, port: Option<&mut dyn Port>, now: Instant) -> Result<(), DeviceError> {
        if let Err(error) = self.state.save_if_due(now) {
            eprintln!("cannot keep the state: {error}");
        }
        if let Some(port) = port
            && !self.listening.pending()
            && !self.alarms_pending()
            && let Some(device) = &mut self.device
            && !device.save_held
            && device.save_at.is_some_and(|due| now >= due)
        {
            #[expect(
                clippy::disallowed_methods,
                reason = "the save owed after the last write"
            )]
            port.save()?;
            device.save_at = None;
            device.saved = device.written.back().map(|checksum| (now, *checksum));
        }
        Ok(())
    }

    pub fn save_now(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        let mut events = Vec::new();
        if !self.listening.pending() {
            events = self.alarms_back(port);
        }
        self.keep_state();
        if !self.listening.pending()
            && !self.alarms_pending()
            && let Some(device) = &mut self.device
            && !device.save_held
            && device.save_at.is_some()
        {
            #[expect(clippy::disallowed_methods, reason = "the save owed, made at once")]
            port.save()?;
            device.save_at = None;
        }
        Ok(events)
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
