use std::path::Path;

use coldplate_proto::highflow::{Difference, Names, Setting, Settings, Status};
use serde::{Deserialize, Serialize};

use super::{Section, apply, changes, names, section};
use crate::SettingChange;
use crate::hex;
use crate::i18n::{tr, trf};

pub const FILE_NAME: &str = "highflow-settings.json";
const FORMAT: &str = "coldplate-highflow-next-1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub serial: String,
    pub firmware: u16,
    pub demo: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    device: Target,
    settings: String,
    names: String,
}

pub struct Backup {
    pub device: Target,
    settings: Settings,
    names: Names,
}

pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    crate::folders::read_backup(path, || tr("Choose a small high flow NEXT backup file."))
}

impl Target {
    pub fn from_status(status: &Status) -> Self {
        let (first, second) = status.serial;
        Self {
            serial: format!("{first:05}-{second:05}"),
            firmware: status.firmware,
            demo: false,
        }
    }

    pub fn backup(&self, settings: &Settings, names: &Names) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(&File {
            format: FORMAT.into(),
            device: self.clone(),
            settings: hex::encode(settings.as_report()),
            names: hex::encode(names.as_report()),
        })
        .map_err(|e| e.to_string())
    }

    pub fn open(&self, bytes: &[u8]) -> Result<Backup, String> {
        let invalid = || {
            tr("Choose a Coldplate high flow NEXT backup with valid settings and names checksums.")
        };
        if bytes.len() as u64 > crate::folders::BACKUP_LIMIT {
            return Err(invalid());
        }
        let file: File = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if file.format != FORMAT {
            return Err(invalid());
        }
        if self.demo != file.device.demo {
            return Err(tr(
                "Use a demo backup in the demo and a device backup on hardware.",
            ));
        }
        if self.serial.is_empty() || self.serial != file.device.serial {
            return Err(tr(
                "This backup belongs to another high flow NEXT. Select that meter and try again.",
            ));
        }
        if self.firmware != file.device.firmware {
            return Err(trf(
                "The backup is for firmware {0}. This high flow NEXT reports firmware {1}.",
                &[&file.device.firmware, &self.firmware],
            ));
        }
        let settings = Settings::from_report(&hex::decode(&file.settings).ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        let names = Names::from_report(&hex::decode(&file.names).ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        Ok(Backup {
            device: file.device,
            settings,
            names,
        })
    }
}

fn restorable_section(setting: Setting) -> Option<Section> {
    section(setting).filter(|page| {
        matches!(
            page,
            Section::Calibration
                | Section::Display
                | Section::Alarms
                | Section::Standby
                | Section::Lighting
        )
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Retained {
    pub settings: Vec<Difference>,
    pub names: bool,
    pub unknown: bool,
}

impl Backup {
    pub fn settings(&self, current: &Settings, page: Section) -> Result<Option<Settings>, String> {
        let edits: Vec<_> = current
            .differences(&self.settings)
            .into_iter()
            .filter(|d| restorable_section(d.setting) == Some(page))
            .map(|d| SettingChange {
                name: d.setting.to_string(),
                value: d.to,
            })
            .collect();
        if edits.is_empty() {
            return Ok(None);
        }
        let after = apply(current, &edits)?;
        if apply(&after, &changes(&after, current)).as_ref() != Ok(current) {
            return Err(tr(
                "Coldplate cannot undo this page exactly. Leave it unchanged.",
            ));
        }
        Ok(Some(after))
    }

    pub fn names(&self, current: &Names) -> Result<Option<Names>, String> {
        let edits = names::changes(current, &self.names);
        if edits.is_empty() {
            return Ok(None);
        }
        names::renamed(current, &edits).map(Some)
    }

    pub fn retained(&self, settings: &Settings, names: &Names) -> Retained {
        Retained {
            settings: settings
                .differences(&self.settings)
                .into_iter()
                .filter(|d| restorable_section(d.setting).is_none())
                .collect(),
            names: self
                .names(names)
                .is_ok_and(|proposed| proposed.as_ref().unwrap_or(names) != &self.names),
            unknown: !settings.unexplained_differences(&self.settings).is_empty(),
        }
    }

    pub fn keeps_other_values(&self, settings: &Settings, names: &Names) -> bool {
        self.retained(settings, names) != Retained::default()
    }
}
