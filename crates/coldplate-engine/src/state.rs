use std::collections::BTreeMap;
use std::fs;
use std::io;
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
        if self.changed.is_none() {
            return Ok(());
        }
        if let Some(path) = &self.path {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let temporary = path.with_extension("json.tmp");
            fs::write(&temporary, serde_json::to_string_pretty(&self.stored)?)?;
            fs::rename(temporary, path)?;
        }
        self.changed = None;
        Ok(())
    }
}
