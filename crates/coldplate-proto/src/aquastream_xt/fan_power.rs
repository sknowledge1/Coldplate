use std::fmt;

use coldplate_i18n::{tr, trf};

use super::settings::Settings;

pub const FAN_POWER_OFFSET: usize = 0x1B;
pub const SECONDARY_REPORT: [u8; 4] = [0x02, 0x05, 0x00, 0x00];

const MANUAL: u8 = 0x01;
const AUTOMATIC: u8 = 0x02;
const HOLD_MINIMUM: u8 = 0x04;
const NAMED_FAN_MODE_BITS: u8 = MANUAL | AUTOMATIC | HOLD_MINIMUM;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanPowerError {
    NotManual(u8),
    OutOfRange(u8),
    Unchanged,
}

impl fmt::Display for FanPowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotManual(bits) => f.write_str(&trf(
                "The aquastream XT fan mode is not manual ({0}). Coldplate changes the manual power only while the mode is manual and does not switch the mode.",
                &[&format!("{bits:#04x}")],
            )),
            Self::OutOfRange(percent) => f.write_str(&trf(
                "Choose a fan power from 0 to 100 %, not {0} %.",
                &[percent],
            )),
            Self::Unchanged => f.write_str(&tr(
                "The aquastream XT already holds this fan power. Nothing to write.",
            )),
        }
    }
}

impl std::error::Error for FanPowerError {}

pub fn fan_power_byte(percent: u8) -> Result<u8, FanPowerError> {
    if percent > 100 {
        return Err(FanPowerError::OutOfRange(percent));
    }
    u8::try_from((u16::from(percent) * 255 + 50) / 100)
        .map_err(|_| FanPowerError::OutOfRange(percent))
}

pub fn fan_power_percent(byte: u8) -> u8 {
    u8::try_from((u16::from(byte) * 100 + 127) / 255).unwrap_or(100)
}

impl Settings {
    pub fn fan_manual(&self) -> bool {
        let bits = self.fan_mode_bits();
        bits & MANUAL != 0 && bits & AUTOMATIC == 0 && bits & !NAMED_FAN_MODE_BITS == 0
    }

    pub fn fan_hold_minimum(&self) -> bool {
        self.fan_mode_bits() & HOLD_MINIMUM != 0
    }

    pub fn with_fan_power(&self, byte: u8) -> Result<Self, FanPowerError> {
        if !self.fan_manual() {
            return Err(FanPowerError::NotManual(self.fan_mode_bits()));
        }
        if self.fan_power_byte() == byte {
            return Err(FanPowerError::Unchanged);
        }
        let mut report = self.report.clone();
        report[FAN_POWER_OFFSET] = byte;
        Ok(Self { report })
    }

    pub fn only_fan_power_differs(&self, other: &Self) -> bool {
        self.report.len() == other.report.len()
            && self.report[0] == other.report[0]
            && self
                .report
                .iter()
                .zip(&other.report)
                .enumerate()
                .all(|(offset, (a, b))| a == b || offset == FAN_POWER_OFFSET)
    }
}

pub fn undo_target(pair: &[u8], current: &Settings) -> Option<Settings> {
    let (before, after) = pair.split_at_checked(current.report().len())?;
    let before = Settings::parse(before).ok()?;
    let after = Settings::parse(after).ok()?;
    (after == *current
        && before != after
        && before.fan_manual()
        && before.only_fan_power_differs(&after))
    .then_some(before)
}

pub fn original_target(original: &[u8], current: &Settings) -> Option<Settings> {
    let original = Settings::parse(original).ok()?;
    (original != *current && original.fan_manual() && original.only_fan_power_differs(current))
        .then_some(original)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPTURE: [u8; 52] = [
        0x06, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x08, 0x08, 0xda, 0x29, 0x70, 0x05, 0x03, 0x00, 0x10,
        0x04, 0x96, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x12, 0xc0, 0x12, 0x01, 0xff, 0x64, 0x00,
        0x02, 0xac, 0x0d, 0x64, 0x00, 0x64, 0x00, 0x64, 0x00, 0x60, 0x09, 0x04, 0x10, 0x4c, 0xff,
        0x00, 0x00, 0x83, 0x32, 0x4c, 0x1d, 0x00,
    ];

    #[test]
    fn forty_percent_on_the_capture_changes_only_the_fan_power_byte() {
        let before = Settings::parse(&CAPTURE).unwrap();
        assert!(before.fan_manual());
        let after = before.with_fan_power(fan_power_byte(40).unwrap()).unwrap();
        let mut expected = CAPTURE;
        expected[0x1B] = 0x66;
        assert_eq!(after.report(), &expected);
        assert_eq!(after.report().len(), 52);
        for offset in [0x03, 0x08, 0x09, 0x2F, 0x30, 0x31, 0x32] {
            assert_eq!(after.report()[offset], CAPTURE[offset]);
        }
        assert!(before.only_fan_power_differs(&after));
        assert_eq!(SECONDARY_REPORT, [0x02, 0x05, 0x00, 0x00]);
    }

    #[test]
    fn a_66_byte_report_is_written_back_at_66_bytes() {
        let mut long = CAPTURE.to_vec();
        long.resize(66, 0);
        long[0x40] = 0x5A;
        let before = Settings::parse(&long).unwrap();
        let after = before.with_fan_power(0).unwrap();
        assert_eq!(after.report().len(), 66);
        assert_eq!(after.report()[0x40], 0x5A);
        assert_eq!(after.report()[0x1B], 0);
        assert!(before.only_fan_power_differs(&after));
    }

    #[test]
    fn percent_maps_to_the_byte_by_rounding() {
        assert_eq!(fan_power_byte(0), Ok(0));
        assert_eq!(fan_power_byte(1), Ok(3));
        assert_eq!(fan_power_byte(50), Ok(128));
        assert_eq!(fan_power_byte(100), Ok(255));
        assert_eq!(fan_power_byte(101), Err(FanPowerError::OutOfRange(101)));
        assert_eq!(fan_power_percent(0x66), 40);
        assert_eq!(fan_power_percent(0xFF), 100);
        assert_eq!(fan_power_percent(0xB3), 70);
    }

    #[test]
    fn only_a_manual_fan_mode_is_changed() {
        for bits in [0x00, 0x02, 0x03, 0x06, 0x09, 0x81] {
            let mut report = CAPTURE;
            report[0x1A] = bits;
            let settings = Settings::parse(&report).unwrap();
            assert_eq!(
                settings.with_fan_power(0x66),
                Err(FanPowerError::NotManual(bits)),
                "{bits:#04x}"
            );
        }
        let mut report = CAPTURE;
        report[0x1A] = 0x05;
        let held = Settings::parse(&report).unwrap();
        assert!(held.fan_hold_minimum());
        assert_eq!(held.with_fan_power(0x66).unwrap().report()[0x1A], 0x05);
        let same = Settings::parse(&CAPTURE).unwrap();
        assert_eq!(same.with_fan_power(0xFF), Err(FanPowerError::Unchanged));
    }

    #[test]
    fn undo_restores_the_report_before_the_write_only_while_the_pump_holds_the_write() {
        let before = Settings::parse(&CAPTURE).unwrap();
        let after = before.with_fan_power(0x66).unwrap();
        let pair = [before.report(), after.report()].concat();
        assert_eq!(undo_target(&pair, &after), Some(before.clone()));
        assert_eq!(undo_target(&pair, &before), None);
        assert_eq!(undo_target(&pair[..80], &after), None);
        let other = after.with_fan_power(0x80).unwrap();
        assert_eq!(undo_target(&pair, &other), None);
        let mut pump = CAPTURE;
        pump[0x08] = 0x10;
        let changed_pump = Settings::parse(&pump).unwrap();
        let wide = [changed_pump.report(), after.report()].concat();
        assert_eq!(undo_target(&wide, &after), None);
        let mut long = CAPTURE.to_vec();
        long.resize(66, 0);
        let long = Settings::parse(&long).unwrap();
        assert_eq!(undo_target(&pair, &long), None);
        let same = [after.report(), after.report()].concat();
        assert_eq!(undo_target(&same, &after), None);
    }
}
