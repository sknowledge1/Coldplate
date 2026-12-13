use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use clap::Subcommand;
use coldplate_device::d5next::{D5Next, Error};
use coldplate_device::hidraw;
use coldplate_i18n::trf;
use coldplate_ipc::d5next::backup::{self, Page, Target};
use coldplate_ipc::d5next::{
    AlarmLimit, Calibration, Edit, FanEdit, Lighting, LightingEdit, LimitSource, Snapshot,
    fan_changes,
};
use coldplate_ipc::{Event, Request, SettingChange, write_message};
use coldplate_proto::d5next::{
    Channel, FIRMWARE_OFFSET, FanField, LIGHT_EFFECTS, Mode, STATUS_REPORT_ID,
    STATUS_REPORT_MIN_LEN, Settings, Status,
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
        return change(serial, command);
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

fn lighting_values(
    state: &Snapshot,
    current: &Settings,
    args: &[String],
) -> Result<Lighting, String> {
    if let [name] = args {
        match name.as_str() {
            "previous" => {
                return state
                    .previous_lighting
                    .ok_or_else(|| "no previous lighting matches these D5 NEXT settings".into());
            }
            "original" => {
                return state.original_lighting.ok_or_else(|| {
                    "no different original lighting available for this D5 NEXT".into()
                });
            }
            _ => {}
        }
    }
    let mut lights = Lighting::from(current);
    let mut seen = std::collections::HashSet::new();
    let mut brightness = None;
    for arg in args {
        let (key, value) = arg
            .split_once('=')
            .ok_or("expected FIELD=VALUE, previous or original")?;
        if !seen.insert(key) {
            return Err(format!("lighting setting {key} appears twice"));
        }
        match key {
            "enabled" => {
                lights.enabled = match value {
                    "on" => true,
                    "off" => false,
                    _ => return Err("choose enabled=on or enabled=off".into()),
                }
            }
            "brightness" => {
                brightness = Some(
                    value
                        .parse::<u8>()
                        .map_err(|_| "choose brightness from 0 to 255")?,
                )
            }
            "colour" => {
                let digits = value.strip_prefix('#').unwrap_or(value);
                let bytes = coldplate_ipc::hex::decode(digits)
                    .filter(|b| b.len() == 3)
                    .ok_or("enter a base colour as RRGGBB")?;
                lights.set_rgb(bytes[0], bytes[1], bytes[2]);
            }
            "effect" => {
                lights.effect = LIGHT_EFFECTS
                    .iter()
                    .find(|effect| effect.key() == value)
                    .ok_or("unknown D5 NEXT effect. See lighting --help")?
                    .code()
            }
            _ => return Err(format!("unknown lighting setting {key}")),
        }
    }
    if let Some(value) = brightness {
        lights.brightness = value;
    }
    Ok(lights)
}

fn lighting_entries(settings: &Settings) -> [(&'static str, String); 4] {
    let lights = Lighting::from(settings);
    let code = lights.effect;
    let effect = LIGHT_EFFECTS
        .iter()
        .find(|effect| effect.code() == code)
        .map_or_else(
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

fn fan_values(state: &Snapshot, args: &[String]) -> Result<Vec<SettingChange>, String> {
    if let [name] = args {
        let restore = match name.as_str() {
            "original" => Some(&state.original_fan),
            "previous" => Some(&state.previous_fan),
            _ => None,
        };
        if let Some(changes) = restore {
            if changes.is_empty() {
                return Err(format!(
                    "no different {name} fan settings available for this D5 NEXT"
                ));
            }
            return Ok(changes.clone());
        }
    }
    args.iter()
        .map(|arg| {
            let (name, value) = arg
                .split_once('=')
                .ok_or("expected FIELD=VALUE, previous or original")?;
            let field = FanField::named(name)?;
            Ok(SettingChange {
                name: field.name(),
                value: field.parse(value)?,
            })
        })
        .collect()
}

fn fan_value(field: FanField, settings: &Settings) -> String {
    if field == FanField::Mode {
        return settings.control(Channel::Fan).mode.to_string();
    }
    format!(
        "{} {}",
        centi(field.get(settings)),
        if field.temperature() { "°C" } else { "%" }
    )
}

fn change(serial: Option<&str>, command: Command) -> CommandResult {
    let serial =
        serial.ok_or("select the D5 NEXT with --serial NUMBER before changing settings")?;
    let restoring = matches!(command, Command::Restore { .. });
    let mut service = crate::service()?.ok_or("start the Coldplate service first")?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + crate::SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. }
                if matches!(command, Command::Lighting { .. })
                    && protocol < coldplate_ipc::D5_NEXT_LIGHTING_SINCE =>
            {
                return Err("update the Coldplate service to edit D5 NEXT lighting".into());
            }
            Event::Hello { protocol, .. }
                if restoring && protocol < coldplate_ipc::D5_NEXT_LIGHTING_SINCE =>
            {
                return Err("update the Coldplate service to restore a D5 NEXT backup".into());
            }
            Event::Hello { protocol, .. }
                if matches!(command, Command::Fan { .. })
                    && protocol < coldplate_ipc::D5_NEXT_FAN_SINCE =>
            {
                return Err("update the Coldplate service to edit the D5 NEXT fan".into());
            }
            Event::Hello { protocol, .. }
                if matches!(command, Command::AlarmLimit { .. })
                    && protocol < coldplate_ipc::D5_NEXT_ALARM_LIMIT_SINCE =>
            {
                return Err(
                    "update the Coldplate service to change the D5 NEXT alarm limit".into(),
                );
            }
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
    let mut request = |query,
                       edit: Option<Edit>,
                       recovery: &str|
     -> Result<_, Box<dyn std::error::Error>> {
        let serial = serial.to_owned();
        let saving = edit.is_some();
        let request = match edit {
            None => Request::ReadD5NextSettings {
                serial: serial.clone(),
                query,
            },
            Some(edit) => edit.request(serial.clone(), query),
        };
        write_message(&mut service.writer, &request)?;
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            match service.next(until) {
                Ok(Event::D5NextSettings {
                    serial: target,
                    query: q,
                    no_write,
                    result,
                }) if target == serial && q == query => {
                    return result.map_err(|mut message| {
                        if !no_write {
                            message.push_str(recovery);
                        }
                        crate::refusal(&message)
                    });
                }
                Ok(Event::Failed { message }) => return Err(crate::refusal(&message)),
                Ok(_) => {}
                Err(e) if saving => {
                    return Err(format!(
                        "D5 NEXT save unconfirmed. Check cooling and read the pump again. {e}{recovery}"
                    )
                    .into());
                }
                Err(e) => return Err(e),
            }
        }
    };
    let state = request(1, None, "")?;
    let current = state.current().ok_or("invalid D5 NEXT settings")?;
    let mut preview = format!(
        "D5 NEXT {serial}, firmware {}{}\n",
        state.firmware,
        firmware_note(&versions::D5_NEXT, state.firmware)
    );
    let (edit, apply) = match command {
        Command::Calibrate { offset, apply } => {
            let offset = match offset.as_str() {
                "previous" => state
                    .previous
                    .ok_or("no previous offset matches this pump and its current settings")?,
                "original" => state
                    .original
                    .ok_or("no original offset saved for this pump and firmware")?,
                text => coldplate_proto::d5next::parse_offset(text)?,
            };
            (Edit::Calibration(Calibration { read: 1, offset }), apply)
        }
        Command::AlarmLimit { limit, apply } => {
            let (limit, source) = match limit.as_str() {
                "previous" => (
                    state.previous_alarm_limit.ok_or(
                        "no previous alarm limit matches this pump and its current settings",
                    )?,
                    LimitSource::Previous,
                ),
                "original" => (
                    state
                        .original_alarm_limit
                        .ok_or("no original alarm limit saved for this pump and firmware")?,
                    LimitSource::Original,
                ),
                text => (
                    coldplate_proto::d5next::parse_alarm_limit(text)?,
                    LimitSource::New,
                ),
            };
            (
                Edit::AlarmLimit(AlarmLimit {
                    read: 1,
                    limit,
                    source,
                }),
                apply,
            )
        }
        Command::Lighting { changes, apply } => {
            let lighting = lighting_values(&state, &current, &changes)?;
            (Edit::Lighting(LightingEdit { read: 1, lighting }), apply)
        }
        Command::Fan {
            changes,
            confirm_fan,
            apply,
        } => {
            let changes = fan_values(&state, &changes)?;
            (
                Edit::Fan(FanEdit {
                    read: 1,
                    changes,
                    confirm_fan,
                }),
                apply,
            )
        }
        Command::Restore {
            file,
            page,
            confirm_fan,
            apply,
        } => {
            let area = match page.as_str() {
                "sensors" => Page::Sensors,
                "fan" => Page::Fan,
                "rgbpx" => Page::Rgbpx,
                _ => unreachable!(),
            };
            if area != Page::Fan && confirm_fan {
                return Err("--confirm-fan only applies to the fan page".into());
            }
            if area == Page::Fan && apply.is_some() && !confirm_fan {
                return Err("saving this page requires --confirm-fan. Only proceed if the connector drives a fan alone".into());
            }
            let target = Target {
                serial: serial.to_owned(),
                firmware: state.firmware,
                demo: false,
            };
            let backup = target.read(&file)?;
            let Some(change) = backup.preview(&state, area)? else {
                return print(
                    "The editable settings on this page already match. Nothing written.\n",
                );
            };
            writeln!(
                preview,
                "Restore {page} only. Pump control, alarms, fan source, timing and flags stay as read."
            )?;
            let edit = match area {
                Page::Sensors => Edit::Calibration(Calibration {
                    read: 1,
                    offset: change.settings.coolant_correction_centidegrees(),
                }),
                Page::Fan => Edit::Fan(FanEdit {
                    read: 1,
                    changes: fan_changes(&current, &change.settings),
                    confirm_fan,
                }),
                Page::Rgbpx => Edit::Lighting(LightingEdit {
                    read: 1,
                    lighting: Lighting::from(&change.settings),
                }),
            };
            (edit, apply)
        }
        _ => unreachable!(),
    };
    let (fingerprint, undo) = match &edit {
        Edit::Calibration(calibration) => {
            let offset = calibration.offset;
            state.calibrated(offset)?;
            let old = current.coolant_correction_centidegrees();
            let coolant = state.coolant.ok_or("no coolant reading")?;
            let predicted = i32::from(coolant) - i32::from(old) + i32::from(offset);
            writeln!(
                preview,
                "Coolant offset {} → {} °C\nCoolant {} → about {} °C",
                centi(old),
                centi(offset),
                centi(coolant),
                centi(predicted)
            )?;
            writeln!(
                preview,
                "Untested on hardware. This can slow the pump or fan and change when alarms sound. Check cooling and any controller using this sensor."
            )?;
            (offset.to_string(), "calibrate previous")
        }
        Edit::AlarmLimit(alarm) => {
            state.alarm_limit(alarm.limit, alarm.source)?;
            let coolant = state.coolant.ok_or("no coolant reading")?;
            writeln!(
                preview,
                "Coolant alarm limit {} → {} °C\nCoolant now {} °C\nAlarm enable mask {:#06x} stays as set",
                centi(current.alarm_coolant_limit_centidegrees()),
                centi(alarm.limit),
                centi(coolant),
                current.alarm_enable()
            )?;
            let source = match alarm.source {
                LimitSource::New => "new",
                LimitSource::Previous => {
                    writeln!(
                        preview,
                        "Restores the limit this pump stored before the last change."
                    )?;
                    "previous"
                }
                LimitSource::Original => {
                    writeln!(
                        preview,
                        "Restores the limit this pump stored before Coldplate first wrote to it."
                    )?;
                    "original"
                }
            };
            if alarm.limit > coldplate_proto::d5next::ALARM_LIMIT_HIGHEST {
                writeln!(
                    preview,
                    "This limit exceeds the rated maximum coolant temperature of 50.00 °C."
                )?;
            }
            writeln!(
                preview,
                "Untested on hardware. Raising the limit can delay a coolant alarm. Pump and fan control stay as set. Check cooling after saving."
            )?;
            (
                format!("alarm:{source}:{}", alarm.limit),
                "alarm-limit previous",
            )
        }
        Edit::Lighting(led) => {
            let lighting = led.lighting;
            let next = state.lighting(lighting)?;
            for ((name, was), (_, proposed)) in lighting_entries(&current)
                .into_iter()
                .zip(lighting_entries(&next))
            {
                if was != proposed {
                    writeln!(preview, "{name}  {was} → {proposed}")?;
                } else {
                    writeln!(preview, "{name}  {was}")?;
                }
            }
            writeln!(
                preview,
                "Untested on hardware. The switch and brightness apply to all LEDs. Only one controller's effect and base colour are known. Some effects ignore the base colour. Check cooling after saving."
            )?;
            let fingerprint = format!("lighting:{}", coldplate_ipc::hex::encode(next.as_report()));
            (fingerprint, "lighting previous")
        }
        Edit::Fan(fan) => {
            let next = state.fan(&fan.changes)?;
            let control = next.control(Channel::Fan);
            writeln!(preview, "Fan controller after saving: {}", control.mode)?;
            let active = match control.mode {
                Mode::PowerPreset => FanField::Power,
                Mode::TargetTemperature => FanField::Target,
                Mode::Curve => FanField::Startup,
                Mode::Other(_) => return Err("unknown fan mode".into()),
            };
            writeln!(
                preview,
                "{} {}, limits {} to {}, fallback {}",
                active.name(),
                fan_value(active, &next),
                fan_value(FanField::Minimum, &next),
                fan_value(FanField::Maximum, &next),
                fan_value(FanField::Fallback, &next)
            )?;
            if control.mode == Mode::Curve && current.control(Channel::Fan).mode != Mode::Curve {
                for (i, point) in control.curve.iter().enumerate() {
                    writeln!(
                        preview,
                        "Point {}  {} °C → {} %",
                        i + 1,
                        centi(point.centidegrees),
                        centi(point.centipercent)
                    )?;
                }
            }
            if control.mode != Mode::PowerPreset {
                writeln!(
                    preview,
                    "Temperature source unchanged: {} (numbering unconfirmed)",
                    control.source
                )?;
            }
            for change in fan_changes(&current, &next) {
                let field = FanField::named(&change.name)?;
                writeln!(
                    preview,
                    "fan.{}  {} → {}",
                    change.name,
                    fan_value(field, &current),
                    fan_value(field, &next)
                )?;
            }
            writeln!(
                preview,
                "Untested on hardware. The fan can slow down or stop. Check cooling and any aquabus controls. Only proceed if this connector drives a fan alone."
            )?;
            let fingerprint = format!("fan:{}", coldplate_ipc::hex::encode(next.as_report()));
            (fingerprint, "fan previous")
        }
    };
    let fingerprint = if restoring {
        format!("restore:{fingerprint}")
    } else {
        fingerprint
    };
    let fingerprint = format!(
        "{serial}:{}:{}:{}:{fingerprint}",
        state.firmware, state.power_cycles, state.settings
    );
    let code = format!("{:08x}", coldplate_ipc::short_hash(&fingerprint));
    if state.alarms.is_none() {
        preview.push_str("The pump did not report its alarm state.\n");
    }
    if apply.is_none() {
        let confirm = if matches!(edit, Edit::Fan(_)) {
            " --confirm-fan"
        } else {
            ""
        };
        writeln!(
            preview,
            "Nothing written. To back up and save these settings, repeat the command with --apply {code}{confirm}."
        )?;
        return print(&preview);
    }
    if apply.as_ref() != Some(&code) {
        return Err(
            "the D5 NEXT preview code does not match. Review the change again without --apply"
                .into(),
        );
    }
    print(&preview)?;
    let next = edit.apply(&state)?;
    let recovery = match &edit {
        Edit::AlarmLimit(alarm) => format!(
            " The limit was {} °C before. If the pump now shows {} °C, preview alarm-limit previous to go back.",
            centi(current.alarm_coolant_limit_centidegrees()),
            centi(alarm.limit)
        ),
        _ => String::new(),
    };
    let answer = request(2, Some(edit), &recovery)?;
    if answer.firmware != state.firmware
        || answer.power_cycles != state.power_cycles
        || answer.current() != Some(next)
    {
        return Err(format!(
            "D5 NEXT save unconfirmed. Check cooling and read the pump again.{recovery}"
        )
        .into());
    }
    print(&format!(
        "Backed up, saved and read back. Use {undo} to review undoing this change.\n"
    ))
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
