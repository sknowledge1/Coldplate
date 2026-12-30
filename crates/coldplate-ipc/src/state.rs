use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::{ChangedNotice, Unit};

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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub held_sensors: BTreeMap<String, BTreeMap<usize, u8>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_boot: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub alarms_off: BTreeMap<String, AlarmsOff>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub check_alarms: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_alarms_for: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub read: BTreeMap<String, BTreeSet<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub speed_scales: BTreeMap<String, SpeedHistory>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub flow_scale_noted: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carried: Option<Carried>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Carried {
    pub boot: String,
    pub profile: Option<u8>,
    pub inputs: BTreeMap<String, f64>,
    pub rules: RuleTimers,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleTimers {
    pub holds: Vec<Vec<RuleHold>>,
    pub rounds_from: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuleHold {
    pub since: Option<u64>,
    pub counting: bool,
    pub lost_at: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedHistory {
    pub manual: bool,
    pub current: u32,
    pub previous: u32,
    pub samples: u32,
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
    pub last_kept: bool,
}

pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => fs::read(path).map(Some),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Stored {
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if !bytes.trim_ascii_start().starts_with(b"{") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let stored: Self = serde_json::from_slice(bytes)?;
        if stored
            .alarms_off
            .values()
            .any(|record| record.alarms.count_ones() != 1 || record.alarms > 1 << 12)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(stored)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recovery {
    Inaccessible,
    Damaged {
        digest: String,
    },
    Alarms {
        serial: String,
        enabled: Vec<String>,
    },
}

impl Recovery {
    pub fn text(&self) -> String {
        match self {
            Self::Inaccessible => tr(
                "Coldplate cannot read its service state. Restore access and try again. Settings writes, automatic profile restoration and guarded shutdowns are on hold. Sensor feeds continue.",
            ),
            Self::Damaged { .. } => tr(
                "Coldplate cannot use its service state. Restore a good copy or reset the state. Settings writes, automatic profile restoration and guarded shutdowns are on hold. Sensor feeds continue.",
            ),
            Self::Alarms { .. } => tr(
                "The service state was reset. Check the OCTO alarms before saving settings or names. An alarm may have been off temporarily.",
            ),
        }
    }

    pub fn question(&self) -> Option<String> {
        match self {
            Self::Inaccessible => None,
            Self::Damaged { .. } => Some(tr(
                "Keep a private copy and reset the service state? Coldplate keeps the last three damaged copies. You lose saved inputs, speed scale choices and peaks, the chosen profile, the shutdown count and unanswered restart and alarm warnings. Guarded shutdowns can run again.",
            )),
            Self::Alarms { enabled, .. } => {
                let list = if enabled.is_empty() {
                    tr("None")
                } else {
                    enabled.join(", ")
                };
                // i18n: {0} lists the alarms currently switched on, or says none
                Some(trf(
                    "Alarms switched on now: {0}. All others are off. Allow saves with these switches? Check the Alarms page and turn any missing alarm back on before saving other changes.",
                    &[&list],
                ))
            }
        }
    }
}
