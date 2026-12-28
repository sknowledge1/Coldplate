pub use crate::catalogue::farbwerk_usb::{STATUS_REPORT_ID, STATUS_REPORT_LENS, USB_PRODUCT_ID};
use crate::report::{ReportError, check, check_structure};

pub use crate::devices::USB_VENDOR_ID;
pub const STRUCTURE: u16 = 4;
pub const FIRMWARE_OFFSET: usize = 0x15;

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

    pub fn parse(report: &[u8]) -> Result<Self, ReportError> {
        check(report, STATUS_REPORT_ID, &STATUS_REPORT_LENS)?;
        check_structure(report, STRUCTURE)?;
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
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
        assert!(matches!(
            Status::parse(&report),
            Err(ReportError::UnknownStructure { found: 5, .. })
        ));
        report[0] = 2;
        assert!(matches!(
            Status::parse(&report),
            Err(ReportError::WrongReportId { found: 2, .. })
        ));
        for len in [138, 141] {
            report.resize(len, 0);
            assert!(
                matches!(Status::parse(&report), Err(ReportError::WrongLength { found, .. }) if found == len)
            );
        }
    }
}
