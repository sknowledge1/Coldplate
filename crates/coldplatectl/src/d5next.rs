use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use coldplate_device::d5next::{D5Next, Error};
use coldplate_device::hidraw;
use coldplate_i18n::trf;
use coldplate_proto::d5next::{
    Channel, FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, Settings, Status,
};
use coldplate_proto::versions;

use crate::{CommandResult, STATUS_TIMEOUT, firmware_note, listen, print, save_file};

const HEARD: listen::Heard = listen::Heard {
    name: "D5 NEXT",
    find: D5Next::find,
    report_id: STATUS_REPORT_ID,
    firmware_offset: FIRMWARE_OFFSET,
    known_len: STATUS_REPORT_MIN_LEN,
    firmware_offset_confirmed: true,
};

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

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    let found = D5Next::selected(serial)?;
    let node = found
        .node
        .as_deref()
        .ok_or("the D5 NEXT has no hidraw device file")?;
    let mut device = D5Next::open_read_only(node)
        .map_err(|error| hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install))?;
    let report = match device.read_status_report(STATUS_TIMEOUT) {
        Ok(bytes) => {
            D5Next::confirm(&found.serial, &bytes)?;
            Some(bytes)
        }
        Err(Error::NoStatus) if matches!(command, Command::Get { .. }) => None,
        Err(error) => return Err(error.into()),
    };
    let look = report.as_ref().map(|bytes| {
        versions::look(
            bytes,
            HEARD.report_id,
            HEARD.firmware_offset,
            HEARD.known_len,
        )
    });
    if let Some(warning) = listen::refuse_firmware_1(&HEARD, look)? {
        eprintln!("coldplatectl: {warning}");
    }
    match command {
        Command::Status => show_status(&device, &Status::parse(&report.ok_or(Error::NoStatus)?)?),
        Command::Get { filter } => get(&device, filter.as_deref()),
        Command::Dump { dir } => dump(&device, &report.ok_or(Error::NoStatus)?, &dir),
    }
}

fn centi(raw: impl Into<i32>) -> String {
    let raw = raw.into();
    let sign = if raw < 0 { "-" } else { "" };
    let magnitude = raw.unsigned_abs();
    format!("{sign}{}.{:02}", magnitude / 100, magnitude % 100)
}

fn show_status(device: &D5Next, status: &Status) -> CommandResult {
    let mut text = String::new();
    writeln!(
        text,
        "D5 NEXT on {}, firmware {}{}",
        device.path().display(),
        status.firmware,
        firmware_note(&versions::D5_NEXT, status.firmware)
    )?;
    writeln!(text, "Power-ups: {}", status.power_cycles)?;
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
        if word != 0 {
            writeln!(
                text,
                "Possible alarms: {}",
                coldplate_proto::d5next::alarm_flags(word)
            )?;
        }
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

fn get(device: &D5Next, filter: Option<&str>) -> CommandResult {
    let settings = device.read_settings()?;

    let mut text = String::new();
    for (key, value) in entries(&settings) {
        if filter.is_none_or(|filter| key.contains(filter)) {
            writeln!(text, "{key} = {value}")?;
        }
    }
    print(&text)
}

fn dump(device: &D5Next, status: &[u8], dir: &Path) -> CommandResult {
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    save_file(dir, "input-01.bin", status, &mut summary)?;
    if let Err(error) = Status::parse(status) {
        writeln!(summary, "  not as open-aqua describes it: {error}")?;
    }
    let settings = device.read_settings_report()?;
    save_file(dir, "feature-03.bin", &settings, &mut summary)?;
    if let Err(error) = Settings::from_report(&settings) {
        writeln!(summary, "  not as open-aqua describes it: {error}")?;
    }
    print(&summary)
}
