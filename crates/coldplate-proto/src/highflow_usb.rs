pub use crate::catalogue::high_flow_usb::{
    STATUS_REPORT_ID, STATUS_REPORT_LEN, STATUS_REPORT_LENS, USB_PRODUCT_ID,
};
use crate::report::{ReportError, check};
use coldplate_i18n::tr_later;

pub use crate::devices::USB_VENDOR_ID;
pub const SERIAL_OFFSET: usize = 0x09;
const WRONG_SERIAL: ReportError = ReportError::WrongSerial(tr_later(
    "The serial numbers in the flow meter status report and on USB differ.",
));

fn product_name(name: &str) -> String {
    let mut name = name.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    name.make_ascii_lowercase();
    let product = name
        .strip_prefix("aqua computer gmbh & co. kg ")
        .or_else(|| name.strip_prefix("aqua computer "))
        .or_else(|| name.strip_prefix("aquacomputer "))
        .unwrap_or(&name);
    product.to_owned()
}

pub fn is_generic_mps(name: &str) -> bool {
    product_name(name) == "mps"
}

pub fn flow_meter_name(name: &str) -> Option<&'static str> {
    match product_name(name).as_str() {
        "high flow usb" => Some("high flow USB"),
        "mps flow" => Some("mps flow"),
        "mps flow 100" => Some("mps flow 100"),
        "mps flow 200" => Some("mps flow 200"),
        "mps flow 400" => Some("mps flow 400"),
        _ => None,
    }
}

pub fn is_flow_meter(name: &str) -> bool {
    flow_meter_name(name).is_some()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub firmware: u16,
    pub flow_decilitres_per_hour: Option<u16>,
    pub external_centidegrees: Option<i16>,
    pub internal_centidegrees: Option<i16>,
}

impl Status {
    pub fn parse(report: &[u8], serial: u16) -> Result<Self, ReportError> {
        check(report, STATUS_REPORT_ID, &STATUS_REPORT_LENS)?;
        let word = |offset: usize| u16::from_le_bytes([report[offset], report[offset + 1]]);
        if serial == 0 || word(SERIAL_OFFSET) != serial {
            return Err(WRONG_SERIAL);
        }
        let temperature = |offset| match word(offset) as i16 {
            i16::MAX | i16::MIN => None,
            value => Some(value),
        };
        let flow = word(0x23);
        Ok(Self {
            firmware: word(0x03),
            flow_decilitres_per_hour: (flow != 0x7FFF).then_some(flow),
            external_centidegrees: temperature(0x2B),
            internal_centidegrees: temperature(0x2D),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded_fields() -> [u8; 50] {
        let mut report = [0; 50];
        report[0] = 2;
        report[0x03..0x05].copy_from_slice(&[0xF4, 3]);
        report[0x09..0x0B].copy_from_slice(&[0x34, 0x12]);
        report[0x23..0x25].copy_from_slice(&[0xAB, 0x16]);
        report[0x2B..0x2F].copy_from_slice(&[0x2F, 0x0A, 0x7E, 0x0B]);
        report
    }

    #[test]
    fn firmware_1012_reports_flow_in_tenths_of_a_litre_per_hour() {
        let mut report = recorded_fields().to_vec();
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.firmware, 1012);
        assert_eq!(status.flow_decilitres_per_hour, Some(5803));
        assert_eq!(status.external_centidegrees, Some(2607));
        assert_eq!(status.internal_centidegrees, Some(2942));
        report.resize(118, 0);
        assert_eq!(Status::parse(&report, 0x1234), Ok(status));
    }

    #[test]
    fn zero_flow_and_signed_temperatures_are_distinct_from_missing_readings() {
        let mut report = recorded_fields();
        report[0x23..0x25].fill(0);
        report[0x2B..0x2F].copy_from_slice(&[0xFF, 0x7F, 0x0C, 0xFE]);
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.flow_decilitres_per_hour, Some(0));
        assert_eq!(status.external_centidegrees, None);
        assert_eq!(status.internal_centidegrees, Some(-500));
        report[0x23..0x25].copy_from_slice(&[0xFF, 0x7F]);
        report[0x2D..0x2F].copy_from_slice(&[0, 0x80]);
        let status = Status::parse(&report, 0x1234).unwrap();
        assert_eq!(status.flow_decilitres_per_hour, None);
        assert_eq!(status.internal_centidegrees, None);
    }

    #[test]
    fn only_a_complete_status_report_matching_the_meter_is_accepted() {
        let mut report = recorded_fields().to_vec();
        for len in [49, 51, 117, 119] {
            report.resize(len, 0);
            assert!(
                matches!(Status::parse(&report, 0x1234), Err(ReportError::WrongLength { found, .. }) if found == len)
            );
        }
        report.truncate(50);
        assert_eq!(Status::parse(&report, 12), Err(WRONG_SERIAL));
        report[0x09..0x0B].fill(0);
        assert_eq!(Status::parse(&report, 0), Err(WRONG_SERIAL));
        report[0] = 4;
        assert!(matches!(
            Status::parse(&report, 12),
            Err(ReportError::WrongReportId { found: 4, .. })
        ));
    }
}
