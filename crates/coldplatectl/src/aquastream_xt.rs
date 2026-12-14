use std::error::Error;
use std::fmt::Write as _;
use std::time::Instant;

use clap::Subcommand;
use coldplate_device::aquastream_xt::AquastreamXt;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::{AQUASTREAM_XT_SETTINGS_SINCE, Event, Request, hex, write_message};
use coldplate_proto::aquastream_xt::{Section, Settings};
use coldplate_proto::versions;

use crate::{CommandResult, SERVICE_TIMEOUT, firmware_note, print};

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Read current temperatures, pump and fan readings over USB")]
    Status,
    #[command(
        about = "Read the saved pump, fan, alarm and system settings over USB. Writes nothing"
    )]
    Settings,
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    match command {
        Command::Status => status(serial),
        Command::Settings => settings(serial),
    }
}

fn from_service(serial: &str) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
    let Some(mut service) = crate::service()? else {
        return Ok(None);
    };
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < AQUASTREAM_XT_SETTINGS_SINCE => {
                return Ok(None);
            }
            Event::Hello { .. } => break,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
    let query = 1;
    write_message(
        &mut service.writer,
        &Request::ReadAquastreamXtSettings {
            serial: serial.to_owned(),
            query,
        },
    )?;
    let until = Instant::now() + SERVICE_TIMEOUT * 2;
    loop {
        match service.next(until)? {
            Event::AquastreamXtSettings {
                serial: target,
                query: answered,
                report,
            } if target == serial && answered == query => {
                let report = report.map_err(|message| crate::refusal(&message))?;
                return Ok(Some(
                    hex::decode(&report).ok_or("invalid settings from the Coldplate service")?,
                ));
            }
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
}

fn settings(serial: Option<&str>) -> CommandResult {
    let found = AquastreamXt::selected(serial)?;
    let report = match from_service(&found.serial)? {
        Some(report) => report,
        None => {
            let device = AquastreamXt::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
            device.read_status()?;
            device.read_settings()?
        }
    };
    let settings = Settings::parse(&report)?;
    let rows = settings.rows(false);
    let width = rows
        .iter()
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    // i18n: printed by coldplatectl; {0} is a USB serial number
    let mut text = trf("aquastream XT {0}, saved settings", &[&found.serial]);
    text.push('\n');
    for (section, title) in [
        (Section::Pump, tr("Pump")),
        (Section::Fan, tr("Fan")),
        (Section::Alarms, tr("Alarms")),
        (Section::System, tr("System")),
    ] {
        writeln!(text, "\n{title}")?;
        for row in rows.iter().filter(|row| row.section == section) {
            let pad = width - row.name.chars().count();
            writeln!(text, "  {}: {}{}", row.name, " ".repeat(pad), row.value)?;
        }
    }
    writeln!(text, "\n{}", tr("Raw report"))?;
    for chunk in settings.report().chunks(16) {
        writeln!(text, "  {}", hex::encode(chunk))?;
    }
    text.push('\n');
    text.push_str(&tr(
        "Coldplate cannot tell the edition. The fan output needs an Advanced or Ultra, its controller an Ultra. Names follow another project's layout and are not checked on a pump. Bytes without a row are unknown.",
    ));
    text.push('\n');
    print(&text)
}

fn status(serial: Option<&str>) -> CommandResult {
    let found = AquastreamXt::selected(serial)?;
    let device = AquastreamXt::open_selected(&found, coldplate_ipc::udev::how_to_install)?;
    let status = device.read_status()?;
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
