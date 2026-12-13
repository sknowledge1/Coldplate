use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::d5next::{D5Next, Error};
use coldplate_device::hidraw;
use coldplate_i18n::trf;
use coldplate_ipc::d5next::Calibration;
use coldplate_ipc::{Event, Request, write_message};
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
    /// Preview a coolant offset. Saving needs --serial, the service and the preview code
    Calibrate {
        /// New offset in °C (-15.00 to 15.00), previous or original
        #[arg(allow_negative_numbers = true)]
        offset: String,
        /// Save this change on the pump after reviewing the preview
        #[arg(long, value_name = "CODE")]
        apply: Option<String>,
    },
    /// Print the settings stored on the D5 NEXT. Only reads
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
    if let Command::Calibrate { offset, apply } = command {
        return calibrate(serial, &offset, apply.as_deref());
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
        Command::Dump { dir } => dump(&device, &report.ok_or(Error::NoStatus)?, &dir),
        Command::Calibrate { .. } => unreachable!(),
    }
}

fn calibrate(serial: Option<&str>, text: &str, apply: Option<&str>) -> CommandResult {
    let serial = serial.ok_or("select the D5 NEXT with --serial NUMBER before calibrate")?;
    let mut service = crate::service()?.ok_or("start the Coldplate service first")?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. }
                if protocol < coldplate_ipc::D5_NEXT_CALIBRATION_SINCE =>
            {
                return Err("update the Coldplate service to calibrate a D5 NEXT".into());
            }
            Event::Hello { .. } => break,
            Event::Failed { message } => return Err(crate::refusal(&message)),
            _ => {}
        }
    }
    let mut request = |query, edit| -> Result<_, Box<dyn std::error::Error>> {
        let serial = serial.to_owned();
        let request = match edit {
            None => Request::ReadD5NextSettings {
                serial: serial.clone(),
                query,
            },
            Some(edit) => Request::CalibrateD5Next {
                serial: serial.clone(),
                query,
                edit,
            },
        };
        write_message(&mut service.writer, &request)?;
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            match service.next(until) {
                Ok(Event::D5NextSettings {
                    serial: target,
                    query: q,
                    result,
                }) if target == serial && q == query => {
                    return result.map_err(|e| crate::refusal(&e));
                }
                Ok(Event::Failed { message }) => return Err(crate::refusal(&message)),
                Ok(_) => {}
                Err(e) if edit.is_some() => {
                    return Err(format!(
                        "D5 NEXT save unconfirmed. Check cooling and read the pump again. {e}"
                    )
                    .into());
                }
                Err(e) => return Err(e),
            }
        }
    };
    let state = request(1, None)?;
    let current = state.current().ok_or("invalid D5 NEXT settings")?;
    let offset = match text {
        "previous" => state
            .previous
            .ok_or("no previous offset matches this pump and its current settings")?,
        "original" => state
            .original
            .ok_or("no original offset saved for this pump and firmware")?,
        _ => coldplate_proto::d5next::parse_offset(text)?,
    };
    let next = state.calibrated(offset)?;
    let old = current.coolant_correction_centidegrees();
    let coolant = state.coolant.ok_or("no coolant reading")?;
    let predicted = i32::from(coolant) - i32::from(old) + i32::from(offset);
    let fingerprint = format!(
        "{serial}:{}:{}:{}:{offset}",
        state.firmware, state.power_cycles, state.settings
    );
    let code = format!("{:08x}", coldplate_ipc::short_hash(&fingerprint));
    let mut preview = format!(
        "D5 NEXT {serial}, firmware {}{}\nCoolant offset {} → {} °C\nCoolant {} → about {} °C\n",
        state.firmware,
        firmware_note(&versions::D5_NEXT, state.firmware),
        centi(old),
        centi(offset),
        centi(coolant),
        centi(predicted)
    );
    if state.alarms.is_none() {
        preview.push_str("The pump did not report its alarm state.\n");
    }
    preview.push_str("Untested on hardware. This can slow the pump or fan and change when alarms sound. Check cooling and any controller using this sensor.\n");
    if apply.is_none() {
        writeln!(
            preview,
            "Nothing written. To back up and save this offset, repeat the command with --apply {code}."
        )?;
        return print(&preview);
    }
    if apply != Some(&code) {
        return Err(
            "the D5 NEXT preview code does not match. Review the change again without --apply"
                .into(),
        );
    }
    print(&preview)?;
    let answer = request(2, Some(Calibration { read: 1, offset }))?;
    if answer.firmware != state.firmware
        || answer.power_cycles != state.power_cycles
        || answer.current() != Some(next)
    {
        return Err("D5 NEXT save unconfirmed. Check cooling and read the pump again".into());
    }
    print("Backed up, saved and read back. Use calibrate previous to review undoing this change.\n")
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
