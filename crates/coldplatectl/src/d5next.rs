use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use coldplate_device::d5next::D5Next;
use coldplate_device::hidraw;
use coldplate_i18n::trf;
use coldplate_proto::d5next::{Channel, Settings, Status};
use coldplate_proto::versions;

use crate::{CommandResult, STATUS_TIMEOUT, firmware_note, print, save_file};

#[derive(Subcommand)]
pub enum Command {
    /// Print the current readings of the connected D5 NEXT. Only reads
    Status,
    /// Print the settings stored on the D5 NEXT. Only reads; Coldplate
    /// cannot change them
    Get {
        /// Only print entries whose name contains this text
        filter: Option<String>,
    },
    /// Save the raw status and settings reports to a folder. Only reads
    /// from the device
    Dump {
        /// Folder to write the reports into; created if missing
        dir: PathBuf,
    },
}

pub fn run(command: Command) -> CommandResult {
    match command {
        Command::Status => status(),
        Command::Get { filter } => get(filter.as_deref()),
        Command::Dump { dir } => dump(&dir),
    }
}

fn open() -> Result<D5Next, Box<dyn Error>> {
    let nodes = D5Next::find()?;
    let Some(node) = nodes.first() else {
        return Err("no D5 NEXT is connected".into());
    };
    D5Next::open_read_only(node).map_err(|error| {
        hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install).into()
    })
}

fn centi(raw: impl Into<i32>) -> String {
    let raw = raw.into();
    let sign = if raw < 0 { "-" } else { "" };
    let magnitude = raw.unsigned_abs();
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

fn status() -> CommandResult {
    let mut device = open()?;
    let status: Status = device.read_status(STATUS_TIMEOUT)?;

    let mut text = String::new();
    writeln!(
        text,
        "D5 NEXT on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::D5_NEXT, status.firmware)
    )?;
    if let Some(coolant) = status.coolant_centidegrees {
        writeln!(text, "Coolant:           {:>7} °C", centi(coolant))?;
    }
    if let Some(flow) = status.flow_decilitres_per_hour {
        // i18n: printed by coldplatectl d5next status; {0} is a flow such as 120.5
        let line = trf("Flow: {0} l/h", &[&format!("{}.{}", flow / 10, flow % 10)]);
        writeln!(text, "{line}")?;
    }
    // i18n: printed by coldplatectl d5next status; {0} and {1} are voltages such as 12.10 and 5.04
    let line = trf(
        "Supply voltage: {0} V (12 V), {1} V (5 V)",
        &[
            &centi(status.supply_12v_centivolts),
            &centi(status.supply_5v_centivolts),
        ],
    );
    writeln!(text, "{line}")?;
    for (index, sensor) in status.software_sensors.iter().enumerate() {
        if let Some(temperature) = sensor {
            writeln!(
                text,
                "Software sensor {}: {:>7} °C",
                index + 1,
                centi(*temperature)
            )?;
        }
    }
    for channel in Channel::ALL {
        let reading = status.channel(channel);
        writeln!(
            text,
            "{:<4}: {:5} rpm  {:6.2} %  {:5.2} V  {:5.3} A  {:5.2} W",
            match channel {
                Channel::Pump => "Pump",
                Channel::Fan => "Fan",
            },
            reading.rpm,
            reading.power_percent(),
            reading.volts(),
            reading.amps(),
            reading.watts()
        )?;
    }
    if let Some(word) = status.alarm_word {
        // i18n: printed by coldplatectl d5next status; {0} is a number in hexadecimal such as 0x00000200
        let line = trf(
            "Alarm word at 0x8B: {0}. What its bits mean is not confirmed.",
            &[&format!("{word:#010x}")],
        );
        writeln!(text, "{line}")?;
    }
    print(&text)
}

fn entries(settings: &Settings) -> Vec<(String, String)> {
    let on_off = |on: bool| if on { "on" } else { "off" }.to_string();
    let mut entries = vec![
        (
            "coolant.offset".to_string(),
            format!("{} °C", centi(settings.coolant_correction_centidegrees())),
        ),
        (
            "alarm.enable".to_string(),
            format!("{:#06x}", settings.alarm_enable()),
        ),
        (
            "alarm.coolant-limit".to_string(),
            format!("{} °C", centi(settings.alarm_coolant_limit_centidegrees())),
        ),
    ];
    for channel in Channel::ALL {
        let key = channel.key();
        let setup = settings.setup(channel);
        let control = settings.control(channel);
        entries.extend([
            (format!("{key}.mode"), control.mode.to_string()),
            (
                format!("{key}.power"),
                format!("{} %", centi(control.power_centipercent)),
            ),
            (format!("{key}.source"), control.source.to_string()),
            (
                format!("{key}.target-temperature"),
                format!("{} °C", centi(control.target_centidegrees)),
            ),
            (
                format!("{key}.startup-temperature"),
                format!("{} °C", centi(control.curve_start_centidegrees)),
            ),
        ]);
        for (index, point) in control.curve.iter().enumerate() {
            entries.push((
                format!("{key}.curve{}", index + 1),
                format!(
                    "{} °C -> {} %",
                    centi(point.centidegrees),
                    centi(point.centipercent)
                ),
            ));
        }
        if let Some(on) = setup.hold_minimum {
            entries.push((format!("{key}.hold-minimum-power"), on_off(on)));
        }
        if let Some(on) = setup.start_boost {
            entries.push((format!("{key}.start-boost"), on_off(on)));
        }
        entries.extend([
            (
                format!("{key}.minimum-power"),
                format!("{} %", centi(setup.minimum_centipercent)),
            ),
            (
                format!("{key}.maximum-power"),
                format!("{} %", centi(setup.maximum_centipercent)),
            ),
            (
                format!("{key}.fallback-power"),
                format!("{} %", centi(setup.fallback_centipercent)),
            ),
            (
                format!("{key}.chart-maximum-speed"),
                format!("{} rpm", setup.chart_maximum_rpm),
            ),
        ]);
    }
    entries
}

fn get(filter: Option<&str>) -> CommandResult {
    let device = open()?;
    let settings = device.read_settings()?;

    let mut text = String::new();
    for (key, value) in entries(&settings) {
        if filter.is_none_or(|filter| key.contains(filter)) {
            writeln!(text, "{key} = {value}")?;
        }
    }
    print(&text)
}

fn dump(dir: &Path) -> CommandResult {
    let mut device = open()?;
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    let status = device.read_status_report(STATUS_TIMEOUT)?;
    save_file(dir, "input-01.bin", &status, &mut summary)?;
    if let Err(error) = Status::parse(&status) {
        writeln!(summary, "  not as open-aqua describes it: {error}")?;
    }
    let settings = device.read_settings_report()?;
    save_file(dir, "feature-03.bin", &settings, &mut summary)?;
    if let Err(error) = Settings::from_report(&settings) {
        writeln!(summary, "  not as open-aqua describes it: {error}")?;
    }
    print(&summary)
}
