use std::fs::{self, File};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

pub(super) use coldplate_device::aquaero::change_unconfirmed as uncertain;
use coldplate_device::aquaero::{Aquaero, FanChange};
use coldplate_ipc::Request;
use coldplate_ipc::aquaero::{PointField, Snapshot};
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::{OutputMode, SETTINGS_REPORT_LEN, Settings, Status};

mod controllers;
mod fans;
mod list;
mod sensors;

use controllers::{POINTS, PRESETS, SOURCES, STARTS, TARGETS};
use fans::{ASSIGNMENTS, CONTROLLERS, MODES};
pub(super) use list::{Step, change_list, forget_changes, previous_settings};
use sensors::SOFTWARE;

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
        self.keep_from(dir, before, before, after, status)
    }

    /// `first` is what an undo of `after` brings back.
    fn keep_from(
        &self,
        dir: &Path,
        first: &Settings,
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
        replace(&pending, &[first.as_report(), after.as_report()].concat())?;
        File::open(dir)?.sync_all()?;
        File::open(dir.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()
    }
}

fn not_kept(error: &io::Error) -> String {
    trf(
        "Could not back up the aquaero settings. Nothing was written. {0}",
        &[error],
    )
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
            result.map_err(|error| not_kept(&error))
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
mod tests;
