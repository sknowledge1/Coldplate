use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::aquastream_xt::AquastreamXt;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::{CommandResult, firmware_note, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read current temperatures, pump and fan readings over USB")]
    Status,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = AquastreamXt::selected(serial)?;
    let device = AquastreamXt::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status_if_idle()?;
    let temperature = |raw: Option<i16>| {
        raw.map_or_else(
            || tr("no value"),
            |v| format!("{:.2} °C", f32::from(v) / 100.0),
        )
    };
    let whole = |raw: Option<u32>, unit: &str| {
        raw.map_or_else(|| tr("no value"), |v| format!("{v} {unit}"))
    };
    let voltage = |mv: u32| format!("{:.2} V", f64::from((mv + 5) / 10) / 100.0);
    let rows = [
        (
            tr("Firmware version"),
            format!(
                "{}{}",
                status.firmware,
                firmware_note(&versions::AQUASTREAM_XT, status.firmware)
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
        (
            tr("Fan controller temperature"),
            temperature(status.controller_centidegrees),
        ),
        (tr("Pump speed"), whole(status.pump_rpm, "rpm")),
        (tr("Maximum pump speed"), whole(status.pump_max_rpm, "rpm")),
        (tr("Pump voltage"), voltage(status.pump_millivolts)),
        (
            tr("Estimated pump current"),
            whole(status.pump_milliamps, "mA"),
        ),
        (tr("Fan speed"), whole(status.fan_rpm, "rpm")),
        (tr("Fan voltage"), voltage(status.fan_millivolts)),
        (
            tr("Fan output"),
            format!("{:.2} %", f64::from(status.fan_output_hundredths) / 100.0),
        ),
    ];
    let width = rows
        .iter()
        .map(|(label, _)| label.chars().count())
        .max()
        .unwrap_or(0);
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let mut text = trf("aquastream XT on {0}", &[&device.path().display()]);
    text.push('\n');
    for (label, value) in rows {
        let pad = width - label.chars().count();
        writeln!(text, "{label}: {}{value}", " ".repeat(pad))?;
    }
    print(&text)
}
