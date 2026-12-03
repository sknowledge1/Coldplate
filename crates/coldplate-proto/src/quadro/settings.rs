use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use super::setting::{Layout, Setting};
use super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
use crate::checksum::{report_checksum_is_valid, seal_report};

pub(crate) const STRUCTURE_VERSION: u16 = 3;
pub(crate) const STRUCTURE_VERSION_OFFSET: usize = 0x01;

#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    WrongLength { expected: usize, found: usize },
    WrongReportId { expected: u8, found: u8 },
    WrongChecksum,
    UnknownStructure { found: u16 },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, found } => f.write_str(&trn(
                "expected a settings report of {n} byte, found {0}",
                "expected a settings report of {n} bytes, found {0}",
                *expected,
                &[found],
            )),
            Self::WrongReportId { expected, found } => f.write_str(&trf(
                "expected report ID {0}, found {1}",
                &[&format!("{expected:#04x}"), &format!("{found:#04x}")],
            )),
            Self::WrongChecksum => f.write_str(&tr("the settings report has a wrong checksum")),
            Self::UnknownStructure { found } => f.write_str(&trf(
                "the settings use structure version {0}, but only version \
                 {1} is understood",
                &[found, &STRUCTURE_VERSION],
            )),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueError {
    pub setting: Setting,
    pub value: i32,
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} cannot be set to {}", self.setting, self.value)
    }
}

impl std::error::Error for ValueError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    pub setting: Setting,
    pub from: i32,
    pub to: i32,
}

impl Settings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        if report.len() != SETTINGS_REPORT_LEN {
            return Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != SETTINGS_REPORT_ID {
            return Err(SettingsError::WrongReportId {
                expected: SETTINGS_REPORT_ID,
                found: report[0],
            });
        }
        if !report_checksum_is_valid(report) {
            return Err(SettingsError::WrongChecksum);
        }
        let structure = u16::from_be_bytes([
            report[STRUCTURE_VERSION_OFFSET],
            report[STRUCTURE_VERSION_OFFSET + 1],
        ]);
        if structure != STRUCTURE_VERSION {
            return Err(SettingsError::UnknownStructure { found: structure });
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn get(&self, setting: Setting) -> i32 {
        let report = &self.report;
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        match setting.layout() {
            Layout::U8(offset) => i32::from(report[offset]),
            Layout::U16(offset) => i32::from(word(offset)),
            Layout::I16(offset) => i32::from(word(offset) as i16),
            Layout::Bit8 { offset, mask } => i32::from(report[offset] & mask != 0),
        }
    }

    pub fn set(&mut self, setting: Setting, value: i32) -> Result<(), ValueError> {
        if !setting.accepts(value) {
            return Err(ValueError { setting, value });
        }
        let report = &mut self.report;
        match setting.layout() {
            Layout::U8(offset) => report[offset] = value as u8,
            Layout::U16(offset) => {
                report[offset..offset + 2].copy_from_slice(&(value as u16).to_be_bytes());
            }
            Layout::I16(offset) => {
                report[offset..offset + 2].copy_from_slice(&(value as i16).to_be_bytes());
            }
            Layout::Bit8 { offset, mask } => {
                if value != 0 {
                    report[offset] |= mask;
                } else {
                    report[offset] &= !mask;
                }
            }
        }
        seal_report(report);
        Ok(())
    }

    pub fn differences(&self, other: &Self) -> Vec<Difference> {
        Setting::all()
            .into_iter()
            .filter_map(|setting| {
                let (from, to) = (self.get(setting), other.get(setting));
                (from != to).then_some(Difference { setting, from, to })
            })
            .collect()
    }

    pub fn unexplained_differences(&self, other: &Self) -> Vec<usize> {
        let mut known = vec![false; SETTINGS_REPORT_LEN];
        for setting in Setting::all() {
            let (start, len) = setting.layout().span();
            known[start..start + len].fill(true);
        }
        (0..SETTINGS_REPORT_LEN - 2)
            .filter(|&offset| self.report[offset] != other.report[offset] && !known[offset])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CurvePoint, Fan, TemperatureSensor};
    use super::*;

    fn blank() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&[0x00, 0x03]);
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn fan(number: usize) -> Fan {
        Fan::from_number(number).unwrap()
    }

    fn point(number: usize) -> CurvePoint {
        CurvePoint::from_number(number).unwrap()
    }

    #[track_caller]
    fn assert_writes(setting: Setting, value: i32, offset: usize, bytes: &[u8]) {
        let mut settings = blank();
        settings.set(setting, value).unwrap();
        assert_eq!(
            &settings.as_report()[offset..offset + bytes.len()],
            bytes,
            "{setting} = {value}"
        );
    }

    #[test]
    fn writes_each_fan_where_open_aqua_puts_it() {
        assert_writes(Setting::Mode(fan(1)), 0, 0x36, &[0x00]);
        assert_writes(Setting::PowerPreset(fan(1)), 10_000, 0x37, &[0x27, 0x10]);
        assert_writes(Setting::Mode(fan(2)), 2, 0x8B, &[0x02]);
        assert_writes(Setting::Source(fan(2)), 5, 0x8E, &[0x00, 0x05]);
        assert_writes(Setting::Mode(fan(3)), 1, 0xE0, &[0x01]);
        assert_writes(
            Setting::TargetTemperature(fan(3)),
            -150,
            0xE5,
            &[0xFF, 0x6A],
        );
        assert_writes(Setting::Mode(fan(4)), 3, 0x135, &[0x03]);
        assert_writes(
            Setting::StartupTemperature(fan(4)),
            2_500,
            0x148,
            &[0x09, 0xC4],
        );
        assert_writes(
            Setting::CurveTemperature(fan(4), point(1)),
            2_000,
            0x14A,
            &[0x07, 0xD0],
        );
        assert_writes(
            Setting::CurvePower(fan(4), point(16)),
            9_900,
            0x188,
            &[0x26, 0xAC],
        );
        assert_writes(Setting::FactorP(fan(1)), 1_400, 0x3D, &[0x05, 0x78]);
        assert_writes(Setting::Hysteresis(fan(1)), 20, 0x45, &[0x00, 0x14]);
    }

    #[test]
    fn writes_fan_setup_sensors_and_flow_where_open_aqua_puts_them() {
        assert_writes(Setting::HoldMinimumPower(fan(1)), 1, 0x12, &[0x01]);
        assert_writes(Setting::StartBoost(fan(1)), 1, 0x12, &[0x02]);
        assert_writes(Setting::MinimumPower(fan(1)), 2_000, 0x13, &[0x07, 0xD0]);
        assert_writes(Setting::MaximumPower(fan(2)), 10_000, 0x1E, &[0x27, 0x10]);
        assert_writes(Setting::FallbackPower(fan(4)), 5_000, 0x32, &[0x13, 0x88]);
        assert_writes(
            Setting::ChartMaximumSpeed(fan(4)),
            2_100,
            0x34,
            &[0x08, 0x34],
        );
        let sensor = TemperatureSensor::from_number(4).unwrap();
        assert_writes(
            Setting::TemperatureOffset(sensor),
            -250,
            0x10,
            &[0xFF, 0x06],
        );
        assert_writes(Setting::FlowPulsesPerLitre, 169, 0x06, &[0x00, 0xA9]);
        assert_writes(Setting::FlowCorrection, -500, 0x08, &[0xFE, 0x0C]);
    }

    #[test]
    fn refuses_values_outside_the_limits() {
        let mut settings = blank();
        let sensor = TemperatureSensor::from_number(1).unwrap();
        for (setting, bad) in [
            (Setting::PowerPreset(fan(1)), 10_001),
            (Setting::CurvePower(fan(1), point(1)), -1),
            (Setting::TargetTemperature(fan(1)), 15_001),
            (Setting::CurveTemperature(fan(1), point(1)), -5_001),
            (Setting::TemperatureOffset(sensor), 1_501),
            (Setting::Source(fan(1)), 21),
            (Setting::Mode(fan(1)), 7),
            (Setting::Mode(fan(1)), 3),
            (Setting::Mode(fan(4)), 6),
            (Setting::HoldMinimumPower(fan(1)), 2),
            (Setting::FlowPulsesPerLitre, 9),
            (Setting::FlowPulsesPerLitre, 1_001),
        ] {
            assert!(settings.set(setting, bad).is_err(), "{setting} = {bad}");
        }
        assert_eq!(settings, blank());
        assert!(settings.set(Setting::Mode(fan(1)), 6).is_ok());
        assert_eq!(
            Setting::Mode(fan(1)).parse("fan1"),
            Err(super::super::ParseValueError::OutOfRange)
        );
        assert_eq!(Setting::Source(fan(1)).parse("flow"), Ok(4));
    }

    #[test]
    fn changing_a_setting_touches_only_its_own_bytes_and_the_checksum() {
        let mut before = blank().as_report().to_vec();
        for (offset, byte) in before.iter_mut().enumerate().skip(3) {
            *byte = (offset * 7 % 251) as u8;
        }
        seal_report(&mut before);
        let before = Settings::from_report(&before).unwrap();
        for setting in Setting::all() {
            let value = [1, 0, 2, 100, 4]
                .into_iter()
                .find(|&v| setting.accepts(v) && before.get(setting) != v)
                .unwrap();
            let mut after = before.clone();
            after.set(setting, value).unwrap();
            assert_eq!(after.get(setting), value, "{setting}");
            assert!(report_checksum_is_valid(after.as_report()), "{setting}");
            assert_eq!(before.differences(&after).len(), 1, "{setting}");

            let (start, len) = setting.layout().span();
            for offset in 0..SETTINGS_REPORT_LEN - 2 {
                if !(start..start + len).contains(&offset) {
                    assert_eq!(
                        after.as_report()[offset],
                        before.as_report()[offset],
                        "{setting} changed byte {offset:#05x}"
                    );
                }
            }
        }
    }

    #[test]
    fn rejects_reports_it_must_not_trust() {
        let good = blank().as_report().to_vec();
        assert_eq!(
            Settings::from_report(&[good.as_slice(), &[0]].concat()),
            Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: SETTINGS_REPORT_LEN + 1
            })
        );
        let mut corrupted = good.clone();
        corrupted[0x100] ^= 0x01;
        assert_eq!(
            Settings::from_report(&corrupted),
            Err(SettingsError::WrongChecksum)
        );
        let mut older = good;
        older[2] = 0x02;
        seal_report(&mut older);
        assert_eq!(
            Settings::from_report(&older),
            Err(SettingsError::UnknownStructure { found: 2 })
        );
    }
}
