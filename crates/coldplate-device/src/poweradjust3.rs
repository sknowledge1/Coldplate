use coldplate_proto::poweradjust3::{STATUS_REPORT_ID, STATUS_REPORT_LEN, Status, USB_PRODUCT_ID};

use crate::feature_status::{Device, FeatureStatus};

pub type Poweradjust3 = Device<Status>;

impl FeatureStatus for Status {
    const LABEL: &'static str = "poweradjust 3";
    const COMMAND: &'static str = "coldplatectl poweradjust3 --serial NUMBER status";
    const PRODUCT_ID: u16 = USB_PRODUCT_ID;
    const REPORT_ID: u8 = STATUS_REPORT_ID;
    const REPORT_LEN: usize = STATUS_REPORT_LEN;

    fn decode(bytes: &[u8], serial: u16) -> Result<Self, String> {
        Self::parse(bytes, serial).map_err(|e| e.to_string())
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}
