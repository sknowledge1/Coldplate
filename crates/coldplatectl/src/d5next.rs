mod change;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Subcommand;
use coldplate_device::d5next::{D5Next, Error};
use coldplate_device::hidraw;
use coldplate_i18n::trf;
use coldplate_ipc::d5next::Lighting;
use coldplate_ipc::d5next::backup::{self, Target};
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
    #[command(about = "Print the current readings of the connected D5 NEXT. Only reads")]
    Status,
    #[command(
        about = "Preview a coolant offset. Saving needs --serial, the service and the preview code"
    )]
    Calibrate {
        #[arg(
            allow_negative_numbers = true,
            help = "New offset in °C (-15.00 to 15.00), previous or original"
        )]
        offset: String,
        #[arg(
            long,
            value_name = "CODE",
            help = "Save this change on the pump after reviewing the preview"
        )]
        apply: Option<String>,
    },
    #[command(
        about = "Preview the coolant alarm limit. Saving needs --serial, the service and the preview code"
    )]
    AlarmLimit {
        #[arg(
            allow_negative_numbers = true,
            help = "New limit in °C (5.00 to 50.00), or previous or original to restore a limit this pump stored, up to 100.00"
        )]
        limit: String,
        #[arg(
            long,
            value_name = "CODE",
            help = "Save this change on the pump after reviewing the preview"
        )]
        apply: Option<String>,
    },
    #[command(
        about = "Preview settings for the separate fan connector. Saving needs --serial and the service"
    )]
    Fan {
        #[arg(
            required = true,
            value_name = "FIELD=VALUE",
            help = "mode=power-preset|target-temperature|curve, power=%, minimum-power=%, maximum-power=%, fallback-power=%, target-temperature=°C, startup-temperature=°C, curve1.temperature=°C or curve1.power=% through point 16. Use previous or original alone to review a restore"
        )]
        changes: Vec<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm the connector drives only a fan, with no pump or flow sensor attached"
        )]
        confirm_fan: bool,
        #[arg(
            long,
            value_name = "CODE",
            requires = "confirm_fan",
            help = "Save the reviewed fan settings on the D5 NEXT"
        )]
        apply: Option<String>,
    },
    #[command(about = "Preview RGBpx settings. Saving needs --serial and the service")]
    Lighting {
        #[arg(
            required = true,
            value_name = "FIELD=VALUE",
            help = "enabled=on|off, brightness=0..255, colour=RRGGBB or effect=NAME. Colour sets master brightness unless brightness is given. The switch stays as set. Effects include single-colour, breathing, rotating-rainbow, blinking, colour-change, sequence, scanner, laser, wave, colour-sequence, colour-shift, flame, rain and swiping-rainbow. Use previous or original alone to review a restore"
        )]
        changes: Vec<String>,
        #[arg(
            long,
            value_name = "CODE",
            help = "Save the reviewed lighting settings on the D5 NEXT"
        )]
        apply: Option<String>,
    },
    #[command(about = "Print the settings stored on the D5 NEXT. Only reads")]
    Get {
        #[arg(help = "Only print entries whose name contains this text")]
        filter: Option<String>,
    },
    #[command(
        about = "Preview one page of a Coldplate D5 NEXT backup. Saving needs --serial and the service"
    )]
    Restore {
        #[arg(help = "Coldplate backup (d5next-settings.json)")]
        file: PathBuf,
        #[arg(long, value_parser = ["sensors", "fan", "rgbpx"], help = "Page to review and restore")]
        page: String,
        #[arg(
            long,
            requires = "apply",
            help = "Confirm the connector drives only a fan. Required when saving the fan page"
        )]
        confirm_fan: bool,
        #[arg(long, value_name = "CODE", help = "Save the reviewed page on the pump")]
        apply: Option<String>,
    },
    #[command(
        about = "Save raw reports and a Coldplate settings backup to a folder. Only reads from the device"
    )]
    Dump {
        #[arg(help = "Folder to write the reports into; created if missing")]
        dir: PathBuf,
    },
}

pub fn run(serial: Option<&str>, command: Command) -> CommandResult {
    if matches!(
        command,
        Command::Calibrate { .. }
            | Command::AlarmLimit { .. }
            | Command::Fan { .. }
            | Command::Lighting { .. }
            | Command::Restore { .. }
    ) {
        return change::change(serial, command);
    }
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
        Command::Dump { dir } => dump(
            &mut device,
            &found.serial,
            &report.ok_or(Error::NoStatus)?,
            &dir,
        ),
        Command::Calibrate { .. }
        | Command::AlarmLimit { .. }
        | Command::Fan { .. }
        | Command::Lighting { .. }
        | Command::Restore { .. } => {
            unreachable!()
        }
    }
}

fn lighting_entries(settings: &Settings) -> [(&'static str, String); 4] {
    let lights = Lighting::from(settings);
    let code = lights.effect;
    let effect = coldplate_proto::octo::Effect::from_code(code).map_or_else(
        || format!("unknown ({code:#04x})"),
        |effect| effect.key().to_owned(),
    );
    let colour = if settings.can_edit_led_effect() {
        let (r, g, b) = lights.colour().to_rgb();
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        "unconfirmed".into()
    };
    [
        (
            "lighting.enabled",
            if lights.enabled { "on" } else { "off" }.into(),
        ),
        ("lighting.brightness", lights.brightness.to_string()),
        ("lighting.effect", effect),
        (
            "lighting.colour",
            format!(
                "{colour} (hue {}, saturation {})",
                lights.hue, lights.saturation
            ),
        ),
    ]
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
            entries.push((
                format!("{key}.hold-minimum-power"),
                format!("{} (unconfirmed)", on_off(on)),
            ));
        }
        if let Some(on) = setup.start_boost {
            entries.push((
                format!("{key}.start-boost"),
                format!("{} (unconfirmed)", on_off(on)),
            ));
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
    entries.extend(lighting_entries(settings).map(|(name, value)| (name.to_string(), value)));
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

fn dump(device: &mut D5Next, serial: &str, status: &[u8], dir: &Path) -> CommandResult {
    fs::create_dir_all(dir).map_err(|error| format!("cannot create {}: {error}", dir.display()))?;

    let mut summary = String::new();
    save_file(dir, "input-01.bin", status, &mut summary)?;
    let settings = device.read_settings_report()?;
    save_file(dir, "feature-03.bin", &settings, &mut summary)?;
    match backup_bytes(device, serial, status, &settings) {
        Ok(bytes) => save_file(dir, backup::FILE_NAME, &bytes, &mut summary)?,
        Err(error) => writeln!(summary, "  No D5 NEXT backup created: {error}")?,
    }
    print(&summary)
}

fn backup_bytes(
    device: &mut D5Next,
    serial: &str,
    status: &[u8],
    settings: &[u8],
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let start = Status::parse(status)?;
    let settings = Settings::from_report(settings)?;
    let fresh = device.fresh_status_report(STATUS_TIMEOUT)?;
    D5Next::confirm(serial, &fresh)?;
    let end = Status::parse(&fresh)?;
    if start.firmware != end.firmware || start.power_cycles != end.power_cycles {
        return Err("the D5 NEXT changed during the backup".into());
    }
    let target = Target {
        serial: serial.to_owned(),
        firmware: end.firmware,
        demo: false,
    };
    Ok(target.backup(&settings)?)
}
