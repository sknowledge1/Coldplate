use coldplate_ipc::aquaero::{Control, Mode, Names, Output, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{
    CONTROLLER_NONE, CONTROLLER_PID, FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, Setting,
    Settings,
};

use super::controllers::Choices;
use super::{control_info, controller_name, controls, percent, row, slot_names};
use crate::{AquaeroChoices, AquaeroFanSetup, AquaeroRow};

/// The last code of a controller that can drive a fan.
const LAST_CONTROLLER: u16 = 0x7E;

pub(super) fn mode_name(mode: Mode) -> String {
    match mode {
        Mode::Power => tr("Power (DC)"),
        Mode::Speed => tr("Speed (DC)"),
        Mode::Pwm => "PWM".to_owned(),
        Mode::Unknown(byte) => trf("Unknown ({0})", &[&format!("{byte:#04x}")]),
    }
}

pub(super) fn output_row(name: String, output: Output) -> AquaeroRow {
    let mut mode = mode_name(output.mode);
    let other = output.flags & !(FLAG_HOLD_MINIMUM_POWER | FLAG_FUSE | FLAG_START_BOOST);
    if other != 0 {
        mode = trf("{0}, other flags {1}", &[&mode, &format!("{other:#04x}")]);
    }
    let power = trf(
        "{0} to {1}",
        &[&percent(output.min_power), &percent(output.max_power)],
    );
    let speed = trf("{0} to {1} rpm", &[&output.min_rpm, &output.max_rpm]);
    let hold = if output.flags & FLAG_HOLD_MINIMUM_POWER != 0 {
        tr("On")
    } else {
        tr("Off")
    };
    let boost = if output.flags & FLAG_START_BOOST != 0 {
        trf(
            "{0} for {1} s",
            &[&percent(output.boost_power), &output.boost_seconds],
        )
    } else {
        tr("Off")
    };
    let fuse = if output.flags & FLAG_FUSE != 0 {
        trf("{0} mA", &[&output.fuse_ma])
    } else {
        tr("Off")
    };
    row(name, [mode, power, speed, hold, boost, fuse])
}

pub(super) fn fan_rows(snapshot: &Snapshot, fahrenheit: bool, names: &Names) -> Vec<AquaeroRow> {
    controls(snapshot)
        .map(|(slot, control)| {
            let others: Vec<u8> = controls(snapshot)
                .filter(|&(n, c)| n != slot && c == control && c != Control::None)
                .map(|(n, _)| n)
                .collect();
            let (_, source, setting) = control_info(control, fahrenheit, names);
            let name = controller_name(snapshot, control, names);
            row(
                names.fan(slot),
                [name, source, setting, slot_names(&others, names)],
            )
        })
        .collect()
}

fn setting(slot: u8, name: &str) -> Option<Setting> {
    format!("fan{slot}.{name}").parse().ok()
}

/// The controllers a fan can follow. One whose sensor has no reading is left out, because the
/// service refuses it.
fn controllers(
    snapshot: &Snapshot,
    settings: &Settings,
    setting: Setting,
    fahrenheit: bool,
    names: &Names,
) -> Option<AquaeroChoices> {
    let model = snapshot.model()?;
    let current = settings.get(setting);
    let mut choices = Choices::new(current);
    let codes = std::iter::once(CONTROLLER_NONE).chain(CONTROLLER_PID..=LAST_CONTROLLER);
    for code in codes {
        let value = i32::from(code);
        if !setting.accepts(model, value) {
            continue;
        }
        let control = if code == CONTROLLER_NONE {
            Control::None
        } else {
            snapshot
                .control_for(code)
                .unwrap_or(Control::Unknown(code))
        };
        if let Control::Pid { source, .. }
        | Control::Curve { source, .. }
        | Control::TwoPoint { source, .. } = control
            && value != current
            && source != u16::MAX
            && snapshot.source_reading(source).is_none()
        {
            continue;
        }
        let (_, source, setting) = control_info(control, fahrenheit, names);
        let detail: Vec<String> = [source, setting]
            .into_iter()
            .filter(|part| part != "—" && control != Control::None)
            .collect();
        let name = controller_name(snapshot, control, names);
        choices.add(value, name, detail.join(", "));
    }
    Some(choices.finish())
}

fn modes(snapshot: &Snapshot, settings: &Settings, setting: Setting) -> Option<AquaeroChoices> {
    let model = snapshot.model()?;
    if !setting.on_model(model) {
        return None;
    }
    let mut choices = Choices::new(settings.get(setting));
    for (value, mode) in [(0, Mode::Power), (1, Mode::Speed), (2, Mode::Pwm)] {
        if setting.accepts(model, value) {
            choices.add(value, mode_name(mode), String::new());
        }
    }
    Some(choices.finish())
}

/// What can be chosen for each fan. A fan whose settings nobody recorded has no choices.
pub(super) fn setups(
    snapshot: &Snapshot,
    settings: &Settings,
    fahrenheit: bool,
    names: &Names,
) -> Vec<AquaeroFanSetup> {
    controls(snapshot)
        .map(|(slot, _)| AquaeroFanSetup {
            controller: setting(slot, "source")
                .and_then(|at| controllers(snapshot, settings, at, fahrenheit, names))
                .unwrap_or_default(),
            mode: setting(slot, "control")
                .and_then(|at| modes(snapshot, settings, at))
                .unwrap_or_default(),
        })
        .collect()
}
