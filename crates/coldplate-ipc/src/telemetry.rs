use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::folders::{self, Folders};
use crate::{package, taking};

pub const HOST: &str = "coldplate-telemetry.fancy-hill-3ee9.workers.dev";

struct Storage {
    directory: PathBuf,
    earlier: Vec<PathBuf>,
}

impl Storage {
    fn open() -> io::Result<Self> {
        if let Some(path) = folders::named() {
            return Ok(Self {
                directory: Folders::under(&path).state.with_file_name("telemetry"),
                earlier: Vec::new(),
            });
        }
        let directory = package::shared_file()
            .filter(|file| file.is_absolute())
            .ok_or_else(|| io::Error::other("no Coldplate folder"))?
            .with_file_name("telemetry");
        let earlier = taking::older_folders()
            .chain(Folders::shared())
            .map(|folder| folder.state.with_file_name("telemetry"))
            .collect();
        Ok(Self { directory, earlier })
    }

    fn enabled(&self) -> io::Result<bool> {
        if has_off(&self.directory)? {
            return Ok(false);
        }
        for directory in &self.earlier {
            if has_off(directory)? {
                self.disable()?;
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn disable(&self) -> io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        match File::create_new(self.directory.join("off")) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
            result => result?.sync_all()?,
        }
        folders::sync_dir(&self.directory);
        Ok(())
    }
}

fn has_off(directory: &Path) -> io::Result<bool> {
    match directory.join("off").symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn enabled() -> io::Result<bool> {
    Storage::open()?.enabled()
}

pub fn set_enabled(on: bool) -> io::Result<()> {
    let storage = Storage::open()?;
    if !on {
        return storage.disable();
    }
    for directory in storage.earlier.iter().chain([&storage.directory]) {
        match fs::remove_file(directory.join("off")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            result => result?,
        }
        folders::sync_dir(directory);
    }
    Ok(())
}

pub struct Due {
    _lock: File,
    next: PathBuf,
}

fn now() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .map_err(io::Error::other)
}

fn deadline(path: &Path) -> io::Result<u64> {
    match fs::read_to_string(path) {
        Ok(text) => text.trim().parse().map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

impl Due {
    pub fn claim(directory: &Path) -> io::Result<Option<Self>> {
        let storage = Storage::open()?;
        if !storage.enabled()? {
            return Ok(None);
        }
        fs::create_dir_all(directory)?;
        let lock = File::open(directory)?;
        lock.try_lock().map_err(io::Error::from)?;
        let name = folders::own_mark().map_or_else(|| "next".into(), |mark| format!("next-{mark}"));
        let next = directory.join(&name);
        let current = deadline(&next)?;
        let mut latest = current;
        for folder in storage.earlier.iter().chain([&storage.directory]) {
            latest = latest.max(deadline(&folder.join("next"))?);
            if folder != directory && name != "next" {
                latest = latest.max(deadline(&folder.join(&name))?);
            }
        }
        let time = now()?;
        if latest > time {
            if latest != current {
                folders::write_synced(&next, latest.to_string().as_bytes())?;
            }
            return Ok(None);
        }
        if !storage.enabled()? {
            return Ok(None);
        }
        let report = Self { _lock: lock, next };
        report.defer(6 * 60 * 60)?;
        Ok(Some(report))
    }

    fn defer(&self, seconds: u64) -> io::Result<()> {
        folders::write_synced(
            &self.next,
            now()?.saturating_add(seconds).to_string().as_bytes(),
        )
    }

    pub fn next_week(self) -> io::Result<()> {
        self.defer(7 * 24 * 60 * 60)
    }
}
