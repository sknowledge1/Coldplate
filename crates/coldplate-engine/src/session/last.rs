use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{ChangedNotice, Event, Request};
use coldplate_proto::octo::{Setting, Settings};

use super::asks::changes_of;
use super::{Device, Folders, Session};

const LARGEST: u64 = 65_536;

#[derive(Clone)]
pub(super) struct Replaced {
    pub(super) settings: Settings,
    pub(super) loaded: Settings,
}

pub(super) struct Last {
    settings_at: PathBuf,
    replaced_at: PathBuf,
    settings: Option<Settings>,
    replaced: Option<Replaced>,
    failed: bool,
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let entry = path.symlink_metadata().ok()?;
    (entry.is_file() && entry.len() <= LARGEST)
        .then(|| fs::read(path).ok())
        .flatten()
}

fn store(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let temporary = path.with_added_extension("tmp");
    remove(&temporary)?;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temporary, path)?;
    File::open(folder)?.sync_all()
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn both(bytes: &[u8]) -> Option<Replaced> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let (settings, loaded) = bytes.split_at(bytes.len() / 2);
    Some(Replaced {
        settings: Settings::from_report(settings).ok()?,
        loaded: Settings::from_report(loaded).ok()?,
    })
}

impl Last {
    pub(super) fn new(folders: &Folders, serial: &str, trusted: bool, now: &Settings) -> Self {
        let mut last = Self::at(folders, serial);
        last.settings = trusted
            .then(|| read(&last.settings_at))
            .flatten()
            .and_then(|report| Settings::from_report(&report).ok());
        last.replaced = read(&last.replaced_at)
            .and_then(|bytes| both(&bytes))
            .filter(|replaced| replaced.loaded == *now);
        last
    }

    fn at(folders: &Folders, serial: &str) -> Self {
        let key = coldplate_ipc::hex::encode(serial.as_bytes());
        let named = |ending: &str| folders.state.with_file_name(format!("octo-{key}.{ending}"));
        Self {
            settings_at: named("last"),
            replaced_at: named("replaced"),
            settings: None,
            replaced: None,
            failed: false,
        }
    }

    pub(super) fn remove(folders: &Folders, serial: &str) -> io::Result<()> {
        let last = Self::at(folders, serial);
        remove(&last.settings_at)?;
        remove(&last.replaced_at)
    }

    pub(super) fn settings(&self) -> Option<&Settings> {
        self.settings.as_ref()
    }

    pub(super) fn replaced(&self, now: &Settings) -> Option<&Replaced> {
        self.replaced
            .as_ref()
            .filter(|replaced| replaced.loaded == *now)
    }

    pub(super) fn keep(&mut self, settings: &Settings) -> io::Result<()> {
        if self.settings.as_ref() == Some(settings) {
            return Ok(());
        }
        self.settings = None;
        if let Err(error) = store(&self.settings_at, settings.as_report()) {
            remove(&self.settings_at)?;
            return Err(error);
        }
        self.settings = Some(settings.clone());
        Ok(())
    }

    fn replace(&mut self, replaced: Replaced) -> io::Result<()> {
        let bytes = [replaced.settings.as_report(), replaced.loaded.as_report()].concat();
        self.replaced = Some(replaced);
        store(&self.replaced_at, &bytes)
    }

    fn settle(&mut self, now: &Settings) -> io::Result<()> {
        if self.replaced.is_some() && self.replaced(now).is_none() {
            self.replaced = None;
            return remove(&self.replaced_at);
        }
        Ok(())
    }
}

impl Session {
    pub(super) fn keep_last(&mut self) {
        let Some(device) = self.device.as_mut() else {
            return;
        };
        if let Err(error) = device.last.settle(&device.settings) {
            self.events.note(&error.to_string());
        }
        if self.unresolved_profile().is_some() || self.alarms_pending() {
            return;
        }
        let Some(device) = self.device.as_mut() else {
            return;
        };
        let kept = device.last.keep(&device.settings);
        let serial = device.info.serial.clone();
        if let Some(seen) = self.unchecked_starts.get_mut(&serial) {
            seen.last_kept = kept.is_ok();
        }
        if let Some(seen) = self.state.stored.devices.get_mut(&serial)
            && seen.last_kept != kept.is_ok()
        {
            seen.last_kept = kept.is_ok();
            self.state.touch(Instant::now());
        }
        let failed_before = std::mem::replace(&mut device.last.failed, kept.is_err());
        if let Err(error) = kept
            && !failed_before
        {
            // i18n: a line of the event log; {0} says what went wrong
            let line = trf(
                "Coldplate could not keep the OCTO's last settings. If the OCTO starts with other settings, Coldplate compares them with the active profile. {0}",
                &[&error],
            );
            self.events
                .note_as(coldplate_ipc::Category::Warning.name(), &line);
        }
    }

    pub(super) fn seed_last(&mut self) {
        if let Some(device) = &self.device
            && !device.save_held
            && !device.last.failed
            && (device.last.settings().is_none()
                || self
                    .state
                    .stored
                    .devices
                    .get(&device.info.serial)
                    .is_some_and(|seen| !seen.last_kept))
        {
            self.keep_last();
        }
    }

    pub(super) fn unsaved_before(device: &Device, next: &Settings) -> Option<Settings> {
        (!Self::matches_profile(device)
            && Self::as_profile(next, 1) != Self::as_profile(&device.settings, 1))
        .then(|| device.settings.clone())
    }

    pub(super) fn note_replaced(&mut self, before: Option<Settings>) -> Vec<Event> {
        let (Some(before), Some(device)) = (before, self.device.as_mut()) else {
            return Vec::new();
        };
        let (old, new) = (
            before.get(Setting::ActiveProfile),
            device.settings.get(Setting::ActiveProfile),
        );
        let kept = device.last.replace(Replaced {
            settings: before,
            loaded: device.settings.clone(),
        });
        // i18n: a line of the event log; {0} and {1} are numbers of device profiles
        self.events.note(&trf(
            "Profile {0} replaced settings of the OCTO that were not saved in profile {1}. Undo on the Profiles page brings them back.",
            &[&new, &old],
        ));
        if let Err(error) = kept {
            // i18n: a line of the event log; {0} says what went wrong
            self.events.note(&trf(
                "Undo for the replaced settings ends when the service stops: {0}",
                &[&error],
            ));
        }
        vec![Self::profiles_event(device)]
    }

    pub(super) fn wanted_back(
        &self,
        device: &Device,
        notice: &ChangedNotice,
    ) -> Result<Settings, String> {
        if !notice.last {
            return Self::stored_profile(device, notice.profile);
        }
        device.last.settings().cloned().ok_or_else(|| {
            // i18n: why the OCTO's last settings are not written back
            tr("Coldplate cannot read the settings it last gave the OCTO. Keep the settings the OCTO has, or load a profile.")
        })
    }
    pub(super) fn replaced_changes(&self) -> Result<Request, String> {
        let gone = || {
            // i18n: why Undo after a profile switch does nothing
            tr("These settings can no longer be put back: the OCTO's settings have changed since.")
        };
        let device = self.device.as_ref().ok_or_else(gone)?;
        let replaced = device.last.replaced(&device.settings).ok_or_else(gone)?;
        if !device
            .settings
            .unexplained_differences(&replaced.settings)
            .is_empty()
        {
            // i18n: why Undo after a profile switch is refused on the web page
            return Err(tr(
                "Undo this on the Profiles page of the Coldplate window.",
            ));
        }
        let changes: Vec<_> = replaced
            .settings
            .differences(&device.settings)
            .iter()
            .map(|one| (one.setting, replaced.settings.get(one.setting)))
            .collect();
        Ok(changes_of(&changes))
    }
}
