use coldplate_ipc::aquaero::{
    PointChange, PointField, PresetChange, SharedPointChange, SharedPresetChange,
    SharedTargetChange, Snapshot, TargetChange, parse_preset, parse_target,
};

use super::{point_supported, uses_fahrenheit};
use crate::App;

pub(super) fn check_point(
    snapshot: &Snapshot,
    field: PointField,
    change: PointChange,
) -> Result<(), String> {
    match field {
        PointField::Output => snapshot.check_point_change(change),
        PointField::Temperature => snapshot.check_point_temperature_change(change),
    }
}

pub(super) fn undo_point(
    snapshot: &Snapshot,
    curve: u16,
    field: PointField,
    app: &App,
) -> Option<PointChange> {
    snapshot
        .previous_for(field)
        .filter(|c| point_supported(app, field, c.point))
        .filter(|c| c.curve == curve && check_point(snapshot, field, *c).is_ok())
}

pub(super) fn undo_shared_point(
    snapshot: &Snapshot,
    curve: u16,
    field: PointField,
    app: &App,
) -> Option<SharedPointChange> {
    snapshot
        .shared_previous_for(field)
        .filter(|c| point_supported(app, field, c.point))
        .filter(|c| c.curve == curve && snapshot.check_shared_point_change(field, *c).is_ok())
}

pub(super) fn undo_target(snapshot: &Snapshot) -> Option<TargetChange> {
    snapshot
        .previous_target
        .filter(|change| snapshot.check_target_change(*change).is_ok())
}

pub(super) fn undo_shared_target(snapshot: &Snapshot) -> Option<SharedTargetChange> {
    snapshot
        .previous_shared_target
        .filter(|change| snapshot.check_shared_target_change(*change).is_ok())
}

pub(super) fn target_fahrenheit(snapshot: &Snapshot, pid: u16, fahrenheit: bool) -> bool {
    snapshot
        .controllers
        .as_ref()
        .and_then(|bank| bank.targets.get(usize::from(pid).checked_sub(1)?))
        .is_some_and(|t| uses_fahrenheit(t.source, fahrenheit))
}

pub(super) fn shared_target_change(
    snapshot: &Snapshot,
    pid: u16,
    value: &str,
    fahrenheit: bool,
) -> Result<SharedTargetChange, String> {
    let (outputs, aquabus) = snapshot.shared_target_group(pid)?;
    let change = SharedTargetChange {
        outputs,
        aquabus,
        pid,
        hundredths: parse_target(value, target_fahrenheit(snapshot, pid, fahrenheit))?,
    };
    snapshot.check_shared_target_change(change)?;
    Ok(change)
}

pub(super) fn target_change(
    snapshot: &Snapshot,
    pid: u16,
    value: &str,
    fahrenheit: bool,
) -> Result<TargetChange, String> {
    let change = TargetChange {
        output: snapshot.target_output(pid)?,
        pid,
        hundredths: parse_target(value, target_fahrenheit(snapshot, pid, fahrenheit))?,
    };
    snapshot.check_target_change(change)?;
    Ok(change)
}

pub(super) fn undo_preset(snapshot: &Snapshot) -> Option<PresetChange> {
    snapshot
        .previous_preset
        .filter(|change| snapshot.check_preset_change(*change).is_ok())
}

pub(super) fn undo_shared_preset(snapshot: &Snapshot) -> Option<SharedPresetChange> {
    snapshot
        .previous_shared_preset
        .filter(|change| snapshot.check_shared_preset_change(*change).is_ok())
}

pub(super) fn shared_preset_change(
    snapshot: &Snapshot,
    preset: u16,
    value: &str,
) -> Result<SharedPresetChange, String> {
    let (outputs, aquabus) = snapshot.shared_preset_group(preset)?;
    let change = SharedPresetChange {
        outputs,
        aquabus,
        preset,
        hundredths: parse_preset(value)?,
    };
    snapshot.check_shared_preset_change(change)?;
    Ok(change)
}

pub(super) fn preset_change(
    snapshot: &Snapshot,
    preset: u16,
    value: &str,
) -> Result<PresetChange, String> {
    let change = PresetChange {
        output: snapshot.preset_output(preset)?,
        preset,
        hundredths: parse_preset(value)?,
    };
    snapshot.check_preset_change(change)?;
    Ok(change)
}
