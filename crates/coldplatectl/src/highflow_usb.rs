use coldplate_device::highflow_usb::HighFlowUsb;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::readings::{print_table, temperature};
use crate::{CommandResult, firmware_note};

pub fn status(serial: Option<&str>) -> CommandResult {
    let found = HighFlowUsb::selected(serial)?;
    let device = HighFlowUsb::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status()?;
    let rows = [
        (
            tr("Firmware version"),
            format!(
                "{}{}",
                status.firmware,
                firmware_note(&versions::HIGH_FLOW_USB, status.firmware)
            ),
        ),
        (
            tr("Flow"),
            status.flow_decilitres_per_hour.map_or_else(
                || tr("no value"),
                |v| format!("{:.1} l/h", f32::from(v) / 10.0),
            ),
        ),
        (
            tr("External temperature"),
            temperature(status.external_centidegrees),
        ),
        (
            tr("Internal temperature"),
            temperature(status.internal_centidegrees),
        ),
    ];
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let title = trf("Flow meter on {0}", &[&device.path().display()]);
    print_table(title, &rows)
}
