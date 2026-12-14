use std::path::Path;

use coldplate_proto::d5next::{Channel, Mode, Settings};
use serde::{Deserialize, Serialize};

use super::{FIRST_RUNNING, Lighting, Snapshot, fan_changes, pump_changes};
use crate::i18n::{tr, trf};
use crate::{folders, hex};

pub const FILE_NAME: &str = "d5next-settings.json";
const FORMAT: &str = "coldplate-d5next-1";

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Sensors,
    Fan,
    Pump,
    Rgbpx,
}

pub struct Preview {
    pub settings: Settings,
    pub count: usize,
}

impl Target {
    fn check(&self) -> Result<(), String> {
        if self.serial.is_empty() || self.firmware < FIRST_RUNNING {
            return Err(tr(
                "A D5 NEXT backup needs a serial number and running firmware.",
            ));
        }
        Ok(())
    }

    pub fn backup(&self, settings: &Settings) -> Result<Vec<u8>, String> {
        self.check()?;
        serde_json::to_vec_pretty(&File {
            format: FORMAT.into(),
            device: self.clone(),
            settings: hex::encode(settings.as_report()),
        })
        .map_err(|e| e.to_string())
    }

    pub fn read(&self, path: &Path) -> Result<Backup, String> {
        self.open(&folders::read_backup(path, || {
            tr("Choose a small D5 NEXT backup file.")
        })?)
    }

    pub fn open(&self, bytes: &[u8]) -> Result<Backup, String> {
        self.check()?;
        let invalid = || tr("Choose a Coldplate D5 NEXT backup with a valid settings checksum.");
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
        if self.serial != file.device.serial {
            return Err(tr(
                "This backup belongs to another D5 NEXT. Select that pump and try again.",
            ));
        }
        if self.firmware != file.device.firmware {
            return Err(trf(
                "The backup is for firmware {0}. This D5 NEXT reports firmware {1}.",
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

impl Backup {
    pub fn preview(&self, state: &Snapshot, page: Page) -> Result<Option<Preview>, String> {
        if state.firmware != self.device.firmware {
            return Err(tr("Read the D5 NEXT settings again."));
        }
        let current = state.running()?;
        let (settings, count) = match page {
            Page::Sensors => {
                let offset = self.settings.coolant_correction_centidegrees();
                if current.coolant_correction_centidegrees() == offset {
                    return Ok(None);
                }
                (state.calibrated(offset)?, 1)
            }
            Page::Fan | Page::Pump => {
                let (channel, changes) = if page == Page::Fan {
                    (Channel::Fan, fan_changes(&current, &self.settings))
                } else {
                    (Channel::Pump, pump_changes(&current, &self.settings))
                };
                if changes.is_empty() {
                    return Ok(None);
                }
                let saved = self.settings.control(channel);
                if saved.mode != Mode::PowerPreset
                    && saved.source != current.control(channel).source
                {
                    return Err(match channel {
                        Channel::Fan => tr(
                            "The backup uses a different fan temperature source. Check the fan settings on this pump.",
                        ),
                        Channel::Pump => tr(
                            "The backup uses a different pump temperature source. Check the pump settings.",
                        ),
                    });
                }
                let after = match channel {
                    Channel::Fan => state.fan(&changes)?,
                    Channel::Pump => state.pump(&changes)?,
                };
                (after, changes.len())
            }
            Page::Rgbpx => {
                let before = Lighting::from(&current);
                let saved = Lighting::from(&self.settings);
                if before == saved {
                    return Ok(None);
                }
                let count = usize::from(before.brightness != saved.brightness)
                    + usize::from(before.enabled != saved.enabled)
                    + usize::from(before.effect != saved.effect)
                    + usize::from((before.hue, before.saturation) != (saved.hue, saved.saturation));
                (state.lighting(saved)?, count)
            }
        };
        Ok(Some(Preview { settings, count }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d5next::{Edit, PumpEdit};
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Status};

    #[test]
    fn restoring_one_page_preserves_other_pages_and_unknown_fields() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1019,
            demo: false,
        };
        let status = Status {
            firmware: target.firmware,
            coolant_centidegrees: Some(2800),
            ..Default::default()
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x42..0x44].copy_from_slice(&6000_u16.to_be_bytes());
        bytes[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x297] = 1;
        bytes[0xef] = 0x81;
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let state = Snapshot::new(&status, &current);
        let mut saved = bytes;
        saved[0x2d..0x2f].copy_from_slice(&(-50_i16).to_be_bytes());
        saved[0x42..0x44].copy_from_slice(&5000_u16.to_be_bytes());
        saved[0x39..0x3b].copy_from_slice(&2500_u16.to_be_bytes());
        saved[0xed] = 126;
        saved[0xef] = 2;
        for i in [
            0x2f,
            0x38,
            0x45,
            0x96,
            0x9a,
            0x297 + 1,
            0x320,
            0x324,
            0x325,
            0x326,
        ] {
            saved[i] ^= 1;
        }
        seal_report(&mut saved);
        let settings = Settings::from_report(&saved).unwrap();
        let file = target.open(&target.backup(&settings).unwrap()).unwrap();
        let mut pump = saved;
        pump[0x9a] = bytes[0x9a];
        seal_report(&mut pump);
        let pump = target
            .open(
                &target
                    .backup(&Settings::from_report(&pump).unwrap())
                    .unwrap(),
            )
            .unwrap();
        assert!(file.preview(&state, Page::Pump).is_err());
        for (page, offsets, file) in [
            (Page::Sensors, &[0x2d, 0x2e][..], &file),
            (Page::Fan, &[0x42, 0x43], &file),
            (Page::Pump, &[0x39, 0x3a, 0x96], &pump),
            (Page::Rgbpx, &[0xed, 0xef], &file),
        ] {
            let change = file.preview(&state, page).unwrap().unwrap();
            let mut expected = bytes;
            for &i in offsets {
                expected[i] = if i == 0xef { bytes[i] | 2 } else { saved[i] };
            }
            seal_report(&mut expected);
            assert_eq!(change.settings.as_report(), expected);
            if page == Page::Pump {
                let edit = |confirm_pump| {
                    Edit::Pump(PumpEdit {
                        read: 1,
                        changes: pump_changes(&current, &change.settings),
                        confirm_pump,
                    })
                };
                assert!(edit(false).apply(&state).is_err());
                assert_eq!(edit(true).apply(&state).unwrap(), change.settings);
            }
            let written = Snapshot::new(&status, &change.settings);
            assert!(file.preview(&written, page).unwrap().is_none());
            let undo = target.open(&target.backup(&current).unwrap()).unwrap();
            assert_eq!(
                undo.preview(&written, page).unwrap().unwrap().settings,
                current
            );
        }
    }
}
