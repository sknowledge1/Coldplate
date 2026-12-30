use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use coldplate_device::octo::{Error as DeviceError, SAVE_DELAY};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{DeviceInfo, Event, hex};
use coldplate_proto::octo::{Names, Setting, Settings, Status};
use serde::{Deserialize, Serialize};

use super::connection::Readback;
use super::{Device, EventLog, Folders, Port, Session};
use crate::guard;

const SAVE_SHOWN_WITHIN: Duration = Duration::from_secs(5);

pub(super) fn fingerprint(bytes: &[u8]) -> [u8; 32] {
    let mut result = [0; 32];
    result.copy_from_slice(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes).as_ref());
    result
}

#[derive(Serialize, Deserialize)]
struct Changed {
    found_settings: [u8; 32],
    written_names: [u8; 32],
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Keep {
    pub(super) profile: u8,
    pub(super) stored: [u8; 32],
    pub(super) settings: [u8; 32],
}

#[derive(Serialize, Deserialize)]
pub(super) struct Pending {
    device: DeviceInfo,
    pub(super) observed_at: Option<(u32, u32)>,
    changed: Option<Changed>,
    pub(super) keep: Option<Keep>,
}

impl Pending {
    pub(super) fn written_names(&self, settings: &Settings) -> Option<[u8; 32]> {
        self.changed
            .as_ref()
            .filter(|change| change.found_settings == fingerprint(settings.as_report()))
            .map(|change| change.written_names)
    }
}

pub(super) struct Marker(PathBuf);

impl Marker {
    pub(super) fn new(folders: &Folders, serial: &str) -> Self {
        let key = hex::encode(serial.as_bytes());
        Self(folders.state.with_file_name(format!("octo-{key}.pending")))
    }

    pub(super) fn pending(&self) -> bool {
        !matches!(self.0.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound)
    }

    fn read(&self) -> io::Result<Option<Pending>> {
        match self.0.symlink_metadata() {
            Ok(entry) if entry.is_file() && entry.len() <= 4096 => {
                Ok(Some(serde_json::from_slice(&fs::read(&self.0)?)?))
            }
            Ok(_) => Err(io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn for_device(&self, info: &DeviceInfo) -> Option<Pending> {
        self.read()
            .ok()
            .flatten()
            .filter(|record| record.device == *info)
    }

    fn store(&self, pending: &Pending) -> io::Result<()> {
        self.read()?;
        let folder = self.0.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let temporary = self.0.with_added_extension("tmp");
        if let Err(error) = fs::remove_file(&temporary)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec(pending)?)?;
        file.sync_all()?;
        fs::rename(&temporary, &self.0)?;
        File::open(folder)?.sync_all()
    }

    pub(super) fn clear(&self, events: &EventLog) {
        let removed = self.read().and_then(|_| {
            fs::remove_file(&self.0)?;
            let folder = self.0.parent().ok_or(io::ErrorKind::InvalidInput)?;
            File::open(folder)?.sync_all()
        });
        if let Err(error) = removed
            && error.kind() != io::ErrorKind::NotFound
        {
            // i18n: {0} explains why a file could not be removed after an OCTO save or restart
            let line = trf(
                "Coldplate could not clear the pending OCTO save. Check the settings and names if Retry Save appears again. {0}",
                &[&error],
            );
            events.note_as(coldplate_ipc::Category::Warning.name(), &line);
        }
    }
}

#[derive(Clone)]
pub(super) struct Due {
    at: Instant,
    settings: Settings,
    names: Names,
}

pub(super) struct Owed {
    info: DeviceInfo,
    settings: Settings,
    names: Names,
    written: bool,
    due: Due,
}

pub(super) struct HeldChange {
    settings: Settings,
    names: Names,
    wrote: [u8; 32],
}

impl Device {
    pub(super) fn stage_save(&self, keep: Option<&Keep>) -> Result<(), String> {
        self.record_save(self.observed_at, None, keep)
            .map_err(|error| {
                // i18n: {0} explains why a file could not be created before an OCTO change
                trf(
                    "Coldplate could not record the pending OCTO save. Nothing was written. {0}",
                    &[&error],
                )
            })
    }

    fn record_save(
        &self,
        observed_at: Option<(u32, u32)>,
        changed: Option<Changed>,
        keep: Option<&Keep>,
    ) -> io::Result<()> {
        self.save_marker.store(&Pending {
            device: self.info.clone(),
            observed_at,
            changed,
            keep: keep.cloned(),
        })
    }

    pub(super) fn wrote_since_start(&self, status: &Status) -> bool {
        self.save_marker
            .for_device(&self.info)
            .and_then(|record| record.observed_at)
            .is_some_and(|(starts, uptime)| {
                starts == status.starts && uptime <= status.uptime_deciseconds
            })
    }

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

    pub(super) fn lift_change_hold(&mut self, held: &mut HashSet<String>) -> Option<[u8; 32]> {
        if self.pending_mismatch() {
            return self
                .save_at
                .take()
                .map(|due| fingerprint(due.names.as_report()));
        }
        let wrote = self.held_by_change.take()?;
        self.save_held = false;
        held.remove(&self.info.serial);
        Some(wrote)
    }

    pub(super) fn hold_for_change(
        &mut self,
        held: &mut HashSet<String>,
        wrote: [u8; 32],
        events: &EventLog,
    ) {
        let changed = Changed {
            found_settings: fingerprint(self.settings.as_report()),
            written_names: wrote,
        };
        let written_at = self
            .save_marker
            .for_device(&self.info)
            .map_or(self.observed_at, |record| record.observed_at);
        if let Err(error) = self.record_save(written_at, Some(changed), None) {
            // i18n: {0} explains why the option to put a profile back could not be kept
            let line = trf(
                "Coldplate could not keep the profile recovery choice for the next service start. {0}",
                &[&error],
            );
            events.note_as(coldplate_ipc::Category::Warning.name(), &line);
        }
        self.save_held = true;
        self.held_by_change = Some(wrote);
        held.insert(self.info.serial.clone());
    }
}

impl Session {
    pub(super) fn park_connection(&mut self) {
        self.park_save();
        if let Some(device) = self.device.as_mut()
            && device.save_held
            && let Some(wrote) = device.held_by_change.take()
        {
            self.parked_changes.insert(
                device.info.serial.clone(),
                HeldChange {
                    settings: device.settings.clone(),
                    names: device.names.clone(),
                    wrote,
                },
            );
        }
    }

    pub(super) fn returning_change(
        &mut self,
        serial: &str,
        settings: &Settings,
        names: &Names,
    ) -> Option<[u8; 32]> {
        self.parked_changes
            .remove(serial)
            .filter(|held| {
                self.held_saves.contains(serial)
                    && held.settings == *settings
                    && held.names == *names
            })
            .map(|held| held.wrote)
    }

    pub(super) fn park_save(&mut self) {
        if let Some(device) = &mut self.device
            && let Some(due) = device.save_at.take()
        {
            self.parked_saves.insert(
                device.info.serial.clone(),
                Owed {
                    info: device.info.clone(),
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
        if owed.info != device.info {
            device.save_held = true;
            self.held_saves.insert(device.info.serial.clone());
            self.events.note_as(
                coldplate_ipc::Category::Warning.name(),
                &Self::save_held_message(),
            );
            return;
        }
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
                device.save_marker.clear(&self.events);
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
            events.extend(self.saved_profile(Instant::now()));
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
        if answering {
            self.keep_state();
        }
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
        if superseded {
            device.save_held = true;
            device.held_by_change = None;
            self.held_saves.insert(device.info.serial.clone());
        } else {
            device.hold_for_change(
                &mut self.held_saves,
                fingerprint(wrote.as_report()),
                &self.events,
            );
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
        wrote: [u8; 32],
        mut events: Vec<Event>,
    ) -> Vec<Event> {
        let Some(device) = self.device.as_mut() else {
            return events;
        };
        if fingerprint(device.names.as_report()) == wrote {
            if device.save_at.is_none() {
                device.save_marker.clear(&self.events);
            }
            events.push(Event::OctoSaveHeld { held: false });
            return events;
        }
        device.save_at = None;
        device.hold_for_change(&mut self.held_saves, wrote, &self.events);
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
