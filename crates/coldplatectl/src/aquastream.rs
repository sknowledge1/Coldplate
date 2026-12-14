use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::aquastream::Aquastream;
use coldplate_device::hidraw;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::{CommandResult, STATUS_TIMEOUT, firmware_note, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read current temperatures, flow, pressure, pump and fan readings over USB")]
    Status,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = Aquastream::selected(serial)?;
    let node = found
        .node
        .as_deref()
        .ok_or("the aquastream ULTIMATE has no hidraw device file")?;
    let device = Aquastream::open_read_only(node)
        .map_err(|error| hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install))?;
    let status = device.read_status(&found.serial, STATUS_TIMEOUT)?;
    let temperature = |raw: Option<i16>| {
        raw.map_or_else(
            || tr("no value"),
            |v| format!("{:.2} °C", f32::from(v) / 100.0),
        )
    };
    let flow = status.flow_decilitres_per_hour.map_or_else(
        || tr("no value"),
        |v| format!("{:.1} l/h", f32::from(v) / 10.0),
    );
    let rows = [
        (
            tr("Firmware version"),
            format!(
                "{}{}",
                status.firmware,
                firmware_note(&versions::AQUASTREAM_ULTIMATE, status.firmware)
            ),
        ),
        (
            tr("Coolant temperature"),
            temperature(status.coolant_centidegrees),
        ),
        (
            tr("External temperature"),
            temperature(status.external_centidegrees),
        ),
        (tr("Flow"), flow),
        (tr("Pressure"), format!("{} mbar", status.pressure_millibar)),
        (tr("Pump speed"), format!("{} rpm", status.pump.rpm)),
        (tr("Pump voltage"), format!("{:.2} V", status.pump.volts())),
        (
            tr("Pump current"),
            format!("{} mA", status.pump.current_milliamps),
        ),
        (tr("Pump power"), format!("{:.2} W", status.pump.watts())),
        (tr("Fan speed"), format!("{} rpm", status.fan.rpm)),
        (tr("Fan voltage"), format!("{:.2} V", status.fan.volts())),
        (
            tr("Fan current"),
            format!("{} mA", status.fan.current_milliamps),
        ),
        (tr("Fan power"), format!("{:.2} W", status.fan.watts())),
        (tr("Fan torque (raw)"), status.fan_torque_raw.to_string()),
        (tr("Fan output (raw)"), status.fan_output_raw.to_string()),
    ];
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let mut text = trf("aquastream ULTIMATE on {0}", &[&node.display()]);
    text.push('\n');
    for (label, value) in rows {
        let pad = width - label.chars().count();
        writeln!(text, "{label}: {}{value}", " ".repeat(pad))?;
    }
    print(&text)
}
