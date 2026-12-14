use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::ampinel::Ampinel;
use coldplate_i18n::{tr, trf};

use crate::{CommandResult, STATUS_TIMEOUT, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read power, current, voltage and hotspot temperature over USB")]
    Status,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let device = Ampinel::open(serial, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status(STATUS_TIMEOUT)?;
    // i18n: {0} is the device file of an AMPINEL power monitor
    let mut text = trf("AMPINEL on {0}", &[&device.path().display()]);
    text.push('\n');
    let hotspot = status.hotspot_centidegrees.map_or_else(
        || tr("no value"),
        |v| format!("{:.2} °C", f64::from(v) / 100.0),
    );
    writeln!(
        text,
        "{}: {:.1} W",
        tr("Total power"),
        f64::from(status.deciwatts) / 10.0
    )?;
    writeln!(
        text,
        "{}: {:.2} A",
        tr("Total current"),
        f64::from(status.centiamperes) / 100.0
    )?;
    writeln!(text, "{}: {} mV", tr("Input voltage"), status.millivolts)?;
    writeln!(text, "{}: {hotspot}", tr("Hotspot temperature"))?;
    for (i, current) in status.channel_milliamperes.iter().enumerate() {
        writeln!(
            text,
            "{}: {current} mA",
            // i18n: {0} is the channel number reported by the AMPINEL
            trf("Channel {0} current", &[&(i + 1)])
        )?;
    }
    writeln!(
        text,
        "{}",
        tr(
            "Channel numbers follow the AMPINEL report. Their positions on the connector are unknown."
        )
    )?;
    print(&text)
}
