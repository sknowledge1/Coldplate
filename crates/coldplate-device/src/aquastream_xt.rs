use coldplate_proto::aquastream_xt::{
    SETTINGS_REPORT_ID, SETTINGS_REQUEST_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN, Status,
    USB_PRODUCT_ID,
};

use crate::feature_status::{Device, FeatureStatus};

pub type AquastreamXt = Device<Status>;

impl FeatureStatus for Status {
    const LABEL: &'static str = "aquastream XT";
    const COMMAND: &'static str = "coldplatectl aquastream-xt --serial NUMBER status";
    const PRODUCT_ID: u16 = USB_PRODUCT_ID;
    const REPORT_ID: u8 = STATUS_REPORT_ID;
    const REPORT_LEN: usize = STATUS_REPORT_LEN;
    const SETTINGS: Option<(u8, usize)> = Some((SETTINGS_REPORT_ID, SETTINGS_REQUEST_LEN));

    fn decode(bytes: &[u8], serial: u16) -> Result<Self, String> {
        Self::parse(bytes, serial).map_err(|e| e.to_string())
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}
