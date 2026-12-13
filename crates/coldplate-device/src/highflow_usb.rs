use coldplate_i18n::tr;
use coldplate_proto::highflow_usb::{
    STATUS_REPORT_ID, STATUS_REPORT_LEN, Status, USB_PRODUCT_ID, flow_meter_name,
};

use crate::feature_status::{Device, FeatureStatus};
use crate::hidraw::Found;

pub type HighFlowUsb = Device<Status>;

pub fn conflicting_names(found: &Found, nodes: &[Found]) -> bool {
    use coldplate_proto::highflow_usb::is_generic_mps;
    !found.usb_device().is_empty()
        && nodes.iter().any(|other| {
            other.usb_device() == found.usb_device()
                && other.hid != found.hid
                && (flow_meter_name(&other.name) != flow_meter_name(&found.name)
                    || is_generic_mps(&other.name) != is_generic_mps(&found.name))
        })
}

pub fn check_name(found: &Found, nodes: &[Found]) -> Result<(), String> {
    if conflicting_names(found, nodes) {
        return Err(tr(
            "The USB interfaces disagree on the name of this flow meter.",
        ));
    }
    if flow_meter_name(&found.name).is_none() {
        return Err(tr(
            "Coldplate needs a USB name that identifies a high flow USB or mps flow meter. The product ID alone cannot identify the sensor.",
        ));
    }
    Ok(())
}

impl FeatureStatus for Status {
    const LABEL: &'static str = "high flow USB / mps flow";
    const COMMAND: &'static str = "coldplatectl highflow-usb --serial NUMBER status";
    const PRODUCT_ID: u16 = USB_PRODUCT_ID;
    const REPORT_ID: u8 = STATUS_REPORT_ID;
    const REPORT_LEN: usize = STATUS_REPORT_LEN;

    fn check_identity(found: &Found, nodes: &[Found]) -> Result<(), String> {
        check_name(found, nodes)
    }

    fn decode(bytes: &[u8], serial: u16) -> Result<Self, String> {
        Self::parse(bytes, serial).map_err(|e| e.to_string())
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}
