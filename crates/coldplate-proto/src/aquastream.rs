use std::fmt;

use coldplate_i18n::{trf, trn};

pub use crate::devices::USB_VENDOR_ID;
pub const USB_PRODUCT_ID: u16 = 0xf00b;
pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_LEN: usize = 104;
pub const FIRMWARE_OFFSET: usize = 0x0D;

const NO_VALUE: u16 = 0x7FFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId(u8),
    WrongLength(usize),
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
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelStatus {
    pub rpm: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
}

impl ChannelStatus {
    pub fn volts(&self) -> f32 {
        f32::from(self.voltage_centivolts) / 100.0
    }

    pub fn watts(&self) -> f32 {
        f32::from(self.power_centiwatts) / 100.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub firmware: u16,
    pub coolant_centidegrees: Option<i16>,
    pub external_centidegrees: Option<i16>,
    pub flow_decilitres_per_hour: Option<u16>,
    pub pressure_millibar: u16,
    pub pump: ChannelStatus,
    pub fan: ChannelStatus,
    pub fan_torque_raw: u16,
    pub fan_output_raw: u16,
}

impl Status {
    pub fn serial_number(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }

    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        if report.len() != STATUS_REPORT_LEN {
            return Err(ParseError::WrongLength(report.len()));
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(ParseError::WrongReportId(report[0]));
        }
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let reading = |offset| Some(word(offset)).filter(|&raw| raw != NO_VALUE);
        let temperature = |offset| reading(offset).map(|v| v as i16).filter(|&v| v != i16::MIN);
        Ok(Self {
            serial: (word(0x03), word(0x05)),
            firmware: word(FIRMWARE_OFFSET),
            coolant_centidegrees: temperature(0x2D),
            external_centidegrees: temperature(0x2F),
            flow_decilitres_per_hour: reading(0x37),
            pressure_millibar: word(0x57),
            pump: ChannelStatus {
                rpm: word(0x51),
                voltage_centivolts: word(0x3D),
                current_milliamps: word(0x53),
                power_centiwatts: word(0x55),
            },
            fan: ChannelStatus {
                rpm: word(0x47),
                voltage_centivolts: word(0x43),
                current_milliamps: word(0x41),
                power_centiwatts: word(0x45),
            },
            fan_torque_raw: word(0x49),
            fan_output_raw: word(0x4B),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_fields() -> [u8; 104] {
        let mut report = [0; 104];
        report[0] = 1;
        report[3..7].copy_from_slice(&[0, 12, 0, 34]);
        report[0x0D..0x0F].copy_from_slice(&[0x03, 0xF3]);
        report[0x2D..0x31].copy_from_slice(&[0x0B, 0xB7, 0x7F, 0xFF]);
        report[0x3D..0x3F].copy_from_slice(&[0x04, 0xC7]);
        report[0x41..0x4D].copy_from_slice(&[0, 0, 0x04, 0x67, 0, 0, 0, 0, 0, 0, 0x27, 0x10]);
        report[0x51..0x59].copy_from_slice(&[0x12, 0xBB, 0x02, 0xAB, 0x03, 0x43, 0x01, 0x32]);
        report
    }

    #[test]
    fn firmware_1011_reports_zero_flow_and_no_external_temperature() {
        let status = Status::parse(&recorded_fields()).unwrap();
        assert_eq!(status.serial_number(), "00012-00034");
        assert_eq!(status.firmware, 1011);
        assert_eq!(status.coolant_centidegrees, Some(2999));
        assert_eq!(status.external_centidegrees, None);
        assert_eq!(status.flow_decilitres_per_hour, Some(0));
        assert_eq!(status.pressure_millibar, 306);
        assert_eq!(status.fan_torque_raw, 0);
        assert_eq!(status.fan_output_raw, 10000);
        assert_eq!(
            status.pump,
            ChannelStatus {
                rpm: 4795,
                voltage_centivolts: 1223,
                current_milliamps: 683,
                power_centiwatts: 835,
            }
        );
        assert_eq!(
            status.fan,
            ChannelStatus {
                rpm: 0,
                voltage_centivolts: 1127,
                current_milliamps: 0,
                power_centiwatts: 0,
            }
        );
    }

    #[test]
    fn missing_values_are_distinct_from_negative_temperatures() {
        let mut report = recorded_fields();
        report[0x2D..0x31].copy_from_slice(&[0x80, 0, 0xFE, 0x0C]);
        report[0x37..0x39].copy_from_slice(&[0x7F, 0xFF]);
        let status = Status::parse(&report).unwrap();
        assert_eq!(status.coolant_centidegrees, None);
        assert_eq!(status.external_centidegrees, Some(-500));
        assert_eq!(status.flow_decilitres_per_hour, None);
    }

    #[test]
    fn only_the_recorded_report_id_and_length_are_accepted() {
        let mut report = recorded_fields().to_vec();
        assert_eq!(
            Status::parse(&report[..103]),
            Err(ParseError::WrongLength(103))
        );
        report[0] = 2;
        assert_eq!(Status::parse(&report), Err(ParseError::WrongReportId(2)));
        report[0] = 1;
        report.push(0);
        assert_eq!(Status::parse(&report), Err(ParseError::WrongLength(105)));
    }
}
