use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::poweradjust3::Poweradjust3;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::{CommandResult, firmware_note, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read current temperatures, flow and fan readings over USB")]
    Status,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = Poweradjust3::selected(serial)?;
    let device = Poweradjust3::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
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
        (
            tr("Output (unverified)"),
            // i18n: {0} is a percentage such as 100.00 %, {1} the raw byte such as 0xff.
            trf(
                "{0} (raw byte {1})",
                &[
                    &format!("{:.2} %", f64::from(status.output_hundredths()) / 100.0),
                    &format!("{:#04x}", status.output_raw),
                ],
            ),
        ),
    ];
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let mut text = trf("poweradjust 3 on {0}", &[&device.path().display()]);
    text.push('\n');
    for (label, value) in rows {
        let pad = width - label.chars().count();
        writeln!(text, "{label}: {}{value}", " ".repeat(pad))?;
    }
    print(&text)
}
