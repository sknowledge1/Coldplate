use coldplate_i18n::trf;

use crate::hid_descriptor::{self, ReportKind};

pub const USB_PRODUCT_ID: u16 = 0xf015;
pub const USB_INTERFACE: u8 = 1;
pub const STATUS_REPORT_ID: u8 = 1;
pub const STATUS_REPORT_LEN: usize = 544;

pub fn status_descriptor(bytes: &[u8]) -> bool {
    hid_descriptor::single_application(bytes, 0xff00, 1)
        && hid_descriptor::report_bits(bytes, ReportKind::Input, STATUS_REPORT_ID)
            == Some((STATUS_REPORT_LEN - 1) * 8)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub deciwatts: u16,
    pub centiamperes: u16,
    pub millivolts: u16,
    pub hotspot_centidegrees: Option<i16>,
    pub channel_milliamperes: [u16; 6],
}

impl Status {
    pub fn serial_number(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }

    pub fn parse(report: &[u8]) -> Result<Self, String> {
        if report.len() != STATUS_REPORT_LEN {
            return Err(trf(
                "expected a status report of {0} bytes, found {1}",
                &[&STATUS_REPORT_LEN, &report.len()],
            ));
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(trf(
                "expected report ID {0}, found {1}",
                &[
                    &format!("{STATUS_REPORT_ID:#04x}"),
                    &format!("{:#04x}", report[0]),
                ],
            ));
        }
        let word = |at: usize| u16::from_be_bytes([report[at], report[at + 1]]);
        Ok(Self {
            serial: (word(3), word(5)),
            deciwatts: word(0xc7),
            centiamperes: word(0xc9),
            millivolts: word(0xcf),
            hotspot_centidegrees: match word(0xe1) as i16 {
                i16::MIN | i16::MAX => None,
                value => Some(value),
            },
            channel_milliamperes: std::array::from_fn(|i| word(0x6f + 2 * i)),
        })
    }
}
