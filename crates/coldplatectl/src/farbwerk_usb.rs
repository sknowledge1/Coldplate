use std::fmt::Write as _;

use clap::Subcommand;
use coldplate_device::farbwerk_usb::FarbwerkUsb;
use coldplate_i18n::{tr, trf};
use coldplate_proto::versions;

use crate::{CommandResult, STATUS_TIMEOUT, firmware_note, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read four temperatures and the red, green and blue levels of each output")]
    Status,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
    }
}

fn status(serial: Option<&str>) -> CommandResult {
    let device = FarbwerkUsb::open(serial, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status(STATUS_TIMEOUT)?;
    // i18n: printed by coldplatectl; {0} is a device node such as /dev/hidraw3
    let mut text = trf("farbwerk on {0}", &[&device.path().display()]);
    text.push('\n');
    writeln!(
        text,
        "{}: {}{}",
        tr("Firmware version"),
        status.firmware,
        firmware_note(&versions::FARBWERK_USB, status.firmware)
    )?;
    writeln!(
        text,
        "{}",
        tr("The four inputs are assumed to be in temperature mode.")
    )?;
    for (index, input) in status.temperatures_centidegrees.into_iter().enumerate() {
        let name = trf("Temperature {0}", &[&(index + 1)]);
        let value = input.map_or_else(
            || tr("no value"),
            |v| format!("{:.2} °C", f32::from(v) / 100.0),
        );
        writeln!(text, "{name}: {value}")?;
    }
    for (index, rgb) in status.rgb_decipercent.into_iter().enumerate() {
        let output = index + 1;
        let names = [
            trf("Output {0} red", &[&output]),
            trf("Output {0} green", &[&output]),
            trf("Output {0} blue", &[&output]),
        ];
        for (name, channel) in names.into_iter().zip(rgb) {
            let value = channel.map_or_else(
                || tr("no value"),
                |v| format!("{:.1} %", f32::from(v) / 10.0),
            );
            writeln!(text, "{name}: {value}")?;
        }
    }
    print(&text)
}
