use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

pub(super) use coldplate_device::aquaero::change_unconfirmed as uncertain;
use coldplate_device::aquaero::{Aquaero, FanChange};
use coldplate_ipc::Request;
use coldplate_ipc::aquaero::{
    AssignmentChange, ControllerChange, ModeChange, PointChange, PointField, PresetChange,
    SharedAssignmentChange, SharedPointChange, SharedPresetChange, SharedTargetChange, Snapshot,
    SoftwareChange, SourceChange, StartChange, TargetChange,
};
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::{
    Controller, FAN_COUNT, Group, OUTPUT_COUNT, OutputMode, SETTINGS_REPORT_LEN, Settings, Status,
};

pub(super) fn folder(root: &Path, serial: &str, status: Status) -> PathBuf {
    root.join(format!(
        "aquaero-{}-{}-{}",
        crate::readings::serial_id(serial),
        status.hardware,
        status.firmware
    ))
}

fn load(path: &Path, length: usize) -> io::Result<Vec<u8>> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() || info.len() != length as u64 || info.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::read(path)
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_added_extension("tmp");
    if let Err(error) = fs::remove_file(&temporary)
        && error.kind() != io::ErrorKind::NotFound
    {
        return Err(error);
    }
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(temporary, path)?;
    if load(path, bytes.len())? != bytes {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub(super) fn checked(request: &Request, snapshot: &Snapshot) -> Result<FanChange, String> {
    match request {
        Request::SetAquaeroSharedAssignment { edit, .. } => {
            snapshot.check_shared_assignment(*edit)?;
            let change = edit.change;
            Ok(FanChange::SharedAssignment {
                index: usize::from(change.output - 1),
                from: change.from,
                to: change.to,
                from_outputs: change.from_outputs,
                to_outputs: change.to_outputs,
            })
        }
        Request::SetAquaeroAssignment { edit, .. } => {
            snapshot.check_assignment(*edit)?;
            Ok(FanChange::Assignment {
                index: usize::from(edit.change.output - 1),
                from: edit.change.from,
                to: edit.change.to,
            })
        }
        Request::SetAquaeroController { edit, .. } => {
            snapshot.check_controller(*edit)?;
            Ok(FanChange::Controller {
                index: usize::from(edit.change.output - 1),
                from: edit.change.from,
                to: edit.change.to,
            })
        }
        Request::SetAquaeroMode { edit, .. } => {
            snapshot.check_mode(*edit)?;
            Ok(FanChange::Mode {
                index: usize::from(edit.change.output - 1),
                mode: if edit.change.pwm {
                    OutputMode::Pwm
                } else {
                    OutputMode::Dc
                },
            })
        }
        Request::SetAquaeroSharedPreset { edit, .. } => {
            snapshot.check_shared_preset(*edit)?;
            Ok(FanChange::SharedPreset {
                outputs: edit.change.outputs,
                aquabus: edit.change.aquabus,
                preset: edit.change.preset,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroPreset { edit, .. } => {
            snapshot.check_preset(*edit)?;
            Ok(FanChange::Preset {
                index: usize::from(edit.change.output - 1),
                preset: edit.change.preset,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroSharedTarget { edit, .. } => {
            snapshot.check_shared_target(*edit)?;
            Ok(FanChange::SharedTarget {
                outputs: edit.change.outputs,
                aquabus: edit.change.aquabus,
                pid: edit.change.pid,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroTarget { edit, .. } => {
            snapshot.check_target(*edit)?;
            Ok(FanChange::Target {
                index: usize::from(edit.change.output - 1),
                pid: edit.change.pid,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroSharedPointTemperature { edit, .. } => {
            snapshot.check_shared_point(PointField::Temperature, *edit)?;
            Ok(FanChange::SharedPointTemperature {
                outputs: edit.change.outputs,
                aquabus: edit.change.aquabus,
                curve: edit.change.curve,
                point: edit.change.point,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroSharedPoint { edit, .. } => {
            snapshot.check_shared_point(PointField::Output, *edit)?;
            Ok(FanChange::SharedPoint {
                outputs: edit.change.outputs,
                aquabus: edit.change.aquabus,
                curve: edit.change.curve,
                point: edit.change.point,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroPointTemperature { edit, .. } => {
            snapshot.check_point_temperature(*edit)?;
            Ok(FanChange::PointTemperature {
                index: usize::from(edit.change.output - 1),
                curve: edit.change.curve,
                point: edit.change.point,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroPoint { edit, .. } => {
            snapshot.check_point(*edit)?;
            Ok(FanChange::Point {
                index: usize::from(edit.change.output - 1),
                curve: edit.change.curve,
                point: edit.change.point,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroSoftware { edit, .. } => {
            snapshot.check_software(*edit)?;
            Ok(FanChange::Software {
                index: usize::from(edit.change.sensor - 1),
                fallback: edit.change.fallback,
                timeout: edit.change.timeout,
            })
        }
        Request::SetAquaeroStart { edit, .. } => {
            snapshot.check_start(*edit)?;
            Ok(FanChange::Start {
                outputs: edit.change.outputs,
                aquabus: edit.change.aquabus,
                curve: edit.change.curve,
                hundredths: edit.change.hundredths,
            })
        }
        Request::SetAquaeroSource { edit, .. } => {
            snapshot.check_source(*edit)?;
            Ok(FanChange::Source {
                outputs: edit.change.outputs,
                aquabus: edit.change.aquabus,
                curve: edit.change.curve,
                from: edit.change.from,
                to: edit.change.to,
            })
        }
        _ => Err(super::changed()),
    }
}

struct History<C> {
    pending: &'static str,
    confirmed: &'static str,
    reverse: fn(&Settings, &Settings, Status) -> Option<C>,
}

const MODES: History<ModeChange> = History {
    pending: "mode.pending",
    confirmed: "mode.bin",
    reverse: reverse_mode,
};
const ASSIGNMENTS: History<AssignmentUndo> = History {
    pending: "assignment.pending",
    confirmed: "assignment.bin",
    reverse: reverse_assignment,
};
const CONTROLLERS: History<ControllerChange> = History {
    pending: "controller.pending",
    confirmed: "controller.bin",
    reverse: reverse_controller,
};
const PRESETS: History<PresetUndo> = History {
    pending: "preset.pending",
    confirmed: "preset.bin",
    reverse: reverse_preset,
};
const TARGETS: History<TargetUndo> = History {
    pending: "target.pending",
    confirmed: "target.bin",
    reverse: reverse_target,
};
const POINTS: History<PointUndo> = History {
    pending: "point.pending",
    confirmed: "point.bin",
    reverse: reverse_point,
};
const SOFTWARE: History<SoftwareChange> = History {
    pending: "software.pending",
    confirmed: "software.bin",
    reverse: reverse_software,
};
const STARTS: History<StartChange> = History {
    pending: "start.pending",
    confirmed: "start.bin",
    reverse: reverse_start,
};
const SOURCES: History<SourceChange> = History {
    pending: "source.pending",
    confirmed: "source.bin",
    reverse: reverse_source,
};

fn reverse_assignment(
    before: &Settings,
    current: &Settings,
    status: Status,
) -> Option<AssignmentUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .outputs
        .iter()
        .zip(&now.outputs)
        .position(|(a, b)| a.controller != b.controller)?;
    let Controller::Preset { number: from, .. } = now.outputs[index].controller else {
        return None;
    };
    let Controller::Preset { number: to, .. } = old.outputs[index].controller else {
        return None;
    };
    let users = |preset| {
        now.outputs.map(
            |fan| matches!(fan.controller, Controller::Preset { number, .. } if number == preset),
        )
    };
    let change = SharedAssignmentChange {
        output: (index + 1) as u8,
        from,
        to,
        from_outputs: users(from),
        to_outputs: users(to),
    };
    let (restored, undo) = if change.outputs().iter().filter(|&&used| used).count() > 1 {
        (
            current
                .with_shared_fan_assignment(
                    model,
                    index,
                    from,
                    to,
                    change.from_outputs,
                    change.to_outputs,
                )
                .ok()?,
            AssignmentUndo::Shared(change),
        )
    } else {
        (
            current.with_fan_assignment(model, index, from, to).ok()?,
            AssignmentUndo::Single(AssignmentChange {
                output: change.output,
                from,
                to,
            }),
        )
    };
    (restored == *before).then_some(undo)
}

fn reverse_controller(
    before: &Settings,
    current: &Settings,
    status: Status,
) -> Option<ControllerChange> {
    let model = status.writable_model().ok()?;
    let index = (0..FAN_COUNT).find(|&i| before.controller_id(i) != current.controller_id(i))?;
    let (from, to) = (current.controller_id(index), before.controller_id(index));
    let restored = current.with_fan_controller(model, index, from, to).ok()?;
    (restored == *before).then_some(ControllerChange {
        output: u8::try_from(index + 1).ok()?,
        from,
        to,
    })
}

fn reverse_mode(before: &Settings, current: &Settings, status: Status) -> Option<ModeChange> {
    let index = (0..OUTPUT_COUNT).find(|&i| before.mode_byte(i) != current.mode_byte(i))?;
    let mode = before.mode(index).ok()?;
    let model = status.writable_model().ok()?;
    if !model.can_pwm(index) || current.with_modes(&[(index, mode)], model).ok()? != *before {
        return None;
    }
    Some(ModeChange {
        output: u8::try_from(index + 1).ok()?,
        pwm: mode == OutputMode::Pwm,
    })
}

fn reverse_point(before: &Settings, current: &Settings, status: Status) -> Option<PointUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let slot = old
        .curves
        .iter()
        .zip(&now.curves)
        .position(|(a, b)| a != b)?;
    let index = old.curves[slot]
        .points
        .iter()
        .zip(&now.curves[slot].points)
        .position(|(a, b)| a != b)?;
    let curve = (slot + 1) as u16;
    let point = (index + 1) as u16;
    let previous = old.curves[slot].points[index];
    let outputs = now
        .outputs
        .map(|o| matches!(o.controller, Controller::Curve {number, ..} if number == curve));
    let (field, hundredths) = if previous.power != now.curves[slot].points[index].power {
        (PointField::Output, previous.power)
    } else {
        (
            PointField::Temperature,
            u16::try_from(previous.temperature?).ok()?,
        )
    };
    let aquabus = now
        .aquabus
        .map(|c| matches!(c, Controller::Curve { number, .. } if number == curve));
    let mut fans = outputs.iter().enumerate().filter(|(_, used)| **used);
    let first = fans.next();
    let (restored, undo) = if first.is_none() || fans.next().is_some() || aquabus.contains(&true) {
        let restore = match field {
            PointField::Output => Settings::with_group_point,
            PointField::Temperature => Settings::with_group_point_temperature,
        };
        let group = Group { outputs, aquabus };
        (
            restore(current, model, group, curve, point, hundredths).ok()?,
            PointUndo::Shared((
                field,
                SharedPointChange {
                    outputs,
                    aquabus,
                    curve,
                    point,
                    hundredths,
                },
            )),
        )
    } else {
        let (fan, _) = first?;
        let restore = match field {
            PointField::Output => Settings::with_fan_point,
            PointField::Temperature => Settings::with_fan_point_temperature,
        };
        (
            restore(current, model, fan, curve, point, hundredths).ok()?,
            PointUndo::Single((
                field,
                PointChange {
                    output: (fan + 1) as u8,
                    curve,
                    point,
                    hundredths,
                },
            )),
        )
    };
    (restored == *before).then_some(undo)
}

fn reverse_software(before: &Settings, current: &Settings, _: Status) -> Option<SoftwareChange> {
    let old = before.controls()?.software;
    let now = current.controls()?.software;
    let index = old.iter().zip(&now).position(|(a, b)| a != b)?;
    let (fallback, timeout) = (old[index].fallback?, old[index].timeout);
    let restored = current
        .with_software_sensor(index, fallback, timeout)
        .ok()?;
    (restored == *before).then_some(SoftwareChange {
        sensor: u8::try_from(index + 1).ok()?,
        fallback,
        timeout,
    })
}

fn reverse_start(before: &Settings, current: &Settings, status: Status) -> Option<StartChange> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .curves
        .iter()
        .zip(&now.curves)
        .position(|(a, b)| a.start != b.start)?;
    let curve = (index + 1) as u16;
    let hundredths = old.curves[index].start?;
    let follows = |c: Controller| matches!(c, Controller::Curve { number, .. } if number == curve);
    let outputs = now.outputs.map(|fan| follows(fan.controller));
    let aquabus = now.aquabus.map(follows);
    let restored = current
        .with_curve_start(model, Group { outputs, aquabus }, curve, hundredths)
        .ok()?;
    (restored == *before).then_some(StartChange {
        outputs,
        aquabus,
        curve,
        hundredths,
    })
}

fn reverse_source(before: &Settings, current: &Settings, status: Status) -> Option<SourceChange> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .curves
        .iter()
        .zip(&now.curves)
        .position(|(a, b)| a.source != b.source)?;
    let curve = (index + 1) as u16;
    let (from, to) = (now.curves[index].source, old.curves[index].source);
    let follows = |c: Controller| matches!(c, Controller::Curve { number, .. } if number == curve);
    let outputs = now.outputs.map(|fan| follows(fan.controller));
    let aquabus = now.aquabus.map(follows);
    let restored = current
        .with_curve_source(model, Group { outputs, aquabus }, curve, from, to)
        .ok()?;
    (restored == *before).then_some(SourceChange {
        outputs,
        aquabus,
        curve,
        from,
        to,
    })
}

#[derive(Debug, PartialEq, Eq)]
enum FanUndo<S, G> {
    Single(S),
    Shared(G),
}

impl<S, G> History<FanUndo<S, G>> {
    fn fan_changes(
        &self,
        dir: &Path,
        current: &Settings,
        status: Status,
    ) -> (Option<S>, Option<G>) {
        match self.previous(dir, current, status) {
            Some(FanUndo::Single(change)) => (Some(change), None),
            Some(FanUndo::Shared(change)) => (None, Some(change)),
            None => (None, None),
        }
    }
}

type PointUndo = FanUndo<(PointField, PointChange), (PointField, SharedPointChange)>;
type TargetUndo = FanUndo<TargetChange, SharedTargetChange>;
type AssignmentUndo = FanUndo<AssignmentChange, SharedAssignmentChange>;
type PresetUndo = FanUndo<PresetChange, SharedPresetChange>;

fn reverse_target(before: &Settings, current: &Settings, status: Status) -> Option<TargetUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .targets
        .iter()
        .zip(&now.targets)
        .position(|(a, b)| a.target != b.target)?;
    let pid = (index + 1) as u16;
    let hundredths = old.targets[index].target?;
    let outputs = now
        .outputs
        .map(|fan| matches!(fan.controller, Controller::Pid { number, .. } if number == pid));
    let aquabus = now
        .aquabus
        .map(|c| matches!(c, Controller::Pid { number, .. } if number == pid));
    let mut fans = outputs.iter().enumerate().filter(|(_, used)| **used);
    let first = fans.next();
    let (restored, undo) = if first.is_none() || fans.next().is_some() || aquabus.contains(&true) {
        (
            current
                .with_group_target(model, Group { outputs, aquabus }, pid, hundredths)
                .ok()?,
            TargetUndo::Shared(SharedTargetChange {
                outputs,
                aquabus,
                pid,
                hundredths,
            }),
        )
    } else {
        let (fan, _) = first?;
        (
            current.with_fan_target(model, fan, pid, hundredths).ok()?,
            TargetUndo::Single(TargetChange {
                output: (fan + 1) as u8,
                pid,
                hundredths,
            }),
        )
    };
    (restored == *before).then_some(undo)
}

fn reverse_preset(before: &Settings, current: &Settings, status: Status) -> Option<PresetUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .presets
        .iter()
        .zip(&now.presets)
        .position(|(a, b)| a != b)?;
    let preset = (index + 1) as u16;
    let hundredths = old.presets[index];
    let outputs = now
        .outputs
        .map(|fan| matches!(fan.controller, Controller::Preset { number, .. } if number == preset));
    let aquabus = now
        .aquabus
        .map(|c| matches!(c, Controller::Preset { number, .. } if number == preset));
    let mut fans = outputs.iter().enumerate().filter(|(_, used)| **used);
    let first = fans.next();
    let (restored, undo) = if first.is_none() || fans.next().is_some() || aquabus.contains(&true) {
        (
            current
                .with_group_preset(model, Group { outputs, aquabus }, preset, hundredths)
                .ok()?,
            PresetUndo::Shared(SharedPresetChange {
                outputs,
                aquabus,
                preset,
                hundredths,
            }),
        )
    } else {
        let (fan, _) = first?;
        (
            current
                .with_fan_preset(model, fan, preset, hundredths)
                .ok()?,
            PresetUndo::Single(PresetChange {
                output: (fan + 1) as u8,
                preset,
                hundredths,
            }),
        )
    };
    (restored == *before).then_some(undo)
}

pub(super) fn previous(dir: &Path, current: &Settings, status: Status, shown: &mut Snapshot) {
    shown.previous = MODES.previous(dir, current, status);
    (shown.previous_assignment, shown.previous_shared_assignment) =
        ASSIGNMENTS.fan_changes(dir, current, status);
    shown.previous_controller = CONTROLLERS.previous(dir, current, status);
    (shown.previous_preset, shown.previous_shared_preset) =
        PRESETS.fan_changes(dir, current, status);
    (shown.previous_target, shown.previous_shared_target) =
        TARGETS.fan_changes(dir, current, status);
    let (single, shared) = POINTS.fan_changes(dir, current, status);
    shown.set_previous_point(single);
    shown.set_previous_shared_point(shared);
    shown.previous_software = SOFTWARE.previous(dir, current, status);
    shown.previous_start = STARTS.previous(dir, current, status);
    shown.previous_source = SOURCES.previous(dir, current, status);
}

impl<C> History<C> {
    fn undo(&self, pair: &[u8], current: &Settings, status: Status) -> Option<C> {
        let (before, after) = pair.split_at_checked(SETTINGS_REPORT_LEN)?;
        if current.as_report() != after {
            return None;
        }
        let before = Settings::from_report(before).ok()?;
        (self.reverse)(&before, current, status)
    }

    fn previous(&self, dir: &Path, current: &Settings, status: Status) -> Option<C> {
        [self.pending, self.confirmed].into_iter().find_map(|file| {
            let bytes = load(&dir.join(file), 2 * SETTINGS_REPORT_LEN).ok()?;
            self.undo(&bytes, current, status)
        })
    }

    fn confirm(&self, dir: &Path) -> io::Result<()> {
        fs::rename(dir.join(self.pending), dir.join(self.confirmed))?;
        File::open(dir)?.sync_all()
    }

    fn keep(
        &self,
        dir: &Path,
        before: &Settings,
        after: &Settings,
        status: Status,
    ) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let info = fs::symlink_metadata(dir)?;
        if !info.is_dir() || info.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let original = dir.join("original.bin");
        if !original.try_exists()? {
            replace(&original, before.as_report())?;
        } else {
            let bytes = load(&original, SETTINGS_REPORT_LEN)?;
            Settings::from_report(&bytes).map_err(io::Error::other)?;
        }
        let pending = dir.join(self.pending);
        if pending.try_exists()? {
            let pair = load(&pending, 2 * SETTINGS_REPORT_LEN)?;
            if self.undo(&pair, before, status).is_some() {
                self.confirm(dir)?;
            }
        }
        replace(&pending, &[before.as_report(), after.as_report()].concat())?;
        File::open(dir)?.sync_all()?;
        File::open(dir.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
    }
}

pub(super) fn change(
    device: &mut Aquaero,
    status: Status,
    before: &Settings,
    change: FanChange,
    dir: &Path,
    check: impl Fn(Option<usize>, bool) -> Result<(), String>,
) -> Result<Settings, String> {
    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to change an aquaero fan"
    )]
    let stored = device.change_fan(
        status,
        before,
        change,
        |after| {
            let result = match change {
                FanChange::Mode { .. } => MODES.keep(dir, before, after, status),
                FanChange::Assignment { .. } | FanChange::SharedAssignment { .. } => {
                    ASSIGNMENTS.keep(dir, before, after, status)
                }
                FanChange::Controller { .. } => CONTROLLERS.keep(dir, before, after, status),
                FanChange::Preset { .. } | FanChange::SharedPreset { .. } => {
                    PRESETS.keep(dir, before, after, status)
                }
                FanChange::Target { .. } | FanChange::SharedTarget { .. } => {
                    TARGETS.keep(dir, before, after, status)
                }
                FanChange::Point { .. }
                | FanChange::PointTemperature { .. }
                | FanChange::SharedPoint { .. }
                | FanChange::SharedPointTemperature { .. } => {
                    POINTS.keep(dir, before, after, status)
                }
                FanChange::Software { .. } => SOFTWARE.keep(dir, before, after, status),
                FanChange::Start { .. } => STARTS.keep(dir, before, after, status),
                FanChange::Source { .. } => SOURCES.keep(dir, before, after, status),
            };
            result.map_err(|error| {
                trf(
                    "Could not back up the aquaero settings. Nothing was written. {0}",
                    &[&error],
                )
            })
        },
        check,
    )?;
    match change {
        FanChange::Mode { .. } => MODES.confirm(dir),
        FanChange::Assignment { .. } | FanChange::SharedAssignment { .. } => {
            ASSIGNMENTS.confirm(dir)
        }
        FanChange::Controller { .. } => CONTROLLERS.confirm(dir),
        FanChange::Preset { .. } | FanChange::SharedPreset { .. } => PRESETS.confirm(dir),
        FanChange::Target { .. } | FanChange::SharedTarget { .. } => TARGETS.confirm(dir),
        FanChange::Point { .. }
        | FanChange::PointTemperature { .. }
        | FanChange::SharedPoint { .. }
        | FanChange::SharedPointTemperature { .. } => POINTS.confirm(dir),
        FanChange::Software { .. } => SOFTWARE.confirm(dir),
        FanChange::Start { .. } => STARTS.confirm(dir),
        FanChange::Source { .. } => SOURCES.confirm(dir),
    }
    .map_err(|error| format!("{} {error}", uncertain()))?;
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::aquaero::{Model, SETTINGS_REPORT_ID, STRUCTURE_VERSION};

    fn reports(hardware: u16, index: usize) -> (Status, Settings, Settings) {
        let status = Status {
            hardware,
            firmware: 2104,
            structure: STRUCTURE_VERSION,
        };
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        report[SETTINGS_REPORT_LEN - 1] = 0xb7;
        let before = Settings::from_report(&report).unwrap();
        let after = before
            .with_modes(&[(index, OutputMode::Pwm)], status.model().unwrap())
            .unwrap();
        (status, before, after)
    }

    #[test]
    fn a_restart_offers_only_the_exact_reverse_of_one_supported_mode_change() {
        for (hardware, index) in [(5600, 3), (6000, 1)] {
            let (status, before, after) = reports(hardware, index);
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            let output = (index + 1) as u8;
            let reverse = Some(ModeChange { output, pwm: false });
            MODES.keep(&dir, &before, &after, status).unwrap();
            let original = dir.join("original.bin");
            assert_eq!(fs::read(&original).unwrap(), before.as_report());
            assert_eq!(fs::metadata(&original).unwrap().mode() & 0o777, 0o600);
            assert_eq!(MODES.previous(&dir, &before, status), None);
            assert_eq!(MODES.previous(&dir, &after, status), reverse);
            MODES.keep(&dir, &after, &before, status).unwrap();
            assert_eq!(MODES.previous(&dir, &after, status), reverse);
            assert_eq!(fs::read(&original).unwrap(), before.as_report());
            MODES.confirm(&dir).unwrap();
            assert_eq!(MODES.previous(&dir, &after, status), None);
            assert_eq!(
                MODES.previous(&dir, &before, status),
                Some(ModeChange { output, pwm: true })
            );
            let mut other = before.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(MODES.previous(&dir, &other, status), None);
            let other = folder(root.path(), "second", status);
            assert_eq!(MODES.previous(&other, &before, status), None);
        }
    }

    #[test]
    fn recovery_rejects_incomplete_pairs_other_modes_and_unrelated_bytes() {
        let (status, before, after) = reports(6000, 0);
        let mut pair = [before.as_report(), after.as_report()].concat();
        assert_eq!(MODES.undo(&pair[..3000], &after, status), None);
        assert_eq!(
            MODES.undo(
                &pair,
                &after,
                Status {
                    hardware: 5600,
                    ..status
                }
            ),
            None
        );
        pair[SETTINGS_REPORT_LEN - 1] ^= 1;
        assert_eq!(MODES.undo(&pair, &after, status), None);
        pair[SETTINGS_REPORT_LEN - 1] ^= 1;
        pair[539] = 1;
        assert_eq!(MODES.undo(&pair, &after, status), None);
        let other = before
            .with_modes(&[(1, OutputMode::Pwm)], Model::Aquaero6)
            .unwrap();
        let two = [other.as_report(), after.as_report()].concat();
        assert_eq!(MODES.undo(&two, &after, status), None);
    }

    #[test]
    fn assignment_undo_after_restart_needs_one_changed_controller_and_the_entire_report() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x007bu16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x59a..0x59c].copy_from_slice(&7000u16.to_be_bytes());
            bytes[0x55c..0x55e].copy_from_slice(&4000u16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_fan_assignment(model, 3, 32, 1).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            let undo = AssignmentChange {
                output: 4,
                from: 1,
                to: 32,
            };
            ASSIGNMENTS.keep(&dir, &before, &after, status).unwrap();
            assert_eq!(ASSIGNMENTS.previous(&dir, &before, status), None);
            assert_eq!(
                ASSIGNMENTS.previous(&dir, &after, status),
                Some(AssignmentUndo::Single(undo))
            );
            ASSIGNMENTS.confirm(&dir).unwrap();
            assert_eq!(PRESETS.previous(&dir, &after, status), None);
            let changed = after.with_fan_preset(model, 3, 1, 6000).unwrap();
            assert_eq!(ASSIGNMENTS.previous(&dir, &changed, status), None);
            let pair = [before.as_report(), changed.as_report()].concat();
            assert_eq!(ASSIGNMENTS.undo(&pair, &changed, status), None);
            assert_eq!(
                ASSIGNMENTS.previous(&dir, &after, status),
                Some(AssignmentUndo::Single(undo))
            );
            ASSIGNMENTS.keep(&dir, &after, &before, status).unwrap();
            ASSIGNMENTS.confirm(&dir).unwrap();
            assert_eq!(
                ASSIGNMENTS.previous(&dir, &before, status),
                Some(AssignmentUndo::Single(undo.inverse()))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn assignment_history_tracks_both_groups_and_only_reverses_the_last_move() {
        let (status, blank, _) = reports(6000, 3);
        let model = status.model().unwrap();
        let mut bytes = blank.as_report().to_vec();
        for index in 0..12 {
            let at = 0x21c + index * 20;
            bytes[at..at + 2].fill(0xff);
            if index < 4 {
                bytes[at - 10..at - 8].copy_from_slice(&10000u16.to_be_bytes());
                let id = [0x005cu16, 0x005c, 0x005f, 0x0068][index];
                bytes[at..at + 2].copy_from_slice(&id.to_be_bytes());
            }
        }
        for at in [0x55c, 0x562, 0x574, 0x59a] {
            bytes[at..at + 2].copy_from_slice(&5000u16.to_be_bytes());
        }
        let original = Settings::from_report(&bytes).unwrap();
        let before = original.with_fan_assignment(model, 3, 13, 32).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "shared", status);
        ASSIGNMENTS.keep(&dir, &original, &before, status).unwrap();
        ASSIGNMENTS.confirm(&dir).unwrap();
        let change = SharedAssignmentChange {
            output: 2,
            from: 1,
            to: 4,
            from_outputs: [true, true, false, false],
            to_outputs: [false, false, true, false],
        };
        let after = before
            .with_shared_fan_assignment(model, 1, 1, 4, change.from_outputs, change.to_outputs)
            .unwrap();
        ASSIGNMENTS.keep(&dir, &before, &after, status).unwrap();
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_assignment, None);
        assert_eq!(shown.previous_shared_assignment, Some(change.inverse()));
        assert_eq!(shown.previous_shared_preset, None);
        let pair = [original.as_report(), after.as_report()].concat();
        assert_eq!(ASSIGNMENTS.undo(&pair, &after, status), None);
        ASSIGNMENTS.confirm(&dir).unwrap();
        assert_eq!(ASSIGNMENTS.fan_changes(&dir, &before, status), (None, None));
        assert_eq!(
            ASSIGNMENTS.fan_changes(&dir, &after, status),
            (None, Some(change.inverse()))
        );
        ASSIGNMENTS.keep(&dir, &after, &before, status).unwrap();
        assert_eq!(
            ASSIGNMENTS.fan_changes(&dir, &before, status),
            (None, Some(change))
        );
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn a_controller_move_has_an_exact_undo_after_restart_that_no_other_history_claims() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x0060u16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x564..0x566].copy_from_slice(&4000u16.to_be_bytes());
            bytes[0x5ac..0x5b0].copy_from_slice(&[0, 0x11, 0x0d, 0xac]);
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_fan_controller(model, 3, 0x60, 0x41).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "move", status);
            let undo = ControllerChange {
                output: 4,
                from: 0x41,
                to: 0x60,
            };
            CONTROLLERS.keep(&dir, &before, &after, status).unwrap();
            assert_eq!(CONTROLLERS.previous(&dir, &after, status), Some(undo));
            assert_eq!(CONTROLLERS.previous(&dir, &before, status), None);
            let mut pair = fs::read(dir.join("controller.pending")).unwrap();
            assert_eq!(ASSIGNMENTS.undo(&pair, &after, status), None);
            assert_eq!(TARGETS.undo(&pair, &after, status), None);
            for offset in [3, 0x259, 0x5ad, SETTINGS_REPORT_LEN - 1] {
                pair[offset] ^= 1;
                assert_eq!(CONTROLLERS.undo(&pair, &after, status), None);
                pair[offset] ^= 1;
            }
            CONTROLLERS.confirm(&dir).unwrap();
            let mut shown = Snapshot::read(status.into(), &after).unwrap();
            previous(&dir, &after, status, &mut shown);
            assert_eq!(shown.previous_controller, Some(undo));
            assert_eq!(shown.previous_assignment, None);
            let restored = after.with_fan_controller(model, 3, 0x41, 0x60).unwrap();
            assert_eq!(restored, before);
            CONTROLLERS.keep(&dir, &after, &restored, status).unwrap();
            CONTROLLERS.confirm(&dir).unwrap();
            assert_eq!(
                CONTROLLERS.previous(&dir, &restored, status),
                Some(undo.inverse())
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn an_aquabus_fan_can_return_to_its_pid_after_a_restart_and_only_by_undo() {
        let (status, blank, _) = reports(6000, 3);
        let mut bytes = blank.as_report().to_vec();
        for index in 0..12 {
            let start = 0x21C + index * 20;
            bytes[start..start + 2].fill(0xff);
        }
        bytes[0x59c..0x5a0].copy_from_slice(&[0, 0x10, 0x0d, 0xac]);
        bytes[0x6a4..0x6a8].copy_from_slice(&[0, 0x12, 0x0b, 0xb8]);
        for i in 0..16u16 {
            let at = 0x6a8 + 2 * usize::from(i);
            bytes[at..at + 2].copy_from_slice(&(2000 + 400 * i).to_be_bytes());
            bytes[at + 32..at + 34].copy_from_slice(&(600 * i).to_be_bytes());
        }
        for block in [0x25c, 0x270] {
            bytes[block + 6..block + 8].copy_from_slice(&10_000u16.to_be_bytes());
            bytes[block + 0x10..block + 0x12].copy_from_slice(&[0, 0x40]);
        }
        let before = Settings::from_report(&bytes).unwrap();
        let model = status.model().unwrap();
        let after = before.with_fan_controller(model, 4, 0x40, 0x5a).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "slot", status);
        CONTROLLERS.keep(&dir, &before, &after, status).unwrap();
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        shown.writable = true;
        shown.set_sources([Some(3000); coldplate_proto::aquaero::SOURCE_COUNT]);
        let undo = ControllerChange {
            output: 5,
            from: 0x5a,
            to: 0x40,
        };
        assert!(shown.check_controller_change(undo).is_err());
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_controller, Some(undo));
        let request = Request::SetAquaeroController {
            serial: String::new(),
            query: 2,
            edit: coldplate_ipc::aquaero::ControllerEdit {
                review: 1,
                change: undo,
                fan_only: true,
            },
        };
        let Ok(FanChange::Controller { index, from, to }) = checked(&request, &shown) else {
            panic!("the undo of an aquabus fan is allowed");
        };
        let restored = after.with_fan_controller(model, index, from, to);
        assert_eq!(restored.as_ref(), Ok(&before));
    }

    #[test]
    fn preset_undo_survives_a_restart_only_for_the_same_report_and_one_fan() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x005eu16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x560..0x562].copy_from_slice(&7850u16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_fan_preset(model, 3, 3, 6123).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            PRESETS.keep(&dir, &before, &after, status).unwrap();
            let undo = PresetChange {
                output: 4,
                preset: 3,
                hundredths: 7850,
            };
            assert_eq!(
                PRESETS.previous(&dir, &after, status),
                Some(PresetUndo::Single(undo))
            );
            assert_eq!(PRESETS.previous(&dir, &before, status), None);
            assert_eq!(MODES.previous(&dir, &after, status), None);
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
            let mode = after.with_modes(&[(3, OutputMode::Pwm)], model).unwrap();
            MODES.keep(&dir, &after, &mode, status).unwrap();
            MODES.confirm(&dir).unwrap();
            assert_eq!(PRESETS.previous(&dir, &mode, status), None);
            assert_eq!(
                PRESETS.previous(&dir, &after, status),
                Some(PresetUndo::Single(undo))
            );
            let mut pair = [before.as_report(), after.as_report()].concat();
            assert_eq!(MODES.undo(&pair, &after, status), None);
            pair[3] ^= 1;
            assert_eq!(PRESETS.undo(&pair, &after, status), None);
            PRESETS.keep(&dir, &after, &before, status).unwrap();
            PRESETS.confirm(&dir).unwrap();
            assert_eq!(
                PRESETS.previous(&dir, &before, status),
                Some(PresetUndo::Single(PresetChange {
                    hundredths: 6123,
                    ..undo
                }))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn shared_preset_history_requires_the_same_report_and_all_followers() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            let outputs = [true, false, true, true];
            for (i, active) in outputs.iter().enumerate() {
                if *active {
                    let start = 0x21C + i * 20;
                    bytes[start..start + 2].copy_from_slice(&0x005eu16.to_be_bytes());
                    bytes[start - 10..start - 8].copy_from_slice(&10000u16.to_be_bytes());
                }
            }
            bytes[0x560..0x562].copy_from_slice(&7850u16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_shared_preset(model, outputs, 3, 6123).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "shared", status);
            PRESETS.keep(&dir, &before, &after, status).unwrap();
            let undo = SharedPresetChange {
                outputs,
                preset: 3,
                hundredths: 7850,
                aquabus: Default::default(),
            };
            let mut shown = Snapshot::read(status.into(), &after).unwrap();
            previous(&dir, &after, status, &mut shown);
            assert_eq!(shown.previous_shared_preset, Some(undo));
            assert_eq!(shown.previous_preset, None);
            assert_eq!(PRESETS.previous(&dir, &before, status), None);
            let mut pair = [before.as_report(), after.as_report()].concat();
            for changed in [3, 0x21C, 0x25a, 0x55C, SETTINGS_REPORT_LEN - 1] {
                pair[changed] ^= 1;
                assert_eq!(PRESETS.undo(&pair, &after, status), None);
                pair[changed] ^= 1;
            }
            PRESETS.confirm(&dir).unwrap();
            assert_eq!(
                PRESETS.previous(&dir, &after, status),
                Some(PresetUndo::Shared(undo))
            );
            let restored = after
                .with_shared_preset(model, outputs, undo.preset, undo.hundredths)
                .unwrap();
            assert_eq!(restored, before);
            PRESETS.keep(&dir, &after, &restored, status).unwrap();
            assert_eq!(
                PRESETS.previous(&dir, &restored, status),
                Some(PresetUndo::Shared(SharedPresetChange {
                    hundredths: 6123,
                    ..undo
                }))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    fn identical_curves() -> (Status, Vec<u8>) {
        let (status, blank, _) = reports(6000, 3);
        let mut bytes = blank.as_report().to_vec();
        for index in 0..12 {
            let start = 0x21C + index * 20;
            bytes[start..start + 2].fill(0xff);
        }
        bytes[0x21c..0x21e].copy_from_slice(&0x0058u16.to_be_bytes());
        bytes[0x258..0x25a].copy_from_slice(&0x005bu16.to_be_bytes());
        bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
        for start in [0x61c, 0x6e8] {
            bytes[start + 2..start + 4].copy_from_slice(&2000i16.to_be_bytes());
            for i in 0..16 {
                let pos = start + 4 + 2 * i;
                bytes[pos..pos + 2].copy_from_slice(&(1500 + 200 * i as u16).to_be_bytes());
                bytes[pos + 32..pos + 34].copy_from_slice(&(1000 + 600 * i as u16).to_be_bytes());
            }
        }
        (status, bytes)
    }

    #[test]
    fn after_restart_the_last_temperature_and_an_interior_edit_share_one_undo() {
        let (status, mut bytes) = identical_curves();
        bytes[0x212..0x214].copy_from_slice(&10000u16.to_be_bytes());
        bytes[0x230..0x232].copy_from_slice(&0x005bu16.to_be_bytes());
        bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
        let outputs = [false, true, false, true];
        let model = status.model().unwrap();
        let before = Settings::from_report(&bytes).unwrap();
        let first = before
            .with_fan_point_temperature(model, 0, 1, 16, 4340)
            .unwrap();
        let second = first
            .with_shared_point_temperature(model, outputs, 4, 16, 10000)
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "fans", status);
        POINTS.keep(&dir, &before, &first, status).unwrap();
        POINTS.keep(&dir, &first, &second, status).unwrap();
        let mut shown = Snapshot::read(status.into(), &first).unwrap();
        previous(&dir, &first, status, &mut shown);
        assert_eq!(
            shown.previous_point_temperature,
            Some(PointChange {
                output: 1,
                curve: 1,
                point: 16,
                hundredths: 4500,
            })
        );
        assert_eq!(shown.previous_shared_point_temperature, None);
        let shared = SharedPointChange {
            outputs,
            curve: 4,
            point: 16,
            hundredths: 4500,
            aquabus: Default::default(),
        };
        previous(&dir, &second, status, &mut shown);
        assert_eq!(shown.previous_shared_point_temperature, Some(shared));
        assert_eq!(shown.previous_point_temperature, None);
        assert_eq!(reverse_point(&before, &second, status), None);
        POINTS.confirm(&dir).unwrap();
        let interior = second.with_fan_point(model, 0, 1, 15, 9401).unwrap();
        POINTS.keep(&dir, &second, &interior, status).unwrap();
        previous(&dir, &second, status, &mut shown);
        assert_eq!(shown.previous_shared_point_temperature, Some(shared));
        previous(&dir, &interior, status, &mut shown);
        assert_eq!(shown.previous_shared_point_temperature, None);
        assert_eq!(shown.previous_point.unwrap().point, 15);
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn shared_point_undo_matches_the_exact_report_across_fields_and_pending_writes() {
        let (status, mut bytes) = identical_curves();
        bytes[0x230..0x232].copy_from_slice(&0x005bu16.to_be_bytes());
        bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
        bytes[0x212..0x214].copy_from_slice(&10000u16.to_be_bytes());
        let outputs = [false, true, false, true];
        let before = Settings::from_report(&bytes).unwrap();
        let model = status.model().unwrap();
        let after = before
            .with_shared_point(model, outputs, 4, 15, 9401)
            .unwrap();
        let moved = after
            .with_shared_point_temperature(model, outputs, 4, 15, 4321)
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "shared", status);
        POINTS.keep(&dir, &before, &after, status).unwrap();
        POINTS.confirm(&dir).unwrap();
        POINTS.keep(&dir, &after, &moved, status).unwrap();
        let undo = SharedPointChange {
            outputs,
            curve: 4,
            point: 15,
            hundredths: 9400,
            aquabus: Default::default(),
        };
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_shared_point, Some(undo));
        assert_eq!(shown.previous_point, None);
        previous(&dir, &moved, status, &mut shown);
        assert_eq!(
            shown.previous_shared_point_temperature,
            Some(SharedPointChange {
                hundredths: 4300,
                ..undo
            })
        );
        assert_eq!(shown.previous_shared_point, None);
        assert_eq!(shown.previous_point_temperature, None);
        assert_eq!(reverse_point(&before, &moved, status), None);
        let mut pair = fs::read(dir.join("point.pending")).unwrap();
        for offset in [6, 0x231, 0x643, 0x727, SETTINGS_REPORT_LEN - 1] {
            pair[offset] ^= 1;
            assert_eq!(POINTS.undo(&pair, &moved, status), None);
            pair[offset] ^= 1;
        }
        POINTS.confirm(&dir).unwrap();
        let single = moved.with_fan_point(model, 0, 1, 15, 9401).unwrap();
        POINTS.keep(&dir, &moved, &single, status).unwrap();
        previous(&dir, &single, status, &mut shown);
        assert_eq!(shown.previous_point.unwrap().output, 1);
        assert_eq!(shown.previous_shared_point_temperature, None);
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn point_undo_after_restart_matches_the_curve_and_point_even_with_identical_curves() {
        let (status, mut bytes) = identical_curves();
        bytes[0x6ea..0x6ec].copy_from_slice(&1700i16.to_be_bytes());
        let before = Settings::from_report(&bytes).unwrap();
        let first = before
            .with_fan_point(status.model().unwrap(), 3, 4, 1, 1)
            .unwrap();
        assert_eq!(
            reverse_point(&before, &first, status),
            Some(PointUndo::Single((
                PointField::Output,
                PointChange {
                    output: 4,
                    curve: 4,
                    point: 1,
                    hundredths: 1000
                }
            )))
        );
        let after = before
            .with_fan_point(status.model().unwrap(), 3, 4, 15, 9401)
            .unwrap();
        assert_eq!(reverse_target(&before, &after, status), None);
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "demo", status);
        POINTS.keep(&dir, &before, &after, status).unwrap();
        let undo = (
            PointField::Output,
            PointChange {
                output: 4,
                curve: 4,
                point: 15,
                hundredths: 9400,
            },
        );
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(undo))
        );
        assert_eq!(POINTS.previous(&dir, &before, status), None);
        POINTS.confirm(&dir).unwrap();
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(undo))
        );
        let pair = fs::read(dir.join("point.bin")).unwrap();
        assert_eq!(TARGETS.undo(&pair, &after, status), None);
        assert_eq!(PRESETS.undo(&pair, &after, status), None);
        assert_eq!(MODES.undo(&pair, &after, status), None);
        for offset in [6, 0x643, 0x709, 0x727, SETTINGS_REPORT_LEN - 1] {
            let mut changed = pair.clone();
            changed[offset] ^= 1;
            assert_eq!(POINTS.undo(&changed, &after, status), None);
        }
        let other = after
            .with_fan_point_temperature(status.model().unwrap(), 3, 4, 15, 4321)
            .unwrap();
        assert_eq!(reverse_point(&before, &other, status), None);
        assert_eq!(reverse_point(&other, &before, status), None);
        let restore = (
            PointField::Temperature,
            PointChange {
                output: 4,
                curve: 4,
                point: 15,
                hundredths: 4321,
            },
        );
        POINTS.keep(&dir, &other, &after, status).unwrap();
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(restore))
        );
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        shown.previous_point = Some(undo.1);
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_point, None);
        assert_eq!(shown.previous_point_temperature, Some(restore.1));
        POINTS.keep(&dir, &after, &before, status).unwrap();
        assert_eq!(
            POINTS.previous(&dir, &after, status),
            Some(PointUndo::Single(restore))
        );
        previous(&dir, &before, status, &mut shown);
        assert_eq!(shown.previous_point_temperature, None);
        assert_eq!(shown.previous_point.unwrap().hundredths, 9401);
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn after_restart_a_target_can_only_be_undone_to_the_exact_old_report() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x0047u16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x60e..0x610].copy_from_slice(&3500i16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let after = before
                .with_fan_target(status.model().unwrap(), 3, 8, 3250)
                .unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            TARGETS.keep(&dir, &before, &after, status).unwrap();
            let undo = TargetChange {
                output: 4,
                pid: 8,
                hundredths: 3500,
            };
            assert_eq!(
                TARGETS.previous(&dir, &after, status),
                Some(TargetUndo::Single(undo))
            );
            assert_eq!(TARGETS.previous(&dir, &before, status), None);
            TARGETS.confirm(&dir).unwrap();
            assert_eq!(
                TARGETS.previous(&dir, &after, status),
                Some(TargetUndo::Single(undo))
            );
            let mut pair = fs::read(dir.join("target.bin")).unwrap();
            assert_eq!(PRESETS.undo(&pair, &after, status), None);
            assert_eq!(MODES.undo(&pair, &after, status), None);
            pair[0x610] ^= 1;
            assert_eq!(TARGETS.undo(&pair, &after, status), None);
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn undo_after_restart_on_a_virtual_sensor_restores_every_byte() {
        for source in [0x18u8, 0x19] {
            let (status, mut bytes) = identical_curves();
            let model = status.model().unwrap();
            bytes[0x6e8..0x6ea].copy_from_slice(&[0, source]);
            bytes[0x230..0x232].copy_from_slice(&0x0047u16.to_be_bytes());
            bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x60c..0x610].copy_from_slice(&[0, source, 0x03, 0x20]);
            let before = Settings::from_report(&bytes).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "virtual", status);
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                previous(&dir, settings, status, &mut shown);
                shown
            };

            let after = before.with_fan_target(model, 1, 8, 900).unwrap();
            TARGETS.keep(&dir, &before, &after, status).unwrap();
            TARGETS.confirm(&dir).unwrap();
            let undo = shown(&after).previous_target.unwrap();
            assert_eq!((undo.output, undo.pid, undo.hundredths), (2, 8, 800));
            let restored = after.with_fan_target(model, 1, 8, undo.hundredths).unwrap();
            assert_eq!(restored.as_report(), bytes);

            let after = before.with_fan_point(model, 3, 4, 15, 9401).unwrap();
            POINTS.keep(&dir, &before, &after, status).unwrap();
            POINTS.confirm(&dir).unwrap();
            let undo = shown(&after).previous_point.unwrap();
            let restored = after
                .with_fan_point(model, 3, undo.curve, undo.point, undo.hundredths)
                .unwrap();
            assert_eq!(restored.as_report(), bytes);

            let mut other = after.as_report().to_vec();
            other[0x6e9] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(shown(&other).previous_point, None);
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn shared_target_history_matches_the_pid_number_and_requires_an_exact_inverse() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            let outputs = [false, true, true, true];
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
                if outputs.get(index) == Some(&true) {
                    bytes[start..start + 2].copy_from_slice(&0x0047u16.to_be_bytes());
                    bytes[start - 10..start - 8].copy_from_slice(&10000u16.to_be_bytes());
                }
            }
            for start in [0x59e, 0x60e] {
                bytes[start..start + 2].copy_from_slice(&3500i16.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            let after = before
                .with_shared_target(status.model().unwrap(), outputs, 8, 3250)
                .unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "shared", status);
            TARGETS.keep(&dir, &before, &after, status).unwrap();
            let undo = SharedTargetChange {
                outputs,
                pid: 8,
                hundredths: 3500,
                aquabus: Default::default(),
            };
            let mut shown = Snapshot::read(status.into(), &after).unwrap();
            previous(&dir, &after, status, &mut shown);
            assert_eq!(shown.previous_shared_target, Some(undo));
            assert_eq!(shown.previous_target, None);
            TARGETS.confirm(&dir).unwrap();
            let mut pair = fs::read(dir.join("target.bin")).unwrap();
            for offset in [3, 0x231, 0x59e, 0x60d, 0x610, SETTINGS_REPORT_LEN - 1] {
                pair[offset] ^= 1;
                assert_eq!(TARGETS.undo(&pair, &after, status), None);
                pair[offset] ^= 1;
            }
            TARGETS.keep(&dir, &after, &before, status).unwrap();
            assert_eq!(
                TARGETS.previous(&dir, &after, status),
                Some(TargetUndo::Shared(undo))
            );
            assert_eq!(
                TARGETS.previous(&dir, &before, status),
                Some(TargetUndo::Shared(SharedTargetChange {
                    hundredths: 3250,
                    ..undo
                }))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn undo_after_restart_keeps_the_aquabus_followers_and_restores_every_byte() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let model = status.model().unwrap();
            let mut bytes = blank.as_report().to_vec();
            for (fan, id) in [(1, 0x005eu16), (7, 0x0041), (8, 0x005e)] {
                let block = 0x20C + 20 * fan;
                bytes[block + 6..block + 8].copy_from_slice(&10000u16.to_be_bytes());
                bytes[block + 0x10..block + 0x12].copy_from_slice(&id.to_be_bytes());
            }
            for index in [0, 2, 3, 4, 5, 6, 9, 10, 11] {
                let block = 0x20C + 20 * index;
                bytes[block + 0x10..block + 0x12].fill(0xff);
            }
            bytes[0x560..0x562].copy_from_slice(&3500u16.to_be_bytes());
            bytes[0x5ae..0x5b0].copy_from_slice(&1300i16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let fan_two = [false, true, false, false];
            let slot = |n: usize| std::array::from_fn(|i| i + 5 == n);
            let preset = Group {
                outputs: fan_two,
                aquabus: slot(9),
            };
            let pid = Group {
                outputs: [false; OUTPUT_COUNT],
                aquabus: slot(8),
            };
            let lowered = before.with_group_preset(model, preset, 3, 2500).unwrap();
            let raised = before.with_group_target(model, pid, 2, 1500).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "bus", status);
            PRESETS.keep(&dir, &before, &lowered, status).unwrap();
            TARGETS.keep(&dir, &before, &raised, status).unwrap();
            PRESETS.confirm(&dir).unwrap();
            TARGETS.confirm(&dir).unwrap();
            let undo = SharedPresetChange {
                outputs: fan_two,
                aquabus: slot(9),
                preset: 3,
                hundredths: 3500,
            };
            assert_eq!(
                PRESETS.previous(&dir, &lowered, status),
                Some(PresetUndo::Shared(undo))
            );
            let target = SharedTargetChange {
                outputs: [false; OUTPUT_COUNT],
                aquabus: slot(8),
                pid: 2,
                hundredths: 1300,
            };
            assert_eq!(
                TARGETS.previous(&dir, &raised, status),
                Some(TargetUndo::Shared(target))
            );
            let back = lowered.with_group_preset(model, preset, 3, 3500).unwrap();
            assert_eq!(back.as_report(), bytes);
            let back = raised.with_group_target(model, pid, 2, 1300).unwrap();
            assert_eq!(back.as_report(), bytes);
            let mut shown = Snapshot::read(status.into(), &raised).unwrap();
            previous(&dir, &raised, status, &mut shown);
            assert_eq!(shown.previous_shared_target, Some(target));
            let mut pair = fs::read(dir.join("preset.bin")).unwrap();
            for offset in [
                0x2bb,
                0x2bd,
                SETTINGS_REPORT_LEN - 1,
                SETTINGS_REPORT_LEN + 0x560,
            ] {
                pair[offset] ^= 1;
                assert_eq!(PRESETS.undo(&pair, &lowered, status), None);
                pair[offset] ^= 1;
            }
        }
    }

    #[test]
    fn a_failed_backup_leaves_the_pending_change_recoverable() {
        let (status, before, after) = reports(5600, 3);
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "demo", status);
        MODES.keep(&dir, &before, &after, status).unwrap();
        fs::create_dir(dir.join("mode.pending.tmp")).unwrap();
        assert!(MODES.keep(&dir, &after, &before, status).is_err());
        assert_eq!(
            MODES.previous(&dir, &after, status),
            Some(ModeChange {
                output: 4,
                pwm: false
            })
        );
        assert_eq!(MODES.previous(&dir, &before, status), None);
    }

    #[test]
    fn a_software_sensor_undo_survives_a_restart_beside_the_other_histories() {
        for (hardware, output) in [(5600, 3), (6000, 1)] {
            let (status, blank, _) = reports(hardware, output);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..8 {
                let at = 0x177 + 5 * index;
                bytes[at..at + 5].copy_from_slice(&[1, 0x13, 0x8b, 0x01, 0x2c]);
            }
            let original = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let before = original
                .with_modes(&[(output, OutputMode::Pwm)], model)
                .unwrap();
            let after = before.with_software_sensor(7, 4210, 90).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            MODES.keep(&dir, &original, &before, status).unwrap();
            MODES.confirm(&dir).unwrap();
            SOFTWARE.keep(&dir, &before, &after, status).unwrap();
            let undo = SoftwareChange {
                sensor: 8,
                fallback: 5003,
                timeout: 300,
            };
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                previous(&dir, settings, status, &mut shown);
                shown
            };
            for confirmed in [false, true] {
                if confirmed {
                    SOFTWARE.confirm(&dir).unwrap();
                }
                assert_eq!(shown(&after).previous_software, Some(undo));
                assert_eq!(shown(&after).previous, None);
                assert_eq!(shown(&before).previous_software, None);
                assert!(shown(&before).previous.is_some());
            }
            let mut other = after.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(shown(&other).previous_software, None);
            let restored = after
                .with_software_sensor(7, undo.fallback, undo.timeout)
                .unwrap();
            assert_eq!(restored, before);
            SOFTWARE.keep(&dir, &after, &restored, status).unwrap();
            SOFTWARE.confirm(&dir).unwrap();
            assert!(shown(&restored).previous.is_some());
            assert_eq!(
                shown(&restored).previous_software,
                Some(SoftwareChange {
                    fallback: 4210,
                    timeout: 90,
                    ..undo
                })
            );
        }
    }

    #[test]
    fn a_curve_start_undo_survives_a_restart_beside_the_point_history() {
        for shared in [false, true] {
            let (status, mut bytes) = identical_curves();
            bytes[0x212..0x214].copy_from_slice(&10000u16.to_be_bytes());
            if shared {
                bytes[0x230..0x232].copy_from_slice(&0x005bu16.to_be_bytes());
                bytes[0x226..0x228].copy_from_slice(&10000u16.to_be_bytes());
            }
            let model = status.model().unwrap();
            let outputs = [false, shared, false, true];
            let original = Settings::from_report(&bytes).unwrap();
            let before = original.with_fan_point(model, 0, 1, 15, 9401).unwrap();
            let group = Group::local(outputs);
            let after = before.with_curve_start(model, group, 4, 1500).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "start", status);
            POINTS.keep(&dir, &original, &before, status).unwrap();
            POINTS.confirm(&dir).unwrap();
            STARTS.keep(&dir, &before, &after, status).unwrap();
            let undo = StartChange {
                outputs,
                aquabus: Default::default(),
                curve: 4,
                hundredths: 2000,
            };
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                previous(&dir, settings, status, &mut shown);
                shown
            };
            for confirmed in [false, true] {
                if confirmed {
                    STARTS.confirm(&dir).unwrap();
                }
                assert_eq!(shown(&after).previous_start, Some(undo));
                assert_eq!(shown(&after).previous_point, None);
                assert_eq!(shown(&before).previous_start, None);
                assert!(shown(&before).previous_point.is_some());
            }
            let mut other = after.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(shown(&other).previous_start, None);
            assert_eq!(reverse_start(&original, &after, status), None);
            let restored = after.with_curve_start(model, group, 4, 2000).unwrap();
            assert_eq!(restored, before);
            STARTS.keep(&dir, &after, &restored, status).unwrap();
            STARTS.confirm(&dir).unwrap();
            assert!(shown(&restored).previous_point.is_some());
            assert_eq!(
                shown(&restored).previous_start,
                Some(StartChange {
                    hundredths: 1500,
                    ..undo
                })
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn a_curve_returns_to_its_source_after_a_restart_but_not_once_a_fan_would_lose_it() {
        for (old, fan) in [(0x15u16, true), (0x15, false), (0xffff, false)] {
            let (status, blank, _) = reports(6000, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x660..0x662].copy_from_slice(&old.to_be_bytes());
            bytes[0x662..0x664].copy_from_slice(&3000u16.to_be_bytes());
            for i in 0..16u16 {
                let at = 0x664 + 2 * usize::from(i);
                bytes[at..at + 2].copy_from_slice(&(2000 + 400 * i).to_be_bytes());
                bytes[at + 32..at + 34].copy_from_slice(&(600 * i).to_be_bytes());
            }
            bytes[0x262..0x264].copy_from_slice(&10_000u16.to_be_bytes());
            if fan {
                bytes[0x26c..0x26e].copy_from_slice(&[0, 0x59]);
            }
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let aquabus = std::array::from_fn(|slot| fan && slot == 0);
            let group = Group {
                aquabus,
                ..Group::default()
            };
            let after = before
                .with_curve_source(model, group, 2, old, 0x18)
                .unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "source", status);
            SOURCES.keep(&dir, &before, &after, status).unwrap();
            let shown = |settings: &Settings| {
                let mut shown = Snapshot::read(status.into(), settings).unwrap();
                shown.writable = true;
                shown.set_sources([Some(3000); coldplate_proto::aquaero::SOURCE_COUNT]);
                previous(&dir, settings, status, &mut shown);
                shown
            };
            let undo = SourceChange {
                outputs: [false; OUTPUT_COUNT],
                aquabus,
                curve: 2,
                from: 0x18,
                to: old,
            };
            for confirmed in [false, true] {
                if confirmed {
                    SOURCES.confirm(&dir).unwrap();
                }
                assert_eq!(shown(&after).previous_source, Some(undo));
                assert_eq!(shown(&before).previous_source, None);
            }
            let request = Request::SetAquaeroSource {
                serial: String::new(),
                query: 2,
                edit: coldplate_ipc::aquaero::SourceEdit {
                    review: 1,
                    change: undo,
                    fans_only: true,
                    slots_checked: true,
                },
            };
            let Ok(FanChange::Source {
                curve, from, to, ..
            }) = checked(&request, &shown(&after))
            else {
                panic!("the way back is allowed");
            };
            let restored = after.with_curve_source(model, group, curve, from, to);
            assert_eq!(restored.as_ref(), Ok(&before));
            let mut used = after.as_report().to_vec();
            used[0x280..0x282].copy_from_slice(&[0, 0x59]);
            used[0x276..0x278].copy_from_slice(&10_000u16.to_be_bytes());
            let used = Settings::from_report(&used).unwrap();
            assert_eq!(shown(&used).previous_source, None);
            assert!(checked(&request, &shown(&used)).is_err());
        }
    }
}
