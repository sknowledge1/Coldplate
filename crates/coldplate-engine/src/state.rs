use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub use coldplate_ipc::state::{AlarmsOff, Carried, DeviceSeen, Stored};

const SAVE_DELAY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    FirstRun,
    Read,
    Damaged([u8; 32]),
    Inaccessible,
}

pub struct State {
    path: Option<PathBuf>,
    pub stored: Stored,
    source: Source,
    changed: Option<Instant>,
    saving: Option<JoinHandle<io::Result<()>>>,
}

fn fingerprint(bytes: &[u8]) -> [u8; 32] {
    let mut result = [0; 32];
    result.copy_from_slice(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes).as_ref());
    result
}

fn read(path: &Path) -> (Source, Stored) {
    match coldplate_ipc::state::read(path) {
        Ok(Some(bytes)) => match Stored::decode(&bytes) {
            Ok(stored) => (Source::Read, stored),
            Err(_) => (Source::Damaged(fingerprint(&bytes)), Stored::default()),
        },
        Ok(None) => (Source::FirstRun, Stored::default()),
        Err(_) => (Source::Inaccessible, Stored::default()),
    }
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let temporary = path.with_added_extension("tmp");
    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temporary, path)?;
    fs::File::open(folder)?.sync_all()
}

impl State {
    pub fn load(path: Option<PathBuf>) -> Self {
        let (source, stored) = path
            .as_deref()
            .map_or_else(|| (Source::FirstRun, Stored::default()), read);
        Self {
            path,
            stored,
            source,
            changed: None,
            saving: None,
        }
    }

    pub fn holds_settings(&self) -> bool {
        self.blocked() || self.stored.check_alarms
    }

    pub fn blocked(&self) -> bool {
        matches!(self.source, Source::Damaged(_) | Source::Inaccessible)
    }

    pub fn damaged(&self) -> Option<String> {
        match self.source {
            Source::Damaged(hash) => Some(coldplate_ipc::hex::encode(&hash)),
            _ => None,
        }
    }

    pub fn retry(&mut self) -> bool {
        if !self.blocked() {
            return false;
        }
        let Some(path) = &self.path else { return false };
        let (source, stored) = read(path);
        self.source = match source {
            Source::FirstRun => Source::Inaccessible,
            other => other,
        };
        if self.source != Source::Read {
            return false;
        }
        self.stored = stored;
        self.changed = None;
        true
    }

    pub fn reset(&mut self, reviewed: &str) -> io::Result<()> {
        if self.damaged().as_deref() != Some(reviewed) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let path = self.path.as_ref().ok_or(io::ErrorKind::InvalidInput)?;
        let read_original = || {
            coldplate_ipc::state::read(path)?
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        };
        let bytes = read_original()?;
        if Source::Damaged(fingerprint(&bytes)) != self.source {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let copy = (1..=3)
            .map(|index| path.with_added_extension(format!("damaged-{index}")))
            .min_by_key(|copy| fs::symlink_metadata(copy).and_then(|m| m.modified()).ok())
            .ok_or(io::ErrorKind::InvalidInput)?;
        replace(&copy, &bytes)?;
        if read_original()? != bytes {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let stored = Stored {
            check_alarms: true,
            ..Stored::default()
        };
        replace(path, &serde_json::to_vec_pretty(&stored)?)?;
        self.source = Source::Read;
        self.stored = stored;
        self.changed = None;
        Ok(())
    }

    pub fn touch(&mut self, now: Instant) {
        if !self.blocked() {
            self.changed.get_or_insert(now);
        }
    }

    fn finish_write(&mut self) -> io::Result<()> {
        if let Some(saving) = self.saving.take() {
            saving
                .join()
                .map_err(|_| io::Error::other("state writer stopped"))??;
        }
        Ok(())
    }

    pub fn save_if_due(&mut self, now: Instant) -> io::Result<()> {
        if self
            .saving
            .as_ref()
            .is_some_and(|writer| !writer.is_finished())
        {
            return Ok(());
        }
        if let Err(error) = self.finish_write() {
            self.changed = Some(now);
            return Err(error);
        }
        if self
            .changed
            .is_some_and(|since| now.saturating_duration_since(since) >= SAVE_DELAY)
        {
            if let Some(path) = self.path.clone() {
                let stored = self.stored.clone();
                self.saving = Some(
                    thread::Builder::new()
                        .name("state".into())
                        .spawn(move || replace(&path, &serde_json::to_vec_pretty(&stored)?))?,
                );
            }
            self.changed = None;
        }
        Ok(())
    }

    pub fn save(&mut self) -> io::Result<()> {
        if self.blocked() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self.finish_write().is_err() {
            self.touch(Instant::now());
        }
        if self.changed.is_some()
            && let Some(path) = &self.path
        {
            replace(path, &serde_json::to_vec_pretty(&self.stored)?)?;
        }
        self.changed = None;
        Ok(())
    }

    pub fn save_durable(&mut self) -> io::Result<()> {
        self.touch(Instant::now());
        self.save()
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = self.finish_write();
    }
}

pub fn boot_id() -> Option<String> {
    let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_string())
}
