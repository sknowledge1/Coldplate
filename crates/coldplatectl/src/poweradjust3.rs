use coldplate_device::poweradjust3::Poweradjust3;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::readings::{print_table, temperature};
use crate::{CommandResult, firmware_note};

pub fn status(serial: Option<&str>) -> CommandResult {
    let found = Poweradjust3::selected(serial)?;
    let device = Poweradjust3::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status()?;
    let rows = [
        (
            tr("Firmware version"),
            format!(
                "{}{}",
                status.firmware,
                firmware_note(&versions::POWERADJUST_3, status.firmware)
            ),
        ),
        (
            tr("Fan controller temperature"),
            temperature(status.controller_centidegrees),
        ),
        (
            tr("External temperature"),
            temperature(status.external_centidegrees),
        ),
        (
            tr("Flow"),
            format!(
                "{:.2} l/h",
                f32::from(status.flow_centilitres_per_hour) / 100.0
            ),
        ),
        (tr("Fan speed"), format!("{} rpm", status.fan_rpm)),
        (
            tr("Fan voltage"),
            format!("{:.2} V", f32::from(status.fan_centivolts) / 100.0),
        ),
        (tr("Fan current"), format!("{} mA", status.fan_milliamps)),
    ];
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let title = trf("poweradjust 3 on {0}", &[&device.path().display()]);
    print_table(title, &rows)
}
