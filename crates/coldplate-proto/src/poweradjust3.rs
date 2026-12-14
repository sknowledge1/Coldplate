use std::fmt;

use coldplate_i18n::{tr, trf};

pub use crate::devices::USB_VENDOR_ID;
pub const USB_PRODUCT_ID: u16 = 0xf0bd;
pub const STATUS_REPORT_ID: u8 = 0x03;
pub const STATUS_REPORT_LEN: usize = 50;
pub const STATUS_REPORT_LENS: [usize; 2] = [49, STATUS_REPORT_LEN];
pub const SERIAL_OFFSET: usize = 0x27;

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
            Self::WrongLength(found) => f.write_str(&trf(
                "expected a status report of {0} or {1} bytes, found {2}",
                &[&STATUS_REPORT_LENS[0], &STATUS_REPORT_LENS[1], found],
            )),
            Self::WrongSerial => f.write_str(&tr(
                "The serial numbers in the poweradjust 3 status report and on USB differ.",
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
    pub fan_milliamps: u16,
    pub fan_centivolts: u16,
    pub flow_centilitres_per_hour: u16,
    pub fan_rpm: u16,
    pub output_raw: u8,
}

impl Status {
    pub fn output_hundredths(&self) -> u16 {
        ((u32::from(self.output_raw) * 10_000 + 127) / 255) as u16
    }
}

impl Status {
    pub fn parse(report: &[u8], serial: u16) -> Result<Self, ParseError> {
        if !STATUS_REPORT_LENS.contains(&report.len()) {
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
        Ok(Self {
            firmware: word(0x21),
            controller_centidegrees: temperature(0x01),
            external_centidegrees: temperature(0x03),
            fan_milliamps: word(0x05),
            fan_centivolts: word(0x07),
            flow_centilitres_per_hour: word(0x09),
            fan_rpm: word(0x0B),
            output_raw: report[0x0D],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_fields() -> [u8; 49] {
        let mut report = [0; 49];
        report[..14].copy_from_slice(&[
            3, 0x8A, 0x0F, 0xAA, 9, 0x78, 0, 0xA9, 4, 0x82, 0xF9, 0x14, 5, 0xFF,
        ]);
        report[0x21..0x23].copy_from_slice(&[0xF2, 3]);
        report[0x27..0x29].copy_from_slice(&[0x34, 0x12]);
        report
    }

    #[test]
    fn firmware_1010_reports_flow_in_unsigned_hundredths_of_a_litre_per_hour() {
        let mut report = recorded_fields().to_vec();
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.firmware, 1010);
        assert_eq!(status.controller_centidegrees, Some(3978));
        assert_eq!(status.external_centidegrees, Some(2474));
        assert_eq!(status.fan_milliamps, 120);
        assert_eq!(status.fan_centivolts, 1193);
        assert_eq!(status.flow_centilitres_per_hour, 63874);
        assert_eq!(status.fan_rpm, 1300);
        assert_eq!(status.output_raw, 0xFF);
        assert_eq!(status.output_hundredths(), 10_000);
        report.push(0);
        assert_eq!(Status::parse(&report, 0x1234), Ok(status));
    }

    #[test]
    fn the_output_byte_scales_to_hundredths_of_a_percent_without_touching_other_fields() {
        let mut report = recorded_fields();
        let full = Status::parse(&report, 0x1234).unwrap();
        for (byte, hundredths) in [(0, 0), (1, 39), (0x80, 5020), (0xFE, 9961)] {
            report[0x0D] = byte;
            let status = Status::parse(&report, 0x1234).unwrap();
            assert_eq!(status.output_hundredths(), hundredths);
            assert_eq!(
                Status {
                    output_raw: 0xFF,
                    ..status
                },
                full
            );
        }
    }

    #[test]
    fn signed_temperatures_and_missing_readings_are_distinct() {
        let mut report = recorded_fields();
        report[1..5].copy_from_slice(&[0x0C, 0xFE, 0xFF, 0x7F]);
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.controller_centidegrees, Some(-500));
        assert_eq!(status.external_centidegrees, None);
        report[1..3].copy_from_slice(&[0, 0x80]);
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.controller_centidegrees, None);
    }

    #[test]
    fn only_a_complete_status_report_matching_the_controller_is_accepted() {
        let mut report = recorded_fields().to_vec();
        assert_eq!(
            Status::parse(&report[..48], 0x1234),
            Err(ParseError::WrongLength(48))
        );
        report.resize(51, 0);
        assert_eq!(
            Status::parse(&report, 0x1234),
            Err(ParseError::WrongLength(51))
        );
        report.truncate(49);
        assert_eq!(Status::parse(&report, 12), Err(ParseError::WrongSerial));
        report[0x27..0x29].fill(0);
        assert_eq!(Status::parse(&report, 0), Err(ParseError::WrongSerial));
        report[0] = 4;
        assert_eq!(
            Status::parse(&report, 12),
            Err(ParseError::WrongReportId(4))
        );
    }
}
