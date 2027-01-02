use std::path::Path;

use coldplate_proto::d5next::{
    Channel, FLOW_PULSES, FanField, Mode, Names, SensorField, Settings, Source,
};
use serde::{Deserialize, Serialize};

use super::{
    FIRST_RUNNING, Lighting, Snapshot, alarm_changes, changes_factors, control_changes,
    display_changes, sensor_changes,
};
use crate::i18n::{tr, trf};
use crate::{SettingChange, folders, hex};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    names: Option<String>,
}

pub struct Backup {
    pub device: Target,
    settings: Settings,
    pub names: Option<Names>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Sensors,
    Fan,
    Pump,
    Alarms,
    Display,
    Rgbpx,
}

pub struct Preview {
    pub settings: Settings,
    pub count: usize,
}

fn source_name(source: Source) -> String {
    match source.0 {
        0 => tr("Coolant"),
        n @ 1..=8 => trf("Software sensor {0}", &[&n]),
        0xFFFF => tr("None"),
        _ => tr("Unknown"),
    }
}

fn other_source(channel: Channel, device: Source, backup: Source) -> String {
    let (device, backup) = (source_name(device), source_name(backup));
    match channel {
        // i18n: {0} is the fan's temperature source on the D5 NEXT, {1} the one in the backup, such as Coolant or Software sensor 2
        Channel::Fan => trf(
            "Fan temperature source: D5 NEXT {0}, backup {1} (numbering unconfirmed). Coldplate cannot change it.",
            &[&device, &backup],
        ),
        // i18n: {0} is the pump's temperature source on the D5 NEXT, {1} the one in the backup, such as Coolant or Software sensor 2
        Channel::Pump => trf(
            "Pump temperature source: D5 NEXT {0}, backup {1} (numbering unconfirmed). Coldplate cannot change it.",
            &[&device, &backup],
        ),
    }
}

const STRUCTURE: std::ops::Range<usize> = 1..3;

fn same_structure(current: &[u8], saved: &[u8]) -> Result<(), String> {
    if current.get(STRUCTURE) != saved.get(STRUCTURE) {
        return Err(tr(
            "This backup has another settings structure than the D5 NEXT.",
        ));
    }
    Ok(())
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
        self.backup_with(settings, None)
    }

    pub fn backup_with(
        &self,
        settings: &Settings,
        names: Option<&Names>,
    ) -> Result<Vec<u8>, String> {
        self.check()?;
        serde_json::to_vec_pretty(&File {
            format: FORMAT.into(),
            device: self.clone(),
            settings: hex::encode(settings.as_report()),
            names: names.map(|names| hex::encode(names.as_report())),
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
        let settings = Settings::from_report(&hex::decode(&file.settings).ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        let names = file
            .names
            .map(|names| {
                Names::from_report(&hex::decode(&names).ok_or_else(invalid)?).map_err(|_| invalid())
            })
            .transpose()?;
        Ok(Backup {
            device: self.clone(),
            settings,
            names,
        })
    }
}

impl Backup {
    pub fn preview(&self, state: &Snapshot, page: Page) -> Result<Option<Preview>, String> {
        if state.firmware != self.device.firmware {
            return Err(tr("Read the D5 NEXT settings again."));
        }
        let current = state.running()?;
        same_structure(current.as_report(), self.settings.as_report())?;
        let (settings, count) = match page {
            Page::Sensors => {
                let mut changes = sensor_changes(&current, &self.settings);
                if self.unsupported_pulses(&current).is_some() {
                    changes.retain(|change| change.name != SensorField::FlowPulses.name());
                }
                if changes.is_empty() {
                    return Ok(None);
                }
                (state.sensors(&changes)?, changes.len())
            }
            Page::Alarms => {
                let changes = alarm_changes(&current, &self.settings);
                if changes.is_empty() {
                    return Ok(None);
                }
                let new = Snapshot {
                    previous_alarms: Vec::new(),
                    original_alarms: Vec::new(),
                    ..state.clone()
                };
                (new.alarms(&changes)?, changes.len())
            }
            Page::Display => {
                let changes = display_changes(&current, &self.settings);
                if changes.is_empty() {
                    return Ok(None);
                }
                (state.display(&changes)?, changes.len())
            }
            Page::Fan | Page::Pump => {
                let channel = if page == Page::Fan {
                    Channel::Fan
                } else {
                    Channel::Pump
                };
                let saved = self.settings.control(channel);
                let source = current.control(channel).source;
                if matches!(saved.mode, Mode::TargetTemperature | Mode::Curve)
                    && saved.source != source
                {
                    return Err(other_source(channel, source, saved.source));
                }
                let changes =
                    control_changes(channel, &current, &self.settings).unwrap_or_default();
                if changes.is_empty() {
                    return Ok(None);
                }
                let after = match channel {
                    Channel::Fan => state.fan(&changes)?,
                    Channel::Pump => state.pump(&changes)?,
                };
                let factors = FanField::FACTORS.map(FanField::name);
                let own = |change: &&SettingChange| !factors.contains(&change.name);
                let speed = changes_factors(channel, &current, &after);
                let count = changes.iter().filter(own).count() + usize::from(speed);
                (after, count)
            }
            Page::Rgbpx => {
                let before = Lighting::from(&current);
                let saved = Lighting::from(&self.settings);
                if before == saved {
                    return Ok(None);
                }
                let count = Lighting::changes(&current, &self.settings).len()
                    + usize::from(Lighting::changes_effect(&current, &self.settings));
                (state.lighting(&saved)?, count)
            }
        };
        Ok(Some(Preview { settings, count }))
    }

    pub fn names(&self, current: &Names) -> Result<&Names, String> {
        let saved = self
            .names
            .as_ref()
            .ok_or_else(|| tr("This backup has no names. The names on the D5 NEXT stay."))?;
        same_structure(current.as_report(), saved.as_report())?;
        Ok(saved)
    }

    pub fn unsupported_pulses(&self, current: &Settings) -> Option<u16> {
        let saved = self.settings.flow_pulses();
        (saved != current.flow_pulses() && !FLOW_PULSES.contains(&saved)).then_some(saved)
    }

    pub fn keeps_unknown(&self, current: &Settings) -> bool {
        !current.unexplained_differences(&self.settings).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d5next::{Edit, PumpEdit, needs_newer_limit, pump_changes};
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{
        NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Status,
    };
    use coldplate_proto::octo::{Effect, LedRecord};

    #[test]
    fn a_flow_backup_restores_the_pump_whatever_its_unused_temperature_source() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1027,
            demo: false,
        };
        let status = Status {
            firmware: target.firmware,
            coolant_centidegrees: Some(2800),
            alarm_word: Some(0),
            ..Default::default()
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let state = Snapshot::new(&status, &current);
        let mut saved = bytes;
        saved[0x96] = 3;
        saved[0x99..0x9b].copy_from_slice(&5_u16.to_be_bytes());
        saved[0xeb..0xed].copy_from_slice(&1200_u16.to_be_bytes());
        seal_report(&mut saved);
        let file = target
            .open(
                &target
                    .backup(&Settings::from_report(&saved).unwrap())
                    .unwrap(),
            )
            .unwrap();
        let restored = file.preview(&state, Page::Pump).unwrap().unwrap();
        assert_eq!(restored.count, 2);
        let control = restored.settings.control(Channel::Pump);
        assert_eq!(control.mode, Mode::Flow);
        assert_eq!(control.flow_decilitres, Some(1200));
        assert_eq!(control.source, Source(0));
    }

    #[test]
    fn names_travel_beside_the_settings_and_older_files_open_without_them() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1027,
            demo: false,
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        seal_report(&mut bytes);
        let settings = Settings::from_report(&bytes).unwrap();
        let mut report = [0; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        report[2] = 3;
        report[27..31].copy_from_slice(b"Loop");
        seal_report(&mut report);
        let names = Names::from_report(&report).unwrap();
        let old = target.backup(&settings).unwrap();
        assert!(!String::from_utf8_lossy(&old).contains("names"));
        assert_eq!(target.open(&old).unwrap().names, None);
        let new = target.backup_with(&settings, Some(&names)).unwrap();
        assert_eq!(target.open(&new).unwrap().names, Some(names));
        let broken = String::from_utf8(new)
            .unwrap()
            .replace("4c6f6f70", "4c6f6f71");
        assert!(target.open(broken.as_bytes()).is_err());
    }

    #[test]
    fn a_sensors_backup_brings_the_flow_sensor_back_but_keeps_the_pump_s_for_an_unsupported_one() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1027,
            demo: false,
        };
        let status = Status {
            firmware: target.firmware,
            coolant_centidegrees: Some(2800),
            alarm_word: Some(0),
            ..Default::default()
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x29..0x2f].copy_from_slice(&[0, 0x93, 0, 0, 0xff, 0xe7]);
        bytes[0x96] = 3;
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let state = Snapshot::new(&status, &current);
        for (words, kept, expected, count) in [
            (
                [0, 0xad, 0x01, 0xf2, 0, 50],
                None,
                [0, 0xad, 0x01, 0xf2, 0, 50],
                3,
            ),
            (
                [0x01, 0x4d, 0, 0, 0, 50],
                Some(333),
                [0, 0x93, 0, 0, 0, 50],
                1,
            ),
            (
                [0x01, 0x4d, 0, 0, 0xff, 0xe7],
                Some(333),
                [0, 0x93, 0, 0, 0xff, 0xe7],
                0,
            ),
        ] {
            let sealed = |words: [u8; 6]| {
                let mut bytes = bytes;
                bytes[0x29..0x2f].copy_from_slice(&words);
                seal_report(&mut bytes);
                Settings::from_report(&bytes).unwrap()
            };
            let file = target
                .open(&target.backup(&sealed(words)).unwrap())
                .unwrap();
            assert_eq!(file.unsupported_pulses(&current), kept);
            assert!(!file.keeps_unknown(&current));
            match file.preview(&state, Page::Sensors).unwrap() {
                Some(change) => {
                    let edit = |confirm_pump| {
                        Edit::Sensors(PumpEdit {
                            read: 1,
                            changes: sensor_changes(&current, &change.settings),
                            confirm_pump,
                        })
                    };
                    assert_eq!(edit(false).apply(&state).is_err(), kept.is_none());
                    assert_eq!(edit(true).apply(&state).as_ref(), Ok(&change.settings));
                    assert_eq!((change.settings, change.count), (sealed(expected), count));
                }
                None => assert_eq!(count, 0),
            }
        }
    }

    #[test]
    fn a_backup_from_another_firmware_is_restored_only_in_the_same_structure() {
        let old = Target {
            serial: "00000-00006".into(),
            firmware: 1019,
            demo: false,
        };
        let now = Target {
            firmware: 4321,
            ..old.clone()
        };
        let sealed = |structure: u8, offset: i16| {
            let mut bytes = [0; SETTINGS_REPORT_LEN];
            bytes[0] = SETTINGS_REPORT_ID;
            bytes[2] = structure;
            seal_report(&mut bytes);
            let settings = Settings::from_report(&bytes).unwrap();
            settings.with_offset(offset).unwrap()
        };
        let named = |structure: u8| {
            let mut report = [0; NAMES_REPORT_LEN];
            report[0] = NAMES_REPORT_ID;
            report[2] = structure;
            seal_report(&mut report);
            Names::from_report(&report).unwrap()
        };
        let status = Status {
            firmware: now.firmware,
            coolant_centidegrees: Some(2800),
            alarm_word: Some(0),
            ..Default::default()
        };
        let state = Snapshot::new(&status, &sealed(3, 0));
        let saved = |structure| {
            let bytes = old.backup_with(&sealed(structure, 50), Some(&named(structure)));
            now.open(&bytes.unwrap()).unwrap()
        };
        let file = saved(3);
        assert_eq!(file.device, now);
        let change = file.preview(&state, Page::Sensors).unwrap().unwrap();
        assert_eq!((change.settings, change.count), (sealed(3, 50), 1));
        assert!(file.names(&named(3)).is_ok());
        let other = saved(4);
        assert!(other.preview(&state, Page::Sensors).is_err());
        assert!(other.names(&named(3)).is_err());
    }

    #[test]
    fn a_controller_speed_counts_as_one_change_and_returns_byte_for_byte() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1027,
            demo: false,
        };
        let status = Status {
            firmware: target.firmware,
            coolant_centidegrees: Some(2800),
            alarm_word: Some(0),
            ..Default::default()
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x96] = 1;
        seal_report(&mut bytes);
        let state = Snapshot::new(&status, &Settings::from_report(&bytes).unwrap());
        let mut saved = bytes;
        saved[0x9b..0xa7]
            .copy_from_slice(&[0x0c, 0x80, 0x75, 0x30, 0x03, 0x20, 0, 1, 0, 0, 0xff, 0xff]);
        seal_report(&mut saved);
        let saved = Settings::from_report(&saved).unwrap();
        let file = target.open(&target.backup(&saved).unwrap()).unwrap();
        let change = file.preview(&state, Page::Pump).unwrap().unwrap();
        assert_eq!(change.count, 2);
        assert_eq!(change.settings, saved);
        assert!(!file.keeps_unknown(&state.current().unwrap()));
    }

    #[test]
    fn the_settings_of_another_effect_count_beside_the_effect() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1019,
            demo: false,
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0xed] = 204;
        let rainbow = Effect::RotatingRainbow.defaults(1, 0, 6);
        bytes[0x294..0x2da].copy_from_slice(&rainbow.to_bytes());
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::new(&Status::default(), &current);
        state.firmware = target.firmware;
        state.coolant = Some(3000);
        state.alarms = Some(0);
        let count = |record: &LedRecord| {
            let saved = current.with_lighting(true, 51, record).unwrap();
            let file = target.open(&target.backup(&saved).unwrap()).unwrap();
            file.preview(&state, Page::Rgbpx).unwrap().unwrap().count
        };
        assert_eq!(count(&rainbow), 1);
        let mut record = rainbow.clone();
        record.parameters[0] += 1;
        assert_eq!(count(&record), 2);
        record.colours[0].hue += 1;
        record.colours[0].value -= 1;
        assert_eq!(count(&record), 3);
        let mut rain = Effect::Rain.defaults(1, 0, 6);
        rain.colours[0] = rainbow.colours[0];
        assert_eq!(count(&rain), 3);
    }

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
            alarm_word: Some(0),
            ..Default::default()
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x42..0x44].copy_from_slice(&6000_u16.to_be_bytes());
        bytes[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x297] = 1;
        bytes[0x36..0x38].copy_from_slice(&2000_u16.to_be_bytes());
        bytes[0x3f..0x41].copy_from_slice(&5000_u16.to_be_bytes());
        bytes[0x320..0x322].copy_from_slice(&0xc004_u16.to_be_bytes());
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        bytes[0xef] = 0x81;
        bytes[0x09] = 10;
        bytes[0x0d] = 1;
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let state = Snapshot::new(&status, &current);
        let mut saved = bytes;
        saved[0x2d..0x2f].copy_from_slice(&(-50_i16).to_be_bytes());
        saved[0x42..0x44].copy_from_slice(&5000_u16.to_be_bytes());
        saved[0x39..0x3b].copy_from_slice(&2500_u16.to_be_bytes());
        saved[0x36..0x38].copy_from_slice(&3000_u16.to_be_bytes());
        saved[0x3f..0x41].copy_from_slice(&4800_u16.to_be_bytes());
        saved[0xed] = 126;
        saved[0x09] = 20;
        saved[0x0a] = 0x80;
        saved[0x0b] = 0x01;
        saved[0xef] = 2;
        saved[0x324..0x326].copy_from_slice(&4000_i16.to_be_bytes());
        for i in [0x2f, 0x38, 0x45, 0x96, 0x9a, 0x297 + 1, 0x320, 0x326] {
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
        let mut coloured = bytes;
        coloured[0x2c2..0x2c6].copy_from_slice(&[2, 0xff, 204, 15]);
        seal_report(&mut coloured);
        let coloured = Settings::from_report(&coloured).unwrap();
        let coloured = target.open(&target.backup(&coloured).unwrap()).unwrap();
        let change = coloured.preview(&state, Page::Rgbpx).unwrap().unwrap();
        assert_eq!(change.count, 1);
        for (page, offsets, file) in [
            (Page::Sensors, &[0x2d, 0x2e][..], &file),
            (Page::Fan, &[0x2f, 0x36, 0x37, 0x42, 0x43], &file),
            (Page::Pump, &[0x39, 0x3a, 0x3f, 0x40, 0x96], &pump),
            (Page::Alarms, &[0x324, 0x325], &file),
            (Page::Display, &[0x09, 0x0a], &file),
            (Page::Rgbpx, &[0xed, 0xef, 0x298], &file),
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

    #[test]
    fn a_backup_restores_switches_and_maxima_and_names_both_sources() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1019,
            demo: false,
        };
        let status = Status {
            firmware: target.firmware,
            coolant_centidegrees: Some(2800),
            alarm_word: Some(0),
            ..Default::default()
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x2f] = 0x01;
        for at in [0x32, 0x36, 0x3b, 0x3f] {
            bytes[at..at + 2].copy_from_slice(&5000_u16.to_be_bytes());
        }
        bytes[0x297] = 1;
        bytes[0x320..0x322].copy_from_slice(&0x0004_u16.to_be_bytes());
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let pump = Settings::from_report(&bytes).unwrap();
        let file = target.open(&target.backup(&pump).unwrap()).unwrap();
        assert!(!file.keeps_unknown(&pump));

        let mut changed = bytes;
        changed[0x2f] = 0x02;
        changed[0x3f..0x41].copy_from_slice(&4800_u16.to_be_bytes());
        changed[0x36..0x38].copy_from_slice(&3000_u16.to_be_bytes());
        changed[0x320..0x322].copy_from_slice(&0x8000_u16.to_be_bytes());
        seal_report(&mut changed);
        let changed = Settings::from_report(&changed).unwrap();
        assert!(!file.keeps_unknown(&changed));
        let state = Snapshot::new(&status, &changed);
        let alarms = file.preview(&state, Page::Alarms).unwrap().unwrap();
        assert_eq!((alarms.count, alarms.settings.alarm_enable()), (2, 0x0004));
        for (page, count, places) in [
            (Page::Fan, 3, &[0x2f, 0x36, 0x37][..]),
            (Page::Pump, 1, &[0x3f, 0x40]),
        ] {
            let change = file.preview(&state, page).unwrap().unwrap();
            let mut expected = changed.as_report().to_vec();
            for &at in places {
                expected[at] = bytes[at];
            }
            seal_report(&mut expected);
            assert_eq!(change.count, count);
            assert_eq!(change.settings.as_report(), expected);
        }
        for page in [Page::Sensors, Page::Display, Page::Rgbpx] {
            assert!(file.preview(&state, page).unwrap().is_none());
        }
        let mut other = changed.as_report().to_vec();
        other[0x52] ^= 0x05;
        seal_report(&mut other);
        assert!(file.keeps_unknown(&Settings::from_report(&other).unwrap()));

        let mut preset = bytes;
        preset[0x44..0x46].copy_from_slice(&2_u16.to_be_bytes());
        preset[0x99..0x9b].copy_from_slice(&3_u16.to_be_bytes());
        seal_report(&mut preset);
        let preset = Settings::from_report(&preset).unwrap();
        assert!(!file.keeps_unknown(&preset));
        let state = Snapshot::new(&status, &preset);
        assert!(file.preview(&state, Page::Fan).unwrap().is_none());
        assert!(file.preview(&state, Page::Pump).unwrap().is_none());

        let mut controllers = bytes;
        controllers[0x41] = 2;
        controllers[0x96] = 1;
        for (i, at) in (0x56..0x76).step_by(2).enumerate() {
            controllers[at..at + 2].copy_from_slice(&(2000 + 100 * i as i16).to_be_bytes());
        }
        seal_report(&mut controllers);
        let saved = Settings::from_report(&controllers).unwrap();
        let file = target.open(&target.backup(&saved).unwrap()).unwrap();
        controllers[0x44..0x46].copy_from_slice(&2_u16.to_be_bytes());
        controllers[0x99..0x9b].copy_from_slice(&3_u16.to_be_bytes());
        seal_report(&mut controllers);
        let other = Settings::from_report(&controllers).unwrap();
        assert!(!file.keeps_unknown(&other));
        let state = Snapshot::new(&status, &other);
        assert_eq!(
            file.preview(&state, Page::Fan).err().unwrap(),
            "Fan temperature source: D5 NEXT Software sensor 2, backup Coolant (numbering unconfirmed). Coldplate cannot change it."
        );
        assert_eq!(
            file.preview(&state, Page::Pump).err().unwrap(),
            "Pump temperature source: D5 NEXT Software sensor 3, backup Coolant (numbering unconfirmed). Coldplate cannot change it."
        );
        let back = Snapshot::new(&status, &saved);
        assert!(file.preview(&back, Page::Fan).unwrap().is_none());
    }

    #[test]
    fn a_backup_limit_needs_the_same_margin_and_range_as_a_new_limit() {
        let target = Target {
            serial: "00000-00006".into(),
            firmware: 1019,
            demo: false,
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let current = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::new(&Status::default(), &current);
        state.firmware = target.firmware;
        state.coolant = Some(3800);
        state.alarms = Some(0);
        let known = vec![SettingChange {
            name: "coolant-limit".to_owned(),
            value: 6000,
        }];
        state.previous_alarms = known.clone();
        state.original_alarms = known;
        let saved = |limit| {
            let settings = current.restoring_alarm_limit(limit).unwrap();
            target.open(&target.backup(&settings).unwrap()).unwrap()
        };
        let high = saved(6000).preview(&state, Page::Alarms).unwrap().unwrap();
        assert_eq!(high.settings, current.with_alarm_limit(6000).unwrap());
        assert!(needs_newer_limit(73, &current, &high.settings));
        assert!(!needs_newer_limit(74, &current, &high.settings));
        assert!(!needs_newer_limit(73, &high.settings, &high.settings));
        state.coolant = Some(4801);
        state.settings = hex::encode(current.with_alarm_limit(4900).unwrap().as_report());
        assert!(saved(6000).preview(&state, Page::Alarms).is_err());
        state.settings = hex::encode(current.as_report());
        state.coolant = Some(3800);
        assert!(saved(3900).preview(&state, Page::Alarms).is_err());
        let file = saved(4000);
        let change = file.preview(&state, Page::Alarms).unwrap().unwrap();
        assert!(!needs_newer_limit(73, &current, &change.settings));
        assert_eq!(change.count, 1);
        state.alarms = Some(0x200);
        assert!(file.preview(&state, Page::Alarms).is_err());
        state.alarms = None;
        assert!(file.preview(&state, Page::Alarms).is_err());
    }
}
