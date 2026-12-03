use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use super::index::{Fan, LedController, TemperatureSensor};
use super::rgbpx::{LED_RECORD_LEN, LED_RECORDS_OFFSET, LedRecord};
use super::setting::{FanMode, Layout, Setting};
use super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
use crate::checksum::{report_checksum_is_valid, seal_report};

const STRUCTURE_VERSION: u16 = 2;
const STRUCTURE_VERSION_OFFSET: usize = 0x01;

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
        // i18n: {0} is the name of a setting, such as fan1.power; {1} a number
        f.write_str(&trf(
            "{0} cannot be set to {1}",
            &[&self.setting, &self.value],
        ))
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

    pub fn checksum(&self) -> u16 {
        let end = self.report.len();
        u16::from_be_bytes([self.report[end - 2], self.report[end - 1]])
    }

    pub fn get(&self, setting: Setting) -> i32 {
        let report = &self.report;
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        match setting.layout() {
            Layout::U8(offset) => i32::from(report[offset]),
            Layout::U16(offset) => i32::from(word(offset)),
            Layout::I16(offset) => i32::from(word(offset) as i16),
            Layout::Bit8 { offset, mask } => i32::from(report[offset] & mask != 0),
            Layout::Bit16 {
                offset,
                mask,
                inverted,
            } => i32::from((word(offset) & mask != 0) != inverted),
        }
    }

    pub fn mode(&self, fan: Fan) -> FanMode {
        FanMode::from(self.get(Setting::Mode(fan)) as u8)
    }

    pub fn set_mode(&mut self, fan: Fan, mode: FanMode) -> Result<(), ValueError> {
        self.set(Setting::Mode(fan), i32::from(mode))
    }

    pub fn led_record(&self, controller: LedController) -> LedRecord {
        let start = LED_RECORDS_OFFSET + LED_RECORD_LEN * controller.index();
        LedRecord::parse(&self.report[start..start + LED_RECORD_LEN])
            .unwrap_or_else(|| LedRecord::removed(0))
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
            Layout::Bit16 {
                offset,
                mask,
                inverted,
            } => {
                let mut word = u16::from_be_bytes([report[offset], report[offset + 1]]);
                if (value != 0) != inverted {
                    word |= mask;
                } else {
                    word &= !mask;
                }
                report[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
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

    pub fn refused_changes(&self, current: &Self) -> Vec<ValueError> {
        let mut limited = vec![Setting::FlowPulsesPerLitre];
        limited.extend(TemperatureSensor::all().map(Setting::TemperatureOffset));
        limited
            .into_iter()
            .map(|setting| ValueError {
                setting,
                value: self.get(setting),
            })
            .filter(|error| {
                error.value != current.get(error.setting) && !error.setting.accepts(error.value)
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
    use super::super::index::{CurvePoint, TemperatureSensor};
    use super::*;

    fn blank() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[STRUCTURE_VERSION_OFFSET + 1] = STRUCTURE_VERSION as u8;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn with_bytes(offset: usize, bytes: &[u8]) -> Settings {
        let mut report = blank().as_report().to_vec();
        report[offset..offset + bytes.len()].copy_from_slice(bytes);
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn fan(number: usize) -> Fan {
        Fan::from_number(number).unwrap()
    }

    fn sensor(number: usize) -> TemperatureSensor {
        TemperatureSensor::from_number(number).unwrap()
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
    fn writes_the_bytes_recorded_for_fan_output_and_mode() {
        assert_writes(Setting::PowerPreset(fan(8)), 500, 0x2AE, &[0x01, 0xF4]);
        assert_writes(Setting::PowerPreset(fan(8)), 10_000, 0x2AE, &[0x27, 0x10]);
        assert_writes(Setting::PowerPreset(fan(8)), 3_700, 0x2AE, &[0x0E, 0x74]);
        assert_writes(Setting::Mode(fan(8)), 1, 0x2AD, &[0x01]);
        assert_writes(Setting::Mode(fan(8)), 2, 0x2AD, &[0x02]);
        assert_writes(Setting::Mode(fan(8)), 5, 0x2AD, &[0x05]);
        assert_writes(Setting::Mode(fan(8)), 9, 0x2AD, &[0x09]);
    }

    #[test]
    fn a_fan_mode_writes_back_the_byte_it_was_read_from() {
        for raw in 0..=u8::MAX {
            assert_eq!(u8::from(FanMode::from(raw)), raw);
        }
        let mut settings = with_bytes(0x2AD, &[0x09]);
        assert_eq!(settings.mode(fan(8)), FanMode::Follows(fan(7)));
        settings.set_mode(fan(8), FanMode::Curve).unwrap();
        assert_eq!(settings.as_report()[0x2AD], 0x02);
        assert_eq!(
            with_bytes(0x2AD, &[0x0B]).mode(fan(8)),
            FanMode::Unknown(0x0B)
        );
    }

    #[test]
    fn writes_the_bytes_recorded_for_fan_setup() {
        assert_writes(Setting::MinimumPower(fan(8)), 1_000, 0x52, &[0x03, 0xE8]);
        assert_writes(Setting::MaximumPower(fan(8)), 9_000, 0x54, &[0x23, 0x28]);
        assert_writes(Setting::FallbackPower(fan(8)), 5_000, 0x56, &[0x13, 0x88]);
        assert_writes(
            Setting::ChartMaximumSpeed(fan(8)),
            2_100,
            0x58,
            &[0x08, 0x34],
        );
        assert_writes(Setting::HoldMinimumPower(fan(8)), 1, 0x51, &[0x01]);
        assert_writes(Setting::StartBoost(fan(8)), 1, 0x51, &[0x02]);
    }

    #[test]
    fn writes_the_bytes_recorded_for_the_temperature_controller() {
        assert_writes(
            Setting::TargetTemperature(fan(8)),
            3_550,
            0x2B2,
            &[0x0D, 0xDE],
        );
        assert_writes(Setting::FactorP(fan(8)), 1_234, 0x2B4, &[0x04, 0xD2]);
        assert_writes(Setting::FactorI(fan(8)), 987, 0x2B6, &[0x03, 0xDB]);
        assert_writes(Setting::FactorD(fan(8)), 123, 0x2B8, &[0x00, 0x7B]);
        assert_writes(Setting::ResetTime(fan(8)), 125, 0x2BA, &[0x00, 0x7D]);
        assert_writes(Setting::Hysteresis(fan(8)), 50, 0x2BC, &[0x00, 0x32]);
        assert_writes(Setting::Source(fan(8)), 1, 0x2B0, &[0x00, 0x01]);
        assert_writes(Setting::Source(fan(8)), 3, 0x2B0, &[0x00, 0x03]);
        assert_writes(Setting::Source(fan(8)), 4, 0x2B0, &[0x00, 0x04]);
        assert_eq!(Setting::Source(fan(8)).parse("flow"), Ok(4));
        assert_writes(Setting::Source(fan(8)), 5, 0x2B0, &[0x00, 0x05]);
        assert_writes(Setting::Source(fan(8)), 6, 0x2B0, &[0x00, 0x06]);
        assert_writes(Setting::Source(fan(8)), 0xFFFF, 0x2B0, &[0xFF, 0xFF]);
    }

    #[test]
    fn writes_the_bytes_recorded_for_the_curve() {
        assert_writes(
            Setting::StartupTemperature(fan(8)),
            2_750,
            0x2C0,
            &[0x0A, 0xBE],
        );
        assert_writes(
            Setting::CurveTemperature(fan(8), point(1)),
            2_730,
            0x2C2,
            &[0x0A, 0xAA],
        );
        assert_writes(
            Setting::CurvePower(fan(8), point(1)),
            350,
            0x2E2,
            &[0x01, 0x5E],
        );
        assert_writes(
            Setting::CurvePower(fan(8), point(2)),
            430,
            0x2E4,
            &[0x01, 0xAE],
        );
        assert_writes(
            Setting::CurveTemperature(fan(8), point(16)),
            4_440,
            0x2E0,
            &[0x11, 0x58],
        );
        assert_writes(
            Setting::CurvePower(fan(8), point(16)),
            9_900,
            0x300,
            &[0x26, 0xAC],
        );
    }

    #[test]
    fn writes_the_bytes_recorded_for_sensors_and_flow() {
        assert_writes(
            Setting::TemperatureOffset(sensor(2)),
            150,
            0x0C,
            &[0x00, 0x96],
        );
        assert_writes(
            Setting::TemperatureOffset(sensor(2)),
            -250,
            0x0C,
            &[0xFF, 0x06],
        );
        assert_writes(Setting::FlowPulsesPerLitre, 522, 0x06, &[0x02, 0x0A]);
        assert_writes(Setting::FlowCorrection, 500, 0x08, &[0x01, 0xF4]);
        assert_writes(Setting::FlowCorrection, -500, 0x08, &[0xFE, 0x0C]);
    }

    #[test]
    fn refuses_pulses_and_offsets_outside_the_kernel_drivers_limits() {
        for (setting, bad) in [
            (Setting::FlowPulsesPerLitre, 9),
            (Setting::FlowPulsesPerLitre, 1001),
            (Setting::TemperatureOffset(sensor(1)), 1_501),
            (Setting::TemperatureOffset(sensor(4)), -1_501),
        ] {
            assert!(blank().set(setting, bad).is_err(), "{setting} = {bad}");
        }
        assert_writes(Setting::FlowPulsesPerLitre, 10, 0x06, &[0x00, 0x0A]);
        assert_writes(Setting::FlowPulsesPerLitre, 1000, 0x06, &[0x03, 0xE8]);
        assert_writes(
            Setting::TemperatureOffset(sensor(1)),
            -1_500,
            0x0A,
            &[0xFA, 0x24],
        );
    }

    #[test]
    fn a_restored_report_may_keep_an_out_of_range_value_but_not_bring_one() {
        let current = with_bytes(0x06, &[0x00, 0xA9]);
        let five_pulses = with_bytes(0x06, &[0x00, 0x05]);
        assert_eq!(
            five_pulses.refused_changes(&current),
            [ValueError {
                setting: Setting::FlowPulsesPerLitre,
                value: 5
            }]
        );
        assert!(five_pulses.refused_changes(&five_pulses).is_empty());
        assert!(current.refused_changes(&five_pulses).is_empty());
        let far_offset = with_bytes(0x0C, &[0x07, 0xD0]);
        assert_eq!(far_offset.refused_changes(&blank()).len(), 1);
    }

    #[test]
    fn writes_the_bytes_recorded_for_rgbpx() {
        assert_writes(Setting::LedBrightness, 0xFC, 0x304, &[0xFC]);
        assert_eq!(blank().get(Setting::LedStripsEnabled), 1);
        assert_writes(Setting::LedStripsEnabled, 0, 0x305, &[0x00, 0x02]);
        let mut settings = blank();
        settings.set(Setting::LedStripsEnabled, 0).unwrap();
        settings.set(Setting::LedStripsEnabled, 1).unwrap();
        assert_eq!(&settings.as_report()[0x305..0x307], &[0x00, 0x00]);
    }

    #[test]
    fn writes_the_bytes_recorded_for_led_controllers() {
        use super::super::rgbpx::LedField;
        let led = |number: usize, field: LedField| {
            Setting::Led(LedController::from_number(number).unwrap(), field)
        };
        assert_writes(
            led(6, LedField::FirstLed),
            0x10,
            0x307 + 5 * 70 + 1,
            &[0x10],
        );
        assert_writes(
            led(6, LedField::FirstLed),
            0x1B,
            0x307 + 5 * 70 + 1,
            &[0x1B],
        );
        assert_writes(led(1, LedField::SpeedFrom), 26, 0x307 + 10, &[0x00, 0x1A]);
        assert_writes(led(1, LedField::SpeedFrom), -50, 0x307 + 10, &[0xFF, 0xCE]);
        assert_writes(
            led(1, LedField::Parameter(0)),
            100,
            0x307 + 22,
            &[0x00, 0x64],
        );
        assert_writes(led(1, LedField::Flags), 0x4000, 0x307 + 4, &[0x40, 0x00]);
        assert_writes(led(1, LedField::Hue(0)), 511, 0x307 + 46, &[0x01, 0xFF]);
        assert_writes(
            led(12, LedField::Value(5)),
            0xFF,
            0x307 + 11 * 70 + 69,
            &[0xFF],
        );
        assert_eq!(0x307 + 12 * 70, 0x64F, "the signal output follows them");

        let mut settings = blank();
        assert!(
            settings.set(led(1, LedField::Effect), 6).is_err(),
            "no such effect"
        );
        assert!(settings.set(led(1, LedField::LedCount), 0).is_err());
        assert!(settings.set(led(1, LedField::LedCount), 91).is_err());
        assert!(settings.set(led(1, LedField::SpeedTo), 10_001).is_err());
        assert!(settings.set(led(1, LedField::Hue(0)), 1536).is_err());
        assert!(settings.set(led(1, LedField::Source), 38).is_err());
        assert!(settings.set(led(1, LedField::Source), 0x25).is_ok());
    }

    #[test]
    fn writes_the_bytes_recorded_for_alarms_and_profile() {
        for mode in 0..=3 {
            assert_writes(Setting::SignalOutput, mode, 0x64F, &[mode as u8]);
        }
        assert_writes(
            Setting::TemperatureAlarm(sensor(1)),
            1,
            0x650,
            &[0x01, 0x00],
        );
        assert_writes(Setting::FanSpeedAlarm(fan(1)), 1, 0x650, &[0x00, 0x01]);
        assert_writes(Setting::FanSpeedAlarm(fan(2)), 1, 0x650, &[0x00, 0x02]);
        assert_writes(
            Setting::TemperatureAlarmLimit(sensor(1)),
            5_550,
            0x652,
            &[0x15, 0xAE],
        );
        assert_writes(
            Setting::TemperatureAlarmLimit(sensor(2)),
            4_500,
            0x654,
            &[0x11, 0x94],
        );
        assert_writes(Setting::FlowAlarmLimit, 400, 0x65A, &[0x01, 0x90]);
        assert_writes(Setting::FlowAlarm, 1, 0x650, &[0x10, 0x00]);
        assert_writes(Setting::ActiveProfile, 2, 0x65C, &[0x02]);
    }

    fn other_value(setting: Setting) -> i32 {
        [1, 0, 2, 100]
            .into_iter()
            .find(|&v| setting.accepts(v) && blank().get(setting) != v)
            .unwrap()
    }

    #[test]
    fn changing_a_setting_touches_only_its_own_bytes_and_the_checksum() {
        let before = blank();
        for setting in Setting::all() {
            let mut after = before.clone();
            let value = other_value(setting);
            after.set(setting, value).unwrap();

            assert_eq!(after.get(setting), value, "{setting}");
            assert!(report_checksum_is_valid(after.as_report()), "{setting}");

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
            Settings::from_report(&good[..good.len() - 1]),
            Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: SETTINGS_REPORT_LEN - 1
            })
        );

        let mut wrong_id = good.clone();
        wrong_id[0] = 0x08;
        seal_report(&mut wrong_id);
        assert_eq!(
            Settings::from_report(&wrong_id),
            Err(SettingsError::WrongReportId {
                expected: SETTINGS_REPORT_ID,
                found: 0x08
            })
        );

        let mut corrupted = good.clone();
        corrupted[0x100] ^= 0x01;
        assert_eq!(
            Settings::from_report(&corrupted),
            Err(SettingsError::WrongChecksum)
        );

        let mut newer = good;
        newer[STRUCTURE_VERSION_OFFSET + 1] = 3;
        seal_report(&mut newer);
        assert_eq!(
            Settings::from_report(&newer),
            Err(SettingsError::UnknownStructure { found: 3 })
        );
    }
}
