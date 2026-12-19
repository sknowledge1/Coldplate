use std::path::Path;

use coldplate_proto::farbwerk360::{Controller, Route, Setting, Settings, Status};
use serde::{Deserialize, Serialize};

use super::{Edit, Slot, apply, changes, invalid, put_back_edit};
use crate::i18n::{tr, trf};
use crate::{SettingChange, folders, hex};

pub const FILE_NAME: &str = "farbwerk360-settings.json";
const FORMAT: &str = "coldplate-farbwerk360-1";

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
}

pub struct Backup {
    pub device: Target,
    settings: Settings,
}

pub struct ReturnPreview {
    pub route: Route,
    pub keeps_other_values: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Sensors,
    Rgbpx,
}

pub fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    folders::read_backup(path, || tr("Choose a small farbwerk 360 backup file."))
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

    pub fn backup(&self, settings: &Settings) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(&File {
            format: FORMAT.into(),
            device: self.clone(),
            settings: hex::encode(settings.as_report()),
        })
        .map_err(|e| e.to_string())
    }

    pub fn open(&self, bytes: &[u8]) -> Result<Backup, String> {
        let invalid =
            || tr("Choose a Coldplate farbwerk 360 backup with a valid settings checksum.");
        if bytes.len() as u64 > folders::BACKUP_LIMIT {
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
                "This backup belongs to another farbwerk 360. Select that device and try again.",
            ));
        }
        if self.firmware != file.device.firmware {
            return Err(trf(
                "The backup is for firmware {0}. This farbwerk 360 reports firmware {1}.",
                &[&file.device.firmware, &self.firmware],
            ));
        }
        let settings = Settings::from_report(&hex::decode(&file.settings).ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        Ok(Backup {
            device: file.device,
            settings,
        })
    }
}

fn unused(current: &Settings, setting: Setting) -> bool {
    matches!(setting, Setting::Led(led, _) if !current.in_use(led))
}

impl Backup {
    pub fn puts_back(&self, current: &Settings) -> bool {
        super::gapless(current)
            .and_then(Controller::new)
            .is_some_and(|led| self.settings.in_use(led))
    }

    pub fn put_back(&self, current: &Settings, read: u32) -> Result<(Settings, Edit), String> {
        put_back_edit(current, &self.settings, read)
    }

    pub fn preview_put_back(&self, current: &Settings) -> Result<ReturnPreview, String> {
        let (after, edit) = self.put_back(current, 0)?;
        let Some(Slot::Return { led }) = edit.slot else {
            return Err(invalid());
        };
        let route = after
            .placements()
            .ok_or_else(invalid)?
            .into_iter()
            .find(|route| route.controller.number() == usize::from(led))
            .ok_or_else(invalid)?;
        Ok(ReturnPreview {
            route,
            keeps_other_values: self.keeps_other_values(&after),
        })
    }

    pub fn saved(&self) -> &Settings {
        &self.settings
    }

    pub fn keeps_other_values(&self, current: &Settings) -> bool {
        !current.unexplained_differences(&self.settings).is_empty()
            || current
                .differences(&self.settings)
                .iter()
                .any(|d| unused(current, d.setting))
    }

    pub fn settings(&self, current: &Settings, page: Page) -> Result<Option<Settings>, String> {
        if page == Page::Rgbpx {
            let controllers = |settings: &Settings| {
                let mut leds = settings
                    .placements()?
                    .into_iter()
                    .map(|r| r.controller)
                    .collect::<Vec<_>>();
                leds.sort_unstable();
                Some(leds)
            };
            let active = controllers(current);
            if active.is_none() || active != controllers(&self.settings) {
                return Err(tr(
                    "RGBpx needs the same active LED controllers in the backup and on the device.",
                ));
            }
        }
        let edits: Vec<_> = current
            .differences(&self.settings)
            .into_iter()
            .filter(|d| {
                matches!(d.setting, Setting::TemperatureOffset(_)) == (page == Page::Sensors)
                    && !unused(current, d.setting)
            })
            .filter_map(|d| {
                Some(SettingChange {
                    name: d.setting.to_string(),
                    value: d.to?,
                })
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
}
