use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use coldplate_ipc::{ChangedNotice, Unit};
use serde::{Deserialize, Serialize};

const SAVE_DELAY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub inputs: BTreeMap<String, f64>,
    pub kept: BTreeMap<String, f64>,
    pub blocks: BTreeMap<String, f64>,
    pub profile: u8,
    pub shutdowns: u32,
    pub shutdown_times: Vec<u64>,
    pub software_units: Vec<Option<Unit>>,
    pub devices: BTreeMap<String, DeviceSeen>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_boot: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub alarms_off: BTreeMap<String, AlarmsOff>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub read: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlarmsOff {
    pub alarms: u16,
    pub checksum: u16,
    pub expected: Option<String>,
    pub failed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceSeen {
    pub starts: u32,
    pub uptime: u32,
    pub checksum: u16,
    pub firmware: u16,
    pub notice: Option<ChangedNotice>,
}

pub struct State {
    path: Option<PathBuf>,
    pub stored: Stored,
    changed: Option<Instant>,
}

impl State {
    pub fn load(path: Option<PathBuf>) -> Self {
        let stored = path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            path,
            stored,
            changed: None,
        }
    }

    pub fn touch(&mut self, now: Instant) {
        self.changed.get_or_insert(now);
    }

    pub fn save_if_due(&mut self, now: Instant) -> io::Result<()> {
        match self.changed {
            Some(since) if now.duration_since(since) >= SAVE_DELAY => {
                let saved = self.save();
                if saved.is_err() {
                    self.changed = Some(now);
                }
                saved
            }
            _ => Ok(()),
        }
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.write(!self.stored.alarms_off.is_empty())
    }

    pub fn save_durable(&mut self) -> io::Result<()> {
        self.touch(Instant::now());
        self.write(true)
    }

    fn write(&mut self, durable: bool) -> io::Result<()> {
        if self.changed.is_none() {
            return Ok(());
        }
        if let Some(path) = &self.path {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let temporary = path.with_extension("json.tmp");
            let bytes = serde_json::to_vec_pretty(&self.stored)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .mode(0o600)
                .truncate(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&temporary)?;
            file.write_all(&bytes)?;
            if durable {
                file.sync_all()?;
            }
            fs::rename(temporary, path)?;
            if durable && let Some(folder) = path.parent() {
                fs::File::open(folder)?.sync_all()?;
            }
        }
        self.changed = None;
        Ok(())
    }
}

pub fn boot_id() -> Option<String> {
    let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_string())
}
