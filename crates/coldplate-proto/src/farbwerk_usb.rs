use std::fmt;

use coldplate_i18n::trf;

pub use crate::devices::USB_VENDOR_ID;
pub const USB_PRODUCT_ID: u16 = 0xf00a;
pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_LENS: [usize; 2] = [139, 140];
pub const STRUCTURE: u16 = 4;
pub const FIRMWARE_OFFSET: usize = 0x15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId(u8),
    WrongLength(usize),
    WrongStructure(u16),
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
            Self::WrongStructure(found) => f.write_str(&trf(
                "expected farbwerk report structure {0}, found {1}",
                &[&STRUCTURE, &found],
            )),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub firmware: u16,
    pub temperatures_centidegrees: [Option<i16>; 4],
    pub rgb_decipercent: [[Option<u16>; 3]; 4],
}

impl Status {
    pub fn serial_number(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }

    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        if !STATUS_REPORT_LENS.contains(&report.len()) {
            return Err(ParseError::WrongLength(report.len()));
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(ParseError::WrongReportId(report[0]));
        }
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let structure = word(0x01);
        if structure != STRUCTURE {
            return Err(ParseError::WrongStructure(structure));
        }
        Ok(Self {
            serial: (word(0x03), word(0x05)),
            firmware: word(FIRMWARE_OFFSET),
            temperatures_centidegrees: std::array::from_fn(|i| match word(0x2F + 2 * i) as i16 {
                i16::MIN | i16::MAX => None,
                value => Some(value),
            }),
            rgb_decipercent: std::array::from_fn(|output| {
                std::array::from_fn(|channel| {
                    let raw = word(0x43 + 6 * output + 2 * channel);
                    (raw <= 8191).then(|| ((u32::from(raw) * 1000 + 4095) / 8190) as u16)
                })
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_fields() -> [u8; 139] {
        let mut report = [0; 139];
        report[0] = 1;
        report[1..3].copy_from_slice(&[0, 4]);
        report[3..7].copy_from_slice(&[0, 12, 0, 34]);
        report[0x0D..0x0F].copy_from_slice(&[0xFF, 0]);
        report[0x15..0x17].copy_from_slice(&[3, 0xF1]);
        report[0x2F..0x37].copy_from_slice(&[0x7F, 0xFF, 6, 0xC8, 7, 0x5E, 6, 0xCB]);
        for output in report[0x43..0x5B].as_chunks_mut::<6>().0 {
            output.copy_from_slice(&[0x1F, 0xFE, 0x14, 0xE2, 0, 0]);
        }
        report
    }

    #[test]
    fn firmware_1009_reports_four_inputs_and_four_rgb_outputs() {
        let mut report = recorded_fields().to_vec();
        let status = Status::parse(&report).unwrap();
        assert_eq!(status.serial_number(), "00012-00034");
        assert_eq!(status.firmware, 1009);
        assert_eq!(
            status.temperatures_centidegrees,
            [None, Some(1736), Some(1886), Some(1739)]
        );
        assert_eq!(
            status.rgb_decipercent,
            [[Some(1000), Some(653), Some(0)]; 4]
        );
        report.push(0);
        assert_eq!(Status::parse(&report), Ok(status));
    }

    #[test]
    fn invalid_levels_are_missing_and_unknown_layouts_are_rejected() {
        let mut report = recorded_fields().to_vec();
        report[0x55..0x5B].copy_from_slice(&[0x1F, 0xFF, 0x20, 0, 0, 0]);
        let status = Status::parse(&report).unwrap();
        assert_eq!(status.rgb_decipercent[3], [Some(1000), None, Some(0)]);
        report[2] = 5;
        assert_eq!(Status::parse(&report), Err(ParseError::WrongStructure(5)));
        report[0] = 2;
        assert_eq!(Status::parse(&report), Err(ParseError::WrongReportId(2)));
        for len in [138, 141] {
            report.resize(len, 0);
            assert_eq!(Status::parse(&report), Err(ParseError::WrongLength(len)));
        }
    }
}
