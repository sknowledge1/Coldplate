use std::collections::HashSet;

use coldplate_proto::highflow::{Alarm, Problem, Setting, Settings};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::{SettingChange, hex};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub read: u32,
    pub changes: Vec<SettingChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
    pub previous: Option<String>,
}

impl Snapshot {
    pub fn new(firmware: u16, settings: &Settings, previous: Option<&Settings>) -> Self {
        Self {
            firmware,
            settings: hex::encode(settings.as_report()),
            previous: previous.map(|s| hex::encode(s.as_report())),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Calibration,
    Display,
}

pub fn section(setting: Setting) -> Option<Section> {
    match setting {
        Setting::InternalOffset
        | Setting::ExternalOffset
        | Setting::Coolant
        | Setting::Connector
        | Setting::CalibrationRate(_)
        | Setting::CalibrationCorrection(_)
        | Setting::WaterQualityFullAt
        | Setting::WaterQualityZeroAt => Some(Section::Calibration),
        Setting::TemperatureUnit
        | Setting::FlowUnit
        | Setting::PageChange
        | Setting::Page(_)
        | Setting::Brightness
        | Setting::IdleBrightness
        | Setting::Rotate
        | Setting::Invert
        | Setting::AutoInvert
        | Setting::DeviceKeys
        | Setting::MenuLock
        | Setting::ChartSource(_)
        | Setting::ChartInterval(_) => Some(Section::Display),
        _ => None,
    }
}

pub fn changes(before: &Settings, after: &Settings) -> Vec<SettingChange> {
    before
        .differences(after)
        .into_iter()
        .filter(|d| section(d.setting).is_some())
        .map(|d| SettingChange {
            name: d.setting.to_string(),
            value: d.to,
        })
        .collect()
}

pub fn apply(before: &Settings, changes: &[SettingChange]) -> Result<Settings, String> {
    let mut after = before.clone();
    let mut seen = HashSet::new();
    let mut flow = false;
    let mut group = None;
    for change in changes {
        let setting = change.name.parse::<Setting>().map_err(|e| e.to_string())?;
        let area = section(setting)
            .ok_or_else(|| tr("This high flow NEXT setting cannot be changed here."))?;
        if group.replace(area).is_some_and(|previous| previous != area) {
            return Err(tr("Review changes to each high flow NEXT page separately."));
        }
        if area == Section::Display && !setting.accepts(before.get(setting)) {
            return Err(tr(
                "This display setting has an unknown value. Coldplate will leave it unchanged.",
            ));
        }
        if !seen.insert(setting) {
            return Err(tr("Choose each high flow NEXT setting only once."));
        }
        after
            .set(setting, change.value)
            .map_err(|e| e.to_string())?;
        if before.get(setting) != change.value
            && matches!(
                setting,
                Setting::Coolant
                    | Setting::Connector
                    | Setting::CalibrationRate(_)
                    | Setting::CalibrationCorrection(_)
            )
        {
            flow = true;
        }
    }
    if before == &after {
        return Err(tr(
            "The device already holds these values. Nothing written.",
        ));
    }
    for problem in after.problems() {
        match (group, problem) {
            (Some(Section::Display), Problem::NoPage) => {
                return Err(tr("Keep at least one page on the meter’s display."));
            }
            (Some(Section::Calibration), Problem::CalibrationRatesNotRising) => {
                return Err(tr("Each flow rate must be higher than the one above it."));
            }
            (Some(Section::Calibration), Problem::WaterQualityPoints) => {
                return Err(tr(
                    "Conductivity at 100% water quality must be lower than at 0%.",
                ));
            }
            _ => {}
        }
    }
    if flow && after.get(Setting::Alarm(Alarm::Flow)) != 0 {
        return Err(tr(
            "The flow alarm is on. Coldplate cannot predict the flow after calibration or whether the alarm would trip.",
        ));
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::highflow::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    fn original() -> Settings {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 1;
        for i in 0..10 {
            let rate = 0x45 + 2 * i;
            bytes[rate..rate + 2].copy_from_slice(&((i as u16 + 1) * 200).to_be_bytes());
        }
        bytes[0x290..0x296].copy_from_slice(&[0xff, 0xf1, 0, 128, 1, 244]);
        bytes[0x298] = 0xa5;
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn change(name: &str, value: i32) -> SettingChange {
        SettingChange {
            name: name.into(),
            value,
        }
    }

    #[test]
    fn display_and_undo_keep_unknown_bits_and_all_sensor_settings() {
        let mut bytes = original().as_report().to_vec();
        bytes[6] = 61;
        bytes[10] = 1;
        bytes[0x15] = 0xc2;
        bytes[0x25] = 100;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let edits = [
            change("display.temperature-unit", 1),
            change("display.flow-unit", 2),
            change("display.page-change", 60),
            change("display.page1", 0),
            change("display.page4", 1),
            change("display.page16", 1),
            change("display.brightness", 2),
            change("display.idle-brightness", 3),
            change("display.rotate", 1),
            change("display.invert", 1),
            change("display.auto-invert", 1),
            change("display.keys", 0),
            change("display.menu-lock", 1),
            change("display.chart4.source", 6),
            change("display.chart4.interval", 1),
        ];
        let after = apply(&before, &edits).unwrap();
        bytes[3] = 1;
        bytes[4] = 2;
        bytes[6] = 60;
        bytes[9..11].copy_from_slice(&[0x80, 0x08]);
        bytes[15] = 2;
        bytes[16] = 3;
        bytes[0x15] = 0xff;
        bytes[0x22..0x26].copy_from_slice(&[0, 6, 0, 1]);
        seal_report(&mut bytes);
        assert_eq!(after.as_report(), bytes);
        let restored = apply(&after, &changes(&after, &before)).unwrap();
        assert_eq!(restored.as_report(), before.as_report());
    }

    #[test]
    fn display_refuses_empty_rotation_unknown_codes_and_unrelated_writes() {
        let mut bytes = original().as_report().to_vec();
        bytes[6] = 10;
        bytes[10] = 1;
        bytes[0x19] = 10;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        for edits in [
            vec![change("display.page1", 0)],
            vec![change("display.flow-unit", 1)],
            vec![change("display.page-change", 2)],
            vec![change("display.page-change", 62)],
            vec![change("display.chart1.source", 7)],
            vec![change("display.chart1.interval", 5)],
            vec![change("display.chart2.interval", 50)],
            vec![change("display.page4", 1), change("display.page04", 0)],
            vec![
                change("display.page2", 1),
                change("sensor.external.offset", 125),
            ],
            vec![change("display.brightness", 2), change("alarm.flow", 1)],
        ] {
            assert!(apply(&before, &edits).is_err());
        }
        for interval in [1, 50, 100, 300, 600, 3000, 6000] {
            assert!(apply(&before, &[change("display.chart1.interval", interval)]).is_ok());
        }
    }

    #[test]
    fn calibration_and_undo_preserve_every_other_byte() {
        let before = original();
        let edits = [
            change("sensor.internal.offset", -1500),
            change("sensor.external.offset", 1500),
            change("flow.connector", 1),
            change("flow.coolant", 1),
            change("flow.point1.correction", -5000),
            change("flow.point10.correction", 5000),
            change("flow.point1.rate", 0),
            change("flow.point10.rate", 7500),
            change("water-quality.full-at", 140),
            change("water-quality.zero-at", 550),
        ];
        let after = apply(&before, &edits).unwrap();
        let mut expected = before.as_report().to_vec();
        expected[0x2b..0x33].copy_from_slice(&[0xfa, 0x24, 0x05, 0xdc, 1, 1, 0xec, 0x78]);
        expected[0x43..0x47].copy_from_slice(&[0x13, 0x88, 0, 0]);
        expected[0x57..0x59].copy_from_slice(&[0x1d, 0x4c]);
        expected[0x292..0x296].copy_from_slice(&[0, 140, 2, 38]);
        seal_report(&mut expected);
        assert_eq!(after.as_report(), expected);
        let restored = apply(&after, &changes(&after, &before)).unwrap();
        assert_eq!(restored.as_report(), before.as_report());
    }

    #[test]
    fn calibration_rejects_unsafe_or_unrelated_writes() {
        let mut before = original();
        for edits in [
            vec![],
            vec![change("flow.coolant", 0)],
            vec![change("alarm.flow", 1)],
            vec![change("flow.connector", 2)],
            vec![change("flow.point2.rate", 200)],
            vec![change("sensor.internal.offset", -1501)],
            vec![change("flow.point1.correction", 5001)],
            vec![change("water-quality.full-at", 500)],
            vec![
                change("flow.point1.rate", 126),
                change("flow.point1.rate", 135),
            ],
        ] {
            assert!(apply(&before, &edits).is_err());
        }
        before.set(Setting::Alarm(Alarm::Flow), 1).unwrap();
        assert!(apply(&before, &[change("flow.connector", 1)]).is_err());
        assert!(apply(&before, &[change("flow.point2.rate", 410)]).is_err());
        assert!(apply(&before, &[change("sensor.external.offset", 125)]).is_ok());
    }
}
