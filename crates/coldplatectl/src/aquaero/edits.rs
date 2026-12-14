use std::error::Error;
use std::fmt::Write as _;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coldplate_i18n::{tr, trf};
use coldplate_ipc::aquaero::{
    AssignmentChange, AssignmentEdit, Control, Curve, Mode, PointChange, PointEdit, PointField,
    PresetChange, PresetEdit, SharedAssignmentEdit, SharedPointChange, SharedPointEdit,
    SharedPresetChange, SharedPresetEdit, SharedTargetChange, SharedTargetEdit, Snapshot,
    TargetChange, TargetEdit, parse_point_temperature, parse_preset, parse_target, source_name,
};
use coldplate_ipc::{
    AQUAERO_ASSIGNMENT_SINCE, AQUAERO_FIRST_POINT_SINCE, AQUAERO_LAST_TEMPERATURE_SINCE,
    AQUAERO_POINT_SINCE, AQUAERO_POINT_TEMPERATURE_SINCE, AQUAERO_PRESET_SINCE,
    AQUAERO_SHARED_ASSIGNMENT_SINCE, AQUAERO_SHARED_POINT_SINCE, AQUAERO_SHARED_PRESET_SINCE,
    AQUAERO_SHARED_TARGET_SINCE, AQUAERO_TARGET_SINCE, AquaeroStatus, Event, HostSensorInfo,
    Request, Sample, SeenDevice, short_hash, values, write_message,
};
use coldplate_proto::aquaero::{
    FLAG_HOLD_MINIMUM_POWER, Model, SETTINGS_REPORT_LEN, SettingsError, USB_PRODUCT_ID,
};
use coldplate_proto::versions;

use super::CurvePoint;
use crate::{CommandResult, SERVICE_TIMEOUT, firmware_note, print, refusal, through};

const UNCONFIRMED: &str = "aquaero change unconfirmed. Check cooling and read the settings again";

#[derive(Default)]
struct Live {
    source: Option<(AquaeroStatus, String)>,
    sensors: Vec<HostSensorInfo>,
    sample: Option<Sample>,
}

impl Live {
    fn source(devices: &[SeenDevice], serial: &str) -> Option<(AquaeroStatus, String)> {
        let aquaeros = devices.iter().filter(|d| d.product == USB_PRODUCT_ID);
        let mut matching = aquaeros.clone().filter(|d| d.serial == serial);
        let device = matching.next()?;
        let status = device.aquaero?;
        if matching.next().is_some() || device.unreachable || !device.reading.is_empty() {
            return None;
        }
        let source = &device.aquaero_source;
        if !source.is_empty() {
            return (source.starts_with("aquaero-usb/") && source.ends_with('/'))
                .then(|| (status, source.clone()));
        }
        let owners =
            aquaeros.filter(|d| d.aquaero.is_some() && !d.unreachable && d.reading.is_empty());
        (owners.count() == 1).then(|| (status, "aquaero/".into()))
    }

    fn readings(&self, status: AquaeroStatus, output: u8) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        let source = self.source.as_ref().filter(|(seen, _)| *seen == status);
        let sample = self
            .sample
            .as_ref()
            .filter(|s| now.is_some_and(|t| t.as_secs().abs_diff(s.time) <= 10));
        let Some(((_, source), sample)) = source.zip(sample) else {
            return tr("No recent fan readings.");
        };
        let prefix = format!("{source}fan{output}/");
        let readings = self
            .sensors
            .iter()
            .zip(&sample.host)
            .filter(|(s, value)| s.id.starts_with(&prefix) && value.is_some())
            .map(|(s, value)| values::measured_text(*value, &s.id, s.unit))
            .collect::<Vec<_>>();
        if readings.is_empty() {
            tr("No recent fan readings.")
        } else {
            trf("Latest fan readings: {0}", &[&readings.join("  ")])
        }
    }
}

#[derive(Clone, Copy)]
enum Edit {
    Assignment(AssignmentEdit),
    SharedAssignment(SharedAssignmentEdit),
    Preset(PresetEdit),
    SharedPreset(SharedPresetEdit),
    Target(TargetEdit),
    SharedTarget(SharedTargetEdit),
    Point(PointField, PointEdit),
    SharedPoint(PointField, SharedPointEdit),
}

fn request(
    service: &mut through::Socket,
    serial: &str,
    edit: Option<Edit>,
    live: &mut Live,
) -> Result<Snapshot, Box<dyn Error>> {
    let serial = serial.to_owned();
    let query = if edit.is_some() { 2 } else { 1 };
    let request = match edit {
        Some(Edit::SharedPoint(PointField::Temperature, edit)) => {
            Request::SetAquaeroSharedPointTemperature {
                serial: serial.clone(),
                query,
                edit,
            }
        }
        Some(Edit::SharedPoint(PointField::Output, edit)) => Request::SetAquaeroSharedPoint {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::Point(PointField::Temperature, edit)) => Request::SetAquaeroPointTemperature {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::Point(PointField::Output, edit)) => Request::SetAquaeroPoint {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::SharedTarget(edit)) => Request::SetAquaeroSharedTarget {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::Target(edit)) => Request::SetAquaeroTarget {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::SharedPreset(edit)) => Request::SetAquaeroSharedPreset {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::SharedAssignment(edit)) => Request::SetAquaeroSharedAssignment {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::Assignment(edit)) => Request::SetAquaeroAssignment {
            serial: serial.clone(),
            query,
            edit,
        },
        Some(Edit::Preset(edit)) => Request::SetAquaeroPreset {
            serial: serial.clone(),
            query,
            edit,
        },
        None => Request::ReadAquaeroSettings {
            serial: serial.clone(),
            query,
        },
    };
    let interrupted = |error: Box<dyn Error>| -> Box<dyn Error> {
        if edit.is_some() {
            format!("{UNCONFIRMED}. {error}").into()
        } else {
            error
        }
    };
    write_message(&mut service.writer, &request).map_err(|e| interrupted(e.into()))?;
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match service.next(until).map_err(interrupted)? {
            Event::AquaeroSettings {
                serial: target,
                query: q,
                result,
            } if target == serial && q == query => {
                return result.map(|s| *s).map_err(|e| refusal(&e));
            }
            Event::Failed { message } => return Err(refusal(&message)),
            Event::HostSensors { sensors } => {
                live.sensors = sensors;
                live.sample = None;
            }
            Event::Devices { devices } => {
                live.source = Live::source(&devices, &serial);
                live.sample = None;
            }
            Event::History { mut samples } => live.sample = samples.pop(),
            Event::Sample(sample) => live.sample = Some(sample),
            _ => {}
        }
    }
}

fn power(raw: u16) -> String {
    format!("{:.2} %", f64::from(raw) / 100.0)
}

fn degrees(raw: impl Into<f64>) -> String {
    format!("{:.2} °C", raw.into() / 100.0)
}

struct Review<'a> {
    serial: &'a str,
    service: through::Socket,
    live: Live,
    state: Snapshot,
}

impl<'a> Review<'a> {
    fn read(serial: &'a str, since: u32) -> Result<Self, Box<dyn Error>> {
        if serial.trim().is_empty() {
            return Err("choose an aquaero with --serial NUMBER".into());
        }
        let mut service = through::needed()?;
        write_message(&mut service.writer, &Request::Subscribe)?;
        let until = Instant::now() + SERVICE_TIMEOUT;
        loop {
            match service.next(until)? {
                Event::Hello { protocol, .. } if protocol < since => {
                    return Err(match since {
                        AQUAERO_FIRST_POINT_SINCE => {
                            tr("update the Coldplate service to change the output at aquaero curve point 1")
                        }
                        AQUAERO_SHARED_ASSIGNMENT_SINCE => {
                            tr("update the Coldplate service to move a fan into or out of a shared aquaero preset")
                        }
                        AQUAERO_ASSIGNMENT_SINCE => {
                            tr("update the Coldplate service to assign a different preset to an aquaero fan")
                        }
                        AQUAERO_LAST_TEMPERATURE_SINCE => {
                            tr("update the Coldplate service to change the temperature of aquaero curve point 16")
                        }
                        AQUAERO_SHARED_POINT_SINCE => {
                            tr("update the Coldplate service to change shared aquaero curve points")
                        }
                        AQUAERO_SHARED_TARGET_SINCE => {
                            tr("update the Coldplate service to change shared aquaero PID targets")
                        }
                        AQUAERO_SHARED_PRESET_SINCE => {
                            tr("update the Coldplate service to change shared aquaero presets")
                        }
                        AQUAERO_POINT_TEMPERATURE_SINCE => {
                            tr("update the Coldplate service to change aquaero curve point temperatures")
                        }
                        AQUAERO_POINT_SINCE => {
                            tr("update the Coldplate service to change aquaero curve points")
                        }
                        AQUAERO_TARGET_SINCE => {
                            tr("update the Coldplate service to change aquaero PID targets")
                        }
                        _ => tr("update the Coldplate service to change aquaero presets"),
                    }
                    .into());
                }
                Event::Hello { .. } => break,
                Event::Failed { message } => return Err(refusal(&message)),
                _ => {}
            }
        }
        let mut live = Live::default();
        let state = request(&mut service, serial, None, &mut live)?;
        if !state.writable {
            return Err(tr("Coldplate can only read these aquaero settings.").into());
        }
        state.revision.ok_or("missing aquaero settings revision")?;
        Ok(Self {
            serial,
            service,
            live,
            state,
        })
    }

    fn code(
        &self,
        operation: &str,
        change: impl serde::Serialize,
        undo: bool,
    ) -> Result<String, serde_json::Error> {
        let mut settings = self.state.clone();
        settings.temperatures = None;
        let fingerprint = serde_json::to_string(&(operation, self.serial, settings, change, undo))?;
        Ok(format!("{:08x}", short_hash(&fingerprint)))
    }

    fn input(&self, output: u8, source: u16) -> Result<String, SettingsError> {
        let fan = self.state.outputs[usize::from(output - 1)];
        let hold = Self::hold(fan.flags);
        let input = self.reading(source)?;
        Ok(format!("{hold}\n{input}"))
    }

    fn reading(&self, source: u16) -> Result<String, SettingsError> {
        let reading = self
            .state
            .temperatures
            .and_then(|t| t[usize::from(source)])
            .ok_or(SettingsError::TargetMissing)?;
        Ok(trf(
            "{0} at review: {1}",
            &[&source_name(source), &degrees(reading)],
        ))
    }

    fn hold(flags: u8) -> String {
        if flags & FLAG_HOLD_MINIMUM_POWER != 0 {
            tr("Hold minimum power is on.")
        } else {
            tr("Hold minimum power is off.")
        }
    }

    fn confirm(
        &self,
        outputs: &[u8],
        action: &str,
        risk: &str,
        code: &str,
        apply: Option<&str>,
    ) -> Result<bool, Box<dyn Error>> {
        let Self {
            serial,
            state,
            live,
            ..
        } = self;
        let shared = outputs.len() > 1;
        let model = Model::from_hardware(state.status.hardware).ok_or("unknown aquaero model")?;
        let firmware = state.status.firmware;
        let unit = trf(
            "{0}, serial {1}, firmware {2}",
            &[&model.name(), &serial, &firmware],
        );
        let mut text = format!("{unit}{}\n", firmware_note(&versions::AQUAERO, firmware));
        for &output in outputs {
            let fan = state.outputs[usize::from(output - 1)];
            let mode = if fan.mode == Mode::Pwm { "PWM" } else { "DC" };
            let limits = trf(
                "Fan {0} ({1}), power limits {2} to {3}",
                &[&output, &mode, &power(fan.min_power), &power(fan.max_power)],
            );
            writeln!(text, "{limits}")?;
            if shared {
                writeln!(text, "{}", Self::hold(fan.flags))?;
            }
            writeln!(text, "{}", live.readings(state.status, output))?;
        }
        writeln!(text, "{action}")?;
        let check = tr(
            "The service checks every settings byte after writing. It sends no save command. Fan response and persistence after power loss are unknown.",
        );
        writeln!(text, "{risk}\n{check}")?;
        let Some(apply) = apply else {
            let hint = if shared {
                // i18n: {0} is a review code. Keep --apply and --confirm-fans as written.
                trf(
                    "Nothing written. To apply, repeat the command with --apply {0} --confirm-fans.",
                    &[&code],
                )
            } else {
                // i18n: {0} is a review code. Keep --apply and --confirm-fan as written.
                trf(
                    "Nothing written. To apply, repeat the command with --apply {0} --confirm-fan.",
                    &[&code],
                )
            };
            print(&format!("{text}{hint}\n"))?;
            return Ok(false);
        };
        if apply != code {
            if shared {
                return Err("the aquaero preview code does not match. Review the change again without --apply and --confirm-fans".into());
            }
            return Err("the aquaero preview code does not match. Review the change again without --apply and --confirm-fan".into());
        }
        print(&text)?;
        Ok(true)
    }

    fn write(mut self, edit: Edit) -> Result<Snapshot, Box<dyn Error>> {
        let answer = request(&mut self.service, self.serial, Some(edit), &mut self.live)?;
        let state = self.state;
        if state.status != answer.status
            || state.outputs != answer.outputs
            || state.controllers != answer.controllers
        {
            return Err(UNCONFIRMED.into());
        }
        Ok(answer)
    }
}

fn done(numbers: impl std::fmt::Display, can_undo: bool, shared: bool) -> CommandResult {
    let done = trf(
        "All {0} settings bytes matched on read-back. No save sent.",
        &[&SETTINGS_REPORT_LEN],
    );
    let hint = if shared && can_undo {
        // i18n: {0} is the fan, shared preset, PID or curve and point numbers. Keep previous as written.
        trf(
            "Check every listed fan now. To review undo, repeat the command with {0} previous and no confirmation flags.",
            &[&numbers],
        )
    } else if shared {
        tr("Check every listed fan now. The service could not verify a previous value to restore.")
    } else if can_undo {
        // i18n: {0} is the fan, preset, PID or curve and point numbers. Keep previous as written.
        trf(
            "Check the fan now. To review undo, repeat the command with {0} previous and no confirmation flags.",
            &[&numbers],
        )
    } else {
        tr("Check the fan now. The service could not verify a previous value to restore.")
    };
    print(&format!("{done}\n{hint}\n"))
}

fn preset_action(preset: u16, old: u16, hundredths: u16, undo: bool) -> String {
    let values: &[&dyn std::fmt::Display] = &[&preset, &power(old), &power(hundredths)];
    if undo {
        trf("Restore preset {0}: {1} → {2}", values)
    } else {
        trf("Preset {0}: {1} → {2}", values)
    }
}

fn fan_numbers(outputs: &[bool]) -> Vec<u8> {
    outputs
        .iter()
        .enumerate()
        .filter_map(|(i, &used)| used.then_some((i + 1) as u8))
        .collect()
}

pub(super) fn shared_preset(
    serial: &str,
    preset: u16,
    value: &str,
    apply: Option<&str>,
    confirm_fans: bool,
) -> CommandResult {
    let undo = value == "previous";
    let wanted = (!undo).then(|| parse_preset(value)).transpose()?;
    let mut review = Review::read(serial, AQUAERO_SHARED_PRESET_SINCE)?;
    let state = &review.state;
    let outputs = state.shared_preset_outputs(preset)?;
    let hundredths =
        match wanted {
            Some(value) => value,
            None => state
                .previous_shared_preset
                .filter(|c| c.preset == preset && c.outputs == outputs)
                .ok_or(
                    "no previous value for this shared preset matches the current aquaero settings",
                )?
                .hundredths,
        };
    let change = SharedPresetChange {
        outputs,
        preset,
        hundredths,
    };
    state.check_shared_preset_change(change)?;
    let old = state.controllers.as_ref().ok_or(UNCONFIRMED)?.presets[usize::from(preset - 1)];
    let code = review.code("aquaero shared-preset", change, undo)?;
    let action = preset_action(preset, old, hundredths, undo);
    let risk = tr(
        "Untested on hardware. Changing this preset affects all listed fans at once. They can stop even above 0 %. Confirm that only these fans use the preset, no pump or other load, and the new value is safe for every fan.",
    );
    let fans = fan_numbers(&outputs);
    if !review.confirm(&fans, &action, &risk, &code, apply)? {
        return Ok(());
    }
    let edit = SharedPresetEdit {
        review: 1,
        change,
        fans_only: confirm_fans,
    };
    review.state.check_shared_preset(edit)?;
    let inverse = review.state.apply_shared_preset(change)?;
    let answer = review.write(Edit::SharedPreset(edit))?;
    done(preset, answer.previous_shared_preset == Some(inverse), true)
}

fn destination(preset: &str) -> Result<Option<u16>, &'static str> {
    if preset == "previous" {
        return Ok(None);
    }
    preset
        .parse::<u16>()
        .ok()
        .filter(|n| (1..=32).contains(n))
        .map(Some)
        .ok_or("choose a preset from 1 to 32 or previous")
}

fn group(outputs: &[bool]) -> String {
    let fans = fan_numbers(outputs);
    if fans.is_empty() {
        return tr("No fans");
    }
    fans.iter()
        .map(|number| trf("Fan {0}", &[number]))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn assign_shared_preset(
    serial: &str,
    output: u8,
    preset: &str,
    apply: Option<&str>,
    confirm_fans: bool,
) -> CommandResult {
    let wanted = destination(preset)?;
    let undo = wanted.is_none();
    let mut review = Review::read(serial, AQUAERO_SHARED_ASSIGNMENT_SINCE)?;
    let state = &review.state;
    let change = match wanted {
        Some(to) => state.shared_assignment(output, to)?,
        None => {
            let previous = state.previous_shared_assignment.filter(|c| c.output == output)
                .ok_or("no previous shared assignment for this fan matches the current aquaero settings")?;
            state.check_shared_assignment_change(previous)?;
            previous
        }
    };
    let bank = state.controllers.as_ref().ok_or(UNCONFIRMED)?;
    let reverse = change.inverse();
    let args: &[&dyn std::fmt::Display] = &[&output, &change.from, &change.to];
    let mut action = if undo {
        trf("Restore fan {0} from preset {1} to preset {2}.", args)
    } else {
        trf("Move fan {0} from preset {1} to preset {2}.", args)
    };
    for (number, before, after) in [
        (change.from, change.from_outputs, reverse.to_outputs),
        (change.to, change.to_outputs, reverse.from_outputs),
    ] {
        let value = power(bank.presets[usize::from(number - 1)]);
        let line = trf(
            "Preset {0} ({1})    {2} → {3}",
            &[&number, &value, &group(&before), &group(&after)],
        );
        write!(action, "\n{line}")?;
    }
    let risk = tr(
        "Both powers stay the same. Future preset changes affect every fan in that group. Untested on hardware. Even above 0 %, a fan can stall. Check that only the listed fans use either preset and both powers are safe for the move and its undo. Never include a pump or relay.",
    );
    let code = review.code("aquaero assign-shared-preset", change, undo)?;
    if !review.confirm(
        &fan_numbers(&change.outputs()),
        &action,
        &risk,
        &code,
        apply,
    )? {
        return Ok(());
    }
    let edit = SharedAssignmentEdit {
        review: 1,
        change,
        fans_only: confirm_fans,
    };
    let inverse = review.state.apply_shared_assignment(edit)?;
    let answer = review.write(Edit::SharedAssignment(edit))?;
    done(
        output,
        answer.previous_shared_assignment == Some(inverse),
        true,
    )
}

pub(super) fn assign_preset(
    serial: &str,
    output: u8,
    preset: &str,
    apply: Option<&str>,
    confirm_fan: bool,
) -> CommandResult {
    let wanted = destination(preset)?;
    let undo = wanted.is_none();
    let mut review = Review::read(serial, AQUAERO_ASSIGNMENT_SINCE)?;
    let state = &review.state;
    let from = state.assignment_source(output)?;
    let change = match wanted {
        Some(to) => AssignmentChange { output, from, to },
        None => state
            .previous_assignment
            .filter(|c| c.output == output && c.from == from)
            .ok_or("no previous assignment for this fan matches the current aquaero settings")?,
    };
    state.check_assignment_change(change)?;
    let bank = state.controllers.as_ref().ok_or(UNCONFIRMED)?;
    let value = |n: u16| power(bank.presets[usize::from(n - 1)]);
    let args: &[&dyn std::fmt::Display] = &[&from, &value(from), &change.to, &value(change.to)];
    let action = if undo {
        trf(
            "Restore assignment to the previous preset. Preset {0} ({1}) → preset {2} ({3})",
            args,
        )
    } else {
        trf("Preset {0} ({1}) → preset {2} ({3})", args)
    };
    let hold = Review::hold(state.outputs[usize::from(output - 1)].flags);
    let risk = tr(
        "Untested on hardware. The fan can stop even above 0 %. Confirm this output drives only a fan, neither preset serves another load and the new power is safe for this fan. Never use this for a pump or relay.",
    );
    let code = review.code("aquaero assign-preset", change, undo)?;
    if !review.confirm(&[output], &format!("{hold}\n{action}"), &risk, &code, apply)? {
        return Ok(());
    }
    let edit = AssignmentEdit {
        review: 1,
        change,
        fan_only: confirm_fan,
    };
    let inverse = review.state.apply_assignment(edit)?;
    let answer = review.write(Edit::Assignment(edit))?;
    done(output, answer.previous_assignment == Some(inverse), false)
}

pub(super) fn preset(
    serial: &str,
    preset: u16,
    value: &str,
    apply: Option<&str>,
    confirm_fan: bool,
) -> CommandResult {
    let undo = value == "previous";
    let wanted = (!undo).then(|| parse_preset(value)).transpose()?;
    let mut review = Review::read(serial, AQUAERO_PRESET_SINCE)?;
    let state = &review.state;
    let output = state.preset_output(preset)?;
    let hundredths = match wanted {
        Some(value) => value,
        None => {
            state
                .previous_preset
                .filter(|c| c.preset == preset && c.output == output)
                .ok_or("no previous value for this preset matches the current aquaero settings")?
                .hundredths
        }
    };
    let change = PresetChange {
        output,
        preset,
        hundredths,
    };
    state.check_preset_change(change)?;
    let index = usize::from(output - 1);
    let fan = state.outputs[index];
    let Control::Preset {
        hundredths: old, ..
    } = fan.control
    else {
        return Err(SettingsError::PresetAssignment.into());
    };
    let code = review.code("aquaero preset", change, undo)?;
    let action = preset_action(preset, old, hundredths, undo);
    let risk = tr(
        "Untested on hardware. The fan can stop even above 0 %. Confirm this preset controls only this fan, no pump, and the new value is safe.",
    );
    if !review.confirm(&[output], &action, &risk, &code, apply)? {
        return Ok(());
    }
    let edit = PresetEdit {
        review: 1,
        change,
        fan_only: confirm_fan,
    };
    let state = &mut review.state;
    state.check_preset(edit)?;
    state.outputs[index].control = Control::Preset {
        number: preset,
        hundredths,
    };
    let bank = state.controllers.as_mut().ok_or(UNCONFIRMED)?;
    bank.presets[usize::from(preset - 1)] = hundredths;
    let inverse = PresetChange {
        hundredths: old,
        ..change
    };
    let answer = review.write(Edit::Preset(edit))?;
    done(preset, answer.previous_preset == Some(inverse), false)
}

fn target_action(pid: u16, old: i16, hundredths: i16, undo: bool) -> String {
    let values: &[&dyn std::fmt::Display] = &[&pid, &degrees(old), &degrees(hundredths)];
    if undo {
        trf("Restore PID {0} target: {1} → {2}", values)
    } else {
        trf("PID {0} target: {1} → {2}", values)
    }
}

pub(super) fn shared_target(
    serial: &str,
    pid: u16,
    value: &str,
    apply: Option<&str>,
    confirm_fans: bool,
) -> CommandResult {
    let undo = value == "previous";
    let wanted = (!undo).then(|| parse_target(value, false)).transpose()?;
    let mut review = Review::read(serial, AQUAERO_SHARED_TARGET_SINCE)?;
    let state = &review.state;
    let outputs = state.shared_target_outputs(pid)?;
    let hundredths = match wanted {
        Some(value) => value,
        None => state.previous_shared_target
            .filter(|c| c.pid == pid && c.outputs == outputs)
            .ok_or_else(|| tr("no previous target for this PID controller matches the current aquaero settings"))?
            .hundredths,
    };
    let change = SharedTargetChange {
        outputs,
        pid,
        hundredths,
    };
    state.check_shared_target_change(change)?;
    let current = state.controllers.as_ref().ok_or(UNCONFIRMED)?.targets[usize::from(pid - 1)];
    let input = review.reading(current.source)?;
    let action = target_action(pid, current.target.ok_or(UNCONFIRMED)?, hundredths, undo);
    let risk = tr(
        "Untested on hardware. A higher target can slow or stop all listed fans. Confirm this PID controller drives only these fans, no pump or other load, and the target is safe for every fan.",
    );
    let code = review.code("aquaero shared-target", change, undo)?;
    let fans = fan_numbers(&outputs);
    if !review.confirm(&fans, &format!("{input}\n{action}"), &risk, &code, apply)? {
        return Ok(());
    }
    let edit = SharedTargetEdit {
        review: 1,
        change,
        fans_only: confirm_fans,
    };
    let inverse = review.state.apply_shared_target(edit)?;
    let answer = review.write(Edit::SharedTarget(edit))?;
    if let Err(missing) = answer.check_input(current.source) {
        print(&format!("{missing}\n"))?;
    }
    done(pid, answer.previous_shared_target == Some(inverse), true)
}

pub(super) fn target(
    serial: &str,
    pid: u16,
    value: &str,
    apply: Option<&str>,
    confirm_fan: bool,
) -> CommandResult {
    let undo = value == "previous";
    let wanted = (!undo).then(|| parse_target(value, false)).transpose()?;
    let mut review = Review::read(serial, AQUAERO_TARGET_SINCE)?;
    let state = &review.state;
    let output = state.target_output(pid)?;
    let hundredths = match wanted {
        Some(value) => value,
        None => state.previous_target
            .filter(|c| c.pid == pid && c.output == output)
            .ok_or_else(|| tr("no previous target for this PID controller matches the current aquaero settings"))?
            .hundredths,
    };
    let change = TargetChange {
        output,
        pid,
        hundredths,
    };
    state.check_target_change(change)?;
    let fan = state.outputs[usize::from(output - 1)];
    let Control::Pid {
        source,
        target: Some(old),
        ..
    } = fan.control
    else {
        return Err(SettingsError::TargetAssignment.into());
    };
    let input = review.input(output, source)?;
    let action = target_action(pid, old, hundredths, undo);
    let risk = tr(
        "Untested on hardware. A higher target can slow or stop the fan. Confirm this PID controller drives only this fan, no pump or other load, and the target is safe.",
    );
    let code = review.code("aquaero target", change, undo)?;
    if !review.confirm(
        &[output],
        &format!("{input}\n{action}"),
        &risk,
        &code,
        apply,
    )? {
        return Ok(());
    }
    let edit = TargetEdit {
        review: 1,
        change,
        fan_only: confirm_fan,
    };
    let inverse = review.state.apply_target(edit)?;
    let answer = review.write(Edit::Target(edit))?;
    done(pid, answer.previous_target == Some(inverse), false)
}

fn point_value(field: PointField, value: &str, undo: bool) -> Result<Option<u16>, String> {
    (!undo)
        .then(|| match field {
            PointField::Output => parse_preset(value),
            PointField::Temperature => parse_point_temperature(value, false),
        })
        .transpose()
}

fn no_previous_point(field: PointField) -> String {
    match field {
        PointField::Output => {
            tr("no previous power for this curve point matches the current aquaero settings")
        }
        PointField::Temperature => {
            tr("no previous temperature for this curve point matches the current aquaero settings")
        }
    }
}

fn point_action(
    field: PointField,
    undo: bool,
    selected: &Curve,
    curve: u16,
    point: u16,
    hundredths: u16,
    input: String,
) -> Result<String, Box<dyn Error>> {
    let name = match (field, undo) {
        (PointField::Output, true) => trf("Restore power on curve {0}", &[&curve]),
        (PointField::Output, false) => trf("Curve {0} power", &[&curve]),
        (PointField::Temperature, true) => trf("Restore temperature on curve {0}", &[&curve]),
        (PointField::Temperature, false) => trf("Curve {0} temperature", &[&curve]),
    };
    let start = degrees(selected.start.ok_or(SettingsError::CurveTemperatures)?);
    let start = trf("Start {0}", &[&start]);
    let mut action = format!("{input}\n{name}  {start}");
    for n in point.max(2) - 1..=(point + 1).min(16) {
        let row = selected.points[usize::from(n - 1)];
        let label = trf("Point {0}", &[&n]);
        let temperature = degrees(row.temperature.ok_or(SettingsError::CurveTemperatures)?);
        let old = power(row.power);
        write!(action, "\n  {label:<9}  {temperature:>10}")?;
        if n == point && field == PointField::Temperature {
            write!(action, " → {}", degrees(hundredths))?;
        }
        write!(action, "  {old:>8}")?;
        if n == point && field == PointField::Output {
            write!(action, " → {}", power(hundredths))?;
        }
    }
    if point == 16 {
        write!(
            action,
            "\n{}",
            tr("Raising this temperature can delay 100 % curve output.")
        )?;
    }
    if point == 1 {
        write!(
            action,
            "\n{}",
            tr(
                "Below Start, the curve may hold point 1's output. Lowering it can reduce cooling at every temperature below Start."
            )
        )?;
    }
    Ok(action)
}

pub(super) fn shared_point<const FIRST: i64, const LAST: i64>(
    CurvePoint {
        serial,
        curve,
        point,
    }: CurvePoint<FIRST, LAST>,
    field: PointField,
    value: &str,
    apply: Option<&str>,
    confirm_fans: bool,
) -> CommandResult {
    let undo = value == "previous";
    let operation = match field {
        PointField::Output => "aquaero shared-point",
        PointField::Temperature => "aquaero shared-point-temperature",
    };
    let wanted = point_value(field, value, undo)?;
    let since = match (field, point) {
        (PointField::Temperature, 16) => AQUAERO_LAST_TEMPERATURE_SINCE,
        (PointField::Output, 1) => AQUAERO_FIRST_POINT_SINCE,
        _ => AQUAERO_SHARED_POINT_SINCE,
    };
    let mut review = Review::read(&serial, since)?;
    let state = &review.state;
    let outputs = state.shared_curve_outputs(curve)?;
    let hundredths = match wanted {
        Some(value) => value,
        None => {
            state
                .shared_previous_for(field)
                .filter(|c| c.curve == curve && c.point == point && c.outputs == outputs)
                .ok_or_else(|| no_previous_point(field))?
                .hundredths
        }
    };
    let change = SharedPointChange {
        outputs,
        curve,
        point,
        hundredths,
    };
    state.check_shared_point_change(field, change)?;
    let selected = &state.controllers.as_ref().ok_or(UNCONFIRMED)?.curves[usize::from(curve - 1)];
    let source = selected.source;
    let input = review.reading(source)?;
    let action = point_action(field, undo, selected, curve, point, hundredths, input)?;
    let risk = match field {
        PointField::Output => tr(
            "Untested on hardware. Any listed fan can stop even above 0 %. Confirm this curve controls only these fans, no pump or other load, and the new power is safe for every fan.",
        ),
        PointField::Temperature => tr(
            "Untested on hardware. Raising the temperature can reduce cooling on every listed fan. Confirm this curve controls only these fans, no pump or other load, and the new temperature is safe for every fan.",
        ),
    };
    let code = review.code(operation, change, undo)?;
    if !review.confirm(&fan_numbers(&outputs), &action, &risk, &code, apply)? {
        return Ok(());
    }
    let edit = SharedPointEdit {
        review: 1,
        change,
        fans_only: confirm_fans,
    };
    let inverse = review.state.apply_shared_point(field, edit)?;
    let answer = review.write(Edit::SharedPoint(field, edit))?;
    if let Err(missing) = answer.check_input(source) {
        print(&format!("{missing}\n"))?;
    }
    done(
        format!("{curve} {point}"),
        answer.shared_previous_for(field) == Some(inverse),
        true,
    )
}

pub(super) fn point<const FIRST: i64, const LAST: i64>(
    CurvePoint {
        serial,
        curve,
        point,
    }: CurvePoint<FIRST, LAST>,
    field: PointField,
    value: &str,
    apply: Option<&str>,
    confirm_fan: bool,
) -> CommandResult {
    let undo = value == "previous";
    let (since, operation) = match field {
        PointField::Output if point == 1 => (AQUAERO_FIRST_POINT_SINCE, "aquaero point"),
        PointField::Output => (AQUAERO_POINT_SINCE, "aquaero point"),
        PointField::Temperature if point == 16 => {
            (AQUAERO_LAST_TEMPERATURE_SINCE, "aquaero point-temperature")
        }
        PointField::Temperature => (AQUAERO_POINT_TEMPERATURE_SINCE, "aquaero point-temperature"),
    };
    let wanted = point_value(field, value, undo)?;
    let mut review = Review::read(&serial, since)?;
    let state = &review.state;
    let output = state.curve_output(curve)?;
    let hundredths = match wanted {
        Some(value) => value,
        None => {
            state
                .previous_for(field)
                .filter(|c| c.curve == curve && c.point == point && c.output == output)
                .ok_or_else(|| no_previous_point(field))?
                .hundredths
        }
    };
    let change = PointChange {
        output,
        curve,
        point,
        hundredths,
    };
    match field {
        PointField::Output => state.check_point_change(change)?,
        PointField::Temperature => state.check_point_temperature_change(change)?,
    }
    let bank = state
        .controllers
        .as_ref()
        .ok_or(SettingsError::UnknownAssignment)?;
    let selected = &bank.curves[usize::from(curve - 1)];
    let input = review.input(output, selected.source)?;
    let action = point_action(field, undo, selected, curve, point, hundredths, input)?;
    let risk = match field {
        PointField::Output => tr(
            "Untested on hardware. The fan can stop even above 0 %. Confirm this curve controls only this fan, no pump or other load, and the new power is safe.",
        ),
        PointField::Temperature => tr(
            "Untested on hardware. Raising the temperature can reduce cooling even with the same power at this point. Confirm this curve controls only this fan, no pump or other load, and the new temperature is safe.",
        ),
    };
    let code = review.code(operation, change, undo)?;
    if !review.confirm(&[output], &action, &risk, &code, apply)? {
        return Ok(());
    }
    let edit = PointEdit {
        review: 1,
        change,
        fan_only: confirm_fan,
    };
    let inverse = match field {
        PointField::Output => review.state.apply_point(edit)?,
        PointField::Temperature => review.state.apply_point_temperature(edit)?,
    };
    let answer = review.write(Edit::Point(field, edit))?;
    done(
        format!("{curve} {point}"),
        answer.previous_for(field) == Some(inverse),
        false,
    )
}
