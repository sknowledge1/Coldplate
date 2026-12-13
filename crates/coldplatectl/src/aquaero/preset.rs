use std::error::Error;
use std::fmt::Write as _;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coldplate_i18n::{tr, trf};
use coldplate_ipc::aquaero::{Control, Mode, PresetChange, PresetEdit, Snapshot, parse_preset};
use coldplate_ipc::{
    AQUAERO_PRESET_SINCE, AquaeroStatus, Event, HostSensorInfo, Request, Sample, short_hash,
    values, write_message,
};
use coldplate_proto::aquaero::{Model, SETTINGS_REPORT_LEN, SettingsError, USB_PRODUCT_ID};
use coldplate_proto::versions;

use crate::{CommandResult, SERVICE_TIMEOUT, firmware_note, print, refusal, through};

const UNCONFIRMED: &str =
    "aquaero preset change unconfirmed. Check cooling and read the settings again";

#[derive(Default)]
struct Live {
    status: Option<AquaeroStatus>,
    sensors: Vec<HostSensorInfo>,
    sample: Option<Sample>,
}

impl Live {
    fn readings(&self, status: AquaeroStatus, output: u8) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        let Some(sample) = self.sample.as_ref().filter(|sample| {
            self.status == Some(status)
                && now.is_some_and(|t| t.as_secs().abs_diff(sample.time) <= 10)
        }) else {
            return tr("No recent fan readings.");
        };
        let prefix = format!("aquaero/fan{output}/");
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

fn request(
    service: &mut through::Socket,
    serial: &str,
    edit: Option<PresetEdit>,
    live: &mut Live,
) -> Result<Snapshot, Box<dyn Error>> {
    let serial = serial.to_owned();
    let query = if edit.is_some() { 2 } else { 1 };
    let request = match edit {
        Some(edit) => Request::SetAquaeroPreset {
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
            } if target == serial && q == query => return result.map_err(|e| refusal(&e)),
            Event::Failed { message } => return Err(refusal(&message)),
            Event::HostSensors { sensors } => {
                live.sensors = sensors;
                live.sample = None;
            }
            Event::Devices { devices } => {
                live.status = devices
                    .iter()
                    .find(|d| d.product == USB_PRODUCT_ID && d.serial == serial)
                    .and_then(|d| d.aquaero);
                live.sample = None;
            }
            Event::History { mut samples } => live.sample = samples.pop(),
            Event::Sample(sample) => live.sample = Some(sample),
            _ => {}
        }
    }
}

pub(super) fn run(
    serial: &str,
    preset: u16,
    value: &str,
    apply: Option<&str>,
    confirm_fan: bool,
) -> CommandResult {
    if serial.trim().is_empty() {
        return Err("choose an aquaero with --serial NUMBER".into());
    }
    let undo = value == "previous";
    let wanted = (!undo).then(|| parse_preset(value)).transpose()?;
    let mut service = through::needed()?;
    write_message(&mut service.writer, &Request::Subscribe)?;
    let until = Instant::now() + SERVICE_TIMEOUT;
    loop {
        match service.next(until)? {
            Event::Hello { protocol, .. } if protocol < AQUAERO_PRESET_SINCE => {
                return Err("update the Coldplate service to change aquaero presets".into());
            }
            Event::Hello { .. } => break,
            Event::Failed { message } => return Err(refusal(&message)),
            _ => {}
        }
    }
    let mut live = Live::default();
    let mut state = request(&mut service, serial, None, &mut live)?;
    let output = state.preset_output(preset)?;
    state.revision.ok_or("missing aquaero settings revision")?;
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
    let fingerprint = serde_json::to_string(&("aquaero preset", serial, &state, change, undo))?;
    let code = format!("{:08x}", short_hash(&fingerprint));
    let model = Model::from_hardware(state.status.hardware).ok_or("unknown aquaero model")?;
    let firmware = state.status.firmware;
    let unit = trf(
        "{0}, serial {1}, firmware {2}",
        &[&model.name(), &serial, &firmware],
    );
    let mut text = format!("{unit}{}\n", firmware_note(&versions::AQUAERO, firmware));
    let power = |raw: u16| format!("{:.2} %", f64::from(raw) / 100.0);
    let mode = if fan.mode == Mode::Pwm { "PWM" } else { "DC" };
    let limits = trf(
        "Fan {0} ({1}), power limits {2} to {3}",
        &[&output, &mode, &power(fan.min_power), &power(fan.max_power)],
    );
    writeln!(text, "{limits}")?;
    writeln!(text, "{}", live.readings(state.status, output))?;
    let values: &[&dyn std::fmt::Display] = &[&preset, &power(old), &power(hundredths)];
    let action = if undo {
        trf("Restore preset {0}: {1} → {2}", values)
    } else {
        trf("Preset {0}: {1} → {2}", values)
    };
    writeln!(text, "{action}")?;
    let risk = tr(
        "Untested on hardware. The fan can stop even above 0 %. Confirm this preset controls only this fan, no pump, and the new value is safe.",
    );
    let check = tr(
        "The service checks every settings byte after writing. It sends no save command. Fan response and persistence after power loss are unknown.",
    );
    writeln!(text, "{risk}\n{check}")?;
    let Some(apply) = apply else {
        // i18n: {0} is a review code. Keep --apply and --confirm-fan as written.
        let hint = trf(
            "Nothing written. To apply, repeat the command with --apply {0} --confirm-fan.",
            &[&code],
        );
        return print(&format!("{text}{hint}\n"));
    };
    if apply != code {
        return Err("the aquaero preview code does not match. Review the change again without --apply and --confirm-fan".into());
    }
    let edit = PresetEdit {
        review: 1,
        change,
        fan_only: confirm_fan,
    };
    state.check_preset(edit)?;
    print(&text)?;
    let answer = request(&mut service, serial, Some(edit), &mut live)?;
    state.outputs[index].control = Control::Preset {
        number: preset,
        hundredths,
    };
    let bank = state.controllers.as_mut().ok_or(UNCONFIRMED)?;
    bank.presets[usize::from(preset - 1)] = hundredths;
    if state.status != answer.status
        || state.outputs != answer.outputs
        || state.controllers != answer.controllers
    {
        return Err(UNCONFIRMED.into());
    }
    let done = trf(
        "All {0} settings bytes matched on read-back. No save sent.",
        &[&SETTINGS_REPORT_LEN],
    );
    let inverse = PresetChange {
        hundredths: old,
        ..change
    };
    let hint = if answer.previous_preset == Some(inverse) {
        // i18n: {0} is the preset number. Keep previous as written.
        trf(
            "Check the fan now. To review undo, repeat the command with {0} previous and no confirmation flags.",
            &[&preset],
        )
    } else {
        tr("Check the fan now. The service could not verify a previous preset to restore.")
    };
    print(&format!("{done}\n{hint}\n"))
}
