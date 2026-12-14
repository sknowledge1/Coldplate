use std::fmt::Write as _;
use std::time::{Duration, Instant};

use coldplate_ipc::d5next::backup::{Page, Target};
use coldplate_ipc::d5next::{
    AlarmLimit, Calibration, Edit, FanEdit, Lighting, LightingEdit, LimitSource, Snapshot,
    fan_changes,
};
use coldplate_ipc::{Event, Request, SettingChange, write_message};
use coldplate_proto::d5next::{Channel, FanField, LIGHT_EFFECTS, Mode, Settings};
use coldplate_proto::versions;

use super::{Command, centi, lighting_entries};
use crate::{CommandResult, firmware_note, print};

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

pub(super) fn change(serial: Option<&str>, command: Command) -> CommandResult {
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
                Page::Pump => unreachable!(),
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
        Edit::Pump(_) => unreachable!(),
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
