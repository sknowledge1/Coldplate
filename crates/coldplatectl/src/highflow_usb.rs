use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::highflow_usb::HighFlowUsb;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::{CommandResult, firmware_note, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read flow and both temperatures over USB")]
    Status,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = HighFlowUsb::selected(serial)?;
    let device = HighFlowUsb::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status()?;
    let temperature = |raw: Option<i16>| {
        raw.map_or_else(
            || tr("no value"),
            |v| format!("{:.2} °C", f32::from(v) / 100.0),
        )
    };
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
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let mut text = trf("Flow meter on {0}", &[&device.path().display()]);
    text.push('\n');
    for (label, value) in rows {
        let pad = width - label.chars().count();
        writeln!(text, "{label}: {}{value}", " ".repeat(pad))?;
    }
    print(&text)
}
