pub use crate::catalogue::aquastream_xt::SAVE_KIND;
pub use crate::catalogue::aquastream_xt::{STATUS_REPORT_ID, STATUS_REPORT_LEN, USB_PRODUCT_ID};
use std::fmt;

use coldplate_i18n::{tr, trf, trn};

mod fan_power;
mod settings;

pub use fan_power::{
    FAN_POWER_OFFSET, FanPowerError, SECONDARY_REPORT, fan_power_byte, fan_power_percent,
    original_target, undo_target,
};
pub use settings::{
    Row, SETTINGS_REPORT_ID, SETTINGS_REPORT_LENS, SETTINGS_REQUEST_LEN, Section, Settings,
    SettingsError,
};

pub use crate::devices::USB_VENDOR_ID;
pub const SERIAL_OFFSET: usize = 0x3A;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId(u8),
    WrongLength(usize),
    WrongSerial,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId(found) => f.write_str(&trf(
                "expected report ID {0}, found {1}",
                &[
                    &format!("{STATUS_REPORT_ID:#04x}"),
                    &format!("{found:#04x}"),
                ],
            )),
            Self::WrongLength(found) => f.write_str(&trn(
                "expected a status report of {n} byte, found {0}",
                "expected a status report of {n} bytes, found {0}",
                STATUS_REPORT_LEN,
                &[found],
            )),
            Self::WrongSerial => f.write_str(&tr(
                "The serial numbers in the aquastream XT status report and on USB differ.",
            )),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub firmware: u16,
    pub controller_centidegrees: Option<i16>,
    pub external_centidegrees: Option<i16>,
    pub coolant_centidegrees: Option<i16>,
    pub pump_rpm: Option<u32>,
    pub pump_max_rpm: Option<u32>,
    pub pump_millivolts: u32,
    pub pump_milliamps: Option<u32>,
    pub fan_rpm: Option<u32>,
    pub fan_millivolts: u32,
    pub fan_output_hundredths: u16,
}

impl Status {
    pub fn parse(report: &[u8], serial: u16) -> Result<Self, ParseError> {
        if report.len() != STATUS_REPORT_LEN {
            return Err(ParseError::WrongLength(report.len()));
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(ParseError::WrongReportId(report[0]));
        }
        let word = |offset: usize| u16::from_le_bytes([report[offset], report[offset + 1]]);
        if serial == 0 || word(SERIAL_OFFSET) != serial {
            return Err(ParseError::WrongSerial);
        }
        let temperature = |offset| match word(offset) as i16 {
            i16::MAX | i16::MIN => None,
            value => Some(value),
        };
        let rpm = |offset, scale: u32| {
            let period = u32::from(word(offset));
            (scale + period / 2).checked_div(period)
        };
        let millivolts = |offset, scale: u32| (u32::from(word(offset)) * 1000 + scale / 2) / scale;
        let current = (u32::from(word(0x0B)) * 176 + 50) / 100;
        Ok(Self {
            firmware: word(0x32),
            controller_centidegrees: temperature(0x0D),
            external_centidegrees: temperature(0x0F),
            coolant_centidegrees: temperature(0x11),
            pump_rpm: rpm(0x13, 45_000_000),
            pump_max_rpm: rpm(0x15, 45_000_000),
            pump_millivolts: millivolts(0x09, 61),
            pump_milliamps: current.checked_sub(52),
            fan_rpm: if word(0x1D) == 4 {
                Some(0)
            } else {
                rpm(0x1B, 5_646_000)
            },
            fan_millivolts: millivolts(0x07, 63),
            fan_output_hundredths: ((u32::from(report[0x1F]) * 10_000 + 127) / 255) as u16,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_fields() -> [u8; 66] {
        let mut report = [0; 66];
        report[0] = 4;
        report[0x07..0x15].copy_from_slice(&[
            0, 0, 0xE0, 2, 0x39, 1, 0x0C, 0x0F, 0x53, 7, 0xFC, 8, 0xB4, 0x2D,
        ]);
        report[0x15..0x17].copy_from_slice(&[0x4C, 0x1D]);
        report[0x1B..0x20].copy_from_slice(&[0xE0, 0x93, 4, 0, 0]);
        report[0x32..0x34].copy_from_slice(&[0xF9, 3]);
        report[0x3A..0x3C].copy_from_slice(&[0x34, 0x12]);
        report
    }

    #[test]
    fn firmware_1017_reports_a_stopped_fan_despite_a_nonzero_period() {
        let status = Status::parse(&recorded_fields(), 0x1234).unwrap();
        assert_eq!(status.firmware, 1017);
        assert_eq!(status.controller_centidegrees, Some(3852));
        assert_eq!(status.external_centidegrees, Some(1875));
        assert_eq!(status.coolant_centidegrees, Some(2300));
        assert_eq!(status.pump_rpm, Some(3846));
        assert_eq!(status.pump_max_rpm, Some(6000));
        assert_eq!(status.pump_millivolts, 12066);
        assert_eq!(status.pump_milliamps, Some(499));
        assert_eq!(status.fan_rpm, Some(0));
        assert_eq!(status.fan_millivolts, 0);
        assert_eq!(status.fan_output_hundredths, 0);
    }

    #[test]
    fn maximum_pump_speed_and_fan_output_are_independent_of_actual_speeds() {
        let mut report = recorded_fields();
        report[0x15..0x17].fill(0);
        report[0x1F] = 255;
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.pump_rpm, Some(3846));
        assert_eq!(status.pump_max_rpm, None);
        assert_eq!(status.fan_rpm, Some(0));
        assert_eq!(status.fan_output_hundredths, 10_000);
    }

    #[test]
    fn signed_temperatures_and_missing_readings_are_distinct() {
        let mut report = recorded_fields();
        report[0x0B..0x15].copy_from_slice(&[0, 0, 0x0C, 0xFE, 0xFF, 0x7F, 0, 0x80, 0, 0]);
        report[0x1B..0x1F].fill(0);
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.controller_centidegrees, Some(-500));
        assert_eq!(status.external_centidegrees, None);
        assert_eq!(status.coolant_centidegrees, None);
        assert_eq!(status.pump_rpm, None);
        assert_eq!(status.pump_max_rpm, Some(6000));
        assert_eq!(status.pump_milliamps, None);
        assert_eq!(status.fan_rpm, None);
    }

    #[test]
    fn running_fan_has_its_own_voltage_and_speed_scales() {
        let mut report = recorded_fields();
        report[0x07..0x09].copy_from_slice(&[0x7A, 1]);
        report[0x1B..0x20].copy_from_slice(&[0xCB, 0x0E, 0, 0, 128]);
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.fan_millivolts, 6000);
        assert_eq!(status.fan_rpm, Some(1491));
        assert_eq!(status.fan_output_hundredths, 5020);
    }

    #[test]
    fn only_a_complete_status_report_matching_the_pump_is_accepted() {
        let mut report = recorded_fields().to_vec();
        assert_eq!(Status::parse(&report, 12), Err(ParseError::WrongSerial));
        report[0x3A..0x3C].fill(0);
        assert_eq!(Status::parse(&report, 0), Err(ParseError::WrongSerial));
        report[0] = 6;
        assert_eq!(
            Status::parse(&report, 12),
            Err(ParseError::WrongReportId(6))
        );
        report[0] = 4;
        assert_eq!(
            Status::parse(&report[..65], 12),
            Err(ParseError::WrongLength(65))
        );
        report.push(0);
        assert_eq!(Status::parse(&report, 12), Err(ParseError::WrongLength(67)));
    }
}
