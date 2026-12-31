use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquaero::{
    self, AQUABUS_FAN_COUNT, COMMAND_REPORT_LEN, CONTROLLER_CURVE, CONTROLLER_PID,
    CONTROLLER_PRESET, CONTROLLER_TWO_POINT, Controls, Group, Model, NO_SOURCE, OUTPUT_COUNT,
    OutputMode, PROFILE_COUNT, Readings, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID,
    Settings, SettingsError, Status, USB_INTERFACE, USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::versions::FIRST_RUNNING;

use crate::hidraw::{self, Hidraw};

mod names;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Settings(SettingsError),
    NoStatus,
    NoSoftwareSensors,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            // i18n: error reason
            Self::NoStatus => f.write_str(&tr("the aquaero sent no status report in time")),
            // i18n: error reason
            Self::NoSoftwareSensors => f.write_str(&tr(
                "this aquaero's report descriptor does not give output report 0x07 as 17 bytes",
            )),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<SettingsError> for Error {
    fn from(error: SettingsError) -> Self {
        Self::Settings(error)
    }
}

pub struct Aquaero {
    hid: Hidraw,
}

pub fn status_interface(found: &hidraw::Found) -> bool {
    found.product_id == USB_PRODUCT_ID
        && hidraw::interface_number(&found.usb_interface) == Some(USB_INTERFACE)
}

pub fn unique_status(nodes: &[hidraw::Found], found: &hidraw::Found) -> bool {
    !found.serial.trim().is_empty()
        && !found.usb_device().is_empty()
        && status_interface(found)
        && !nodes.iter().any(|other| {
            other.product_id == USB_PRODUCT_ID
                && if other.usb_device() == found.usb_device() {
                    (!other.serial.is_empty() && other.serial != found.serial)
                        || (other.hid != found.hid && status_interface(other))
                } else {
                    other.serial == found.serial
                }
        })
}

fn reachable() -> io::Result<Vec<hidraw::Found>> {
    Ok(hidraw::nodes(USB_VENDOR_ID)?
        .into_iter()
        .filter(|found| status_interface(found) && found.node.is_some())
        .collect())
}

pub struct AquaeroFeed {
    hid: Hidraw,
}

impl AquaeroFeed {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, Error> {
        let hid = Hidraw::open_read_write(path)?;
        hid.reserve()?;
        if !aquaero::takes_software_sensors(&hid.report_descriptor()?) {
            return Err(Error::NoSoftwareSensors);
        }
        Ok(Self { hid })
    }

    pub fn send(&mut self, values: &aquaero::SoftwareValues) -> io::Result<()> {
        self.hid
            .write_output_report(&aquaero::software_sensor_report(values))
    }
}

impl Aquaero {
    pub fn find() -> io::Result<Vec<PathBuf>> {
        Ok(reachable()?
            .into_iter()
            .filter_map(|found| found.node)
            .collect())
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn open_for_service(path: impl Into<PathBuf>, write: bool) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_for_service(path, write)?,
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn report_descriptor(&self) -> io::Result<Vec<u8>> {
        self.hid.report_descriptor()
    }

    pub fn check_writable(&self) -> Result<(), Error> {
        let descriptor = self.report_descriptor().unwrap_or_default();
        Ok(aquaero::check_writable(&descriptor)?)
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::NoStatus);
            }
            match self.hid.read_input_report(left)? {
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => return Ok(report),
                Some(_) => {}
                None => return Err(Error::NoStatus),
            }
        }
    }

    pub fn read_settings_report(&self) -> io::Result<Vec<u8>> {
        self.hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Ok(Settings::from_report(&self.read_settings_report()?)?)
    }

    pub fn change_fan(
        &mut self,
        status: Status,
        before: &Settings,
        change: FanChange,
        backup: impl FnOnce(&Settings) -> Result<(), String>,
        check: impl Fn(Option<usize>, bool) -> Result<(), String>,
    ) -> Result<Settings, String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        change_fan(self, status, before, change, backup, check)
    }

    /// `inputs` are the temperature sources that need a reading through the write.
    pub fn change_settings(
        &mut self,
        status: Status,
        before: &Settings,
        after: &Settings,
        inputs: &[usize],
        backup: impl FnOnce(&Settings) -> Result<(), String>,
        check: impl Fn(Option<usize>, bool) -> Result<(), String>,
    ) -> Result<Settings, String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        writable(status, before)?;
        write(self, status, before, after, inputs, backup, check)
    }

    pub fn save(
        &mut self,
        status: Status,
        written: &Settings,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        save(self, status, written, check)
    }

    /// Keeps the settings now in use as this profile, counted from 1.
    pub fn save_profile(
        &mut self,
        status: Status,
        shown: &Settings,
        profile: u8,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        save_profile(self, status, shown, profile, check)
    }

    /// Save the settings in use first. `ready` hears whether `last` is over, which runs right
    /// before the command. Returns whether the profile was active before.
    pub fn load_profile(
        &mut self,
        status: Status,
        shown: &Settings,
        profile: u8,
        ready: impl Fn(bool) -> Result<(), String>,
        last: impl FnOnce() -> Result<(), String>,
    ) -> Result<bool, String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        load_profile(self, status, shown, profile, ready, last)
    }

    /// Waits until the aquaero shows the profile it was told to load, and reads its settings.
    pub fn loaded_profile(
        &mut self,
        status: Status,
        profile: u8,
        active: bool,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<(Settings, Readings), String> {
        loaded_profile(self, status, profile, active, check)
    }

    /// Sets the clock to a UTC time, in seconds since 1970.
    pub fn set_clock(
        &mut self,
        status: Status,
        now: impl Fn() -> u64,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        set_clock(self, status, now, check)
    }
}

#[derive(Clone, Copy)]
pub enum FanChange {
    Mode {
        index: usize,
        mode: OutputMode,
    },
    Assignment {
        index: usize,
        from: u16,
        to: u16,
    },
    SharedAssignment {
        index: usize,
        from: u16,
        to: u16,
        from_outputs: [bool; OUTPUT_COUNT],
        to_outputs: [bool; OUTPUT_COUNT],
    },
    Controller {
        index: usize,
        from: u16,
        to: u16,
    },
    Preset {
        index: usize,
        preset: u16,
        hundredths: u16,
    },
    SharedPreset {
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
        preset: u16,
        hundredths: u16,
    },
    Target {
        index: usize,
        pid: u16,
        hundredths: i16,
    },
    SharedTarget {
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
        pid: u16,
        hundredths: i16,
    },
    Point {
        index: usize,
        curve: u16,
        point: u16,
        hundredths: u16,
    },
    SharedPoint {
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
        curve: u16,
        point: u16,
        hundredths: u16,
    },
    PointTemperature {
        index: usize,
        curve: u16,
        point: u16,
        hundredths: u16,
    },
    SharedPointTemperature {
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
        curve: u16,
        point: u16,
        hundredths: u16,
    },
    Software {
        index: usize,
        fallback: i16,
        timeout: u16,
    },
    Start {
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
        curve: u16,
        hundredths: i16,
    },
    Source {
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
        curve: u16,
        from: u16,
        to: u16,
    },
}

pub fn change_unconfirmed() -> String {
    tr("The aquaero change is unconfirmed. Check cooling and read the settings again.")
}

/// How many statuses, one a second, may pass before a loaded profile shows.
const PROFILE_STATUSES: usize = 10;

trait FanPort {
    fn fresh_status(&mut self, expected: Status) -> Result<Readings, Error>;
    fn settings_once(&mut self) -> Result<Settings, Error>;
    fn send_once(&mut self, report: &[u8], check: impl FnMut() -> io::Result<()>)
    -> io::Result<()>;
    fn command_once(
        &mut self,
        command: [u8; COMMAND_REPORT_LEN],
        check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()>;
}

impl FanPort for Aquaero {
    fn fresh_status(&mut self, expected: Status) -> Result<Readings, Error> {
        self.check_writable()?;
        let until = Instant::now() + Duration::from_millis(2500);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.hid.read_input_report(Duration::ZERO)? {
                None => return Ok(Readings::from_report(&self.read_status_report(left)?)?),
                Some(report) if report.is_empty() => break,
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => {
                    let queued = Readings::from_report(&report)?;
                    if queued.status != expected {
                        return Ok(queued);
                    }
                }
                Some(_) => {}
            }
        }
        Err(Error::NoStatus)
    }

    fn settings_once(&mut self) -> Result<Settings, Error> {
        let report = self
            .hid
            .get_feature_report_once(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?;
        Ok(Settings::from_report(&report)?)
    }

    fn send_once(
        &mut self,
        report: &[u8],
        check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        self.hid.set_feature_report_once(report, check)
    }

    fn command_once(
        &mut self,
        command: [u8; COMMAND_REPORT_LEN],
        check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        self.hid.write_checked_output_report(&command, check)
    }
}

pub fn settings_changed() -> String {
    tr("The aquaero or its settings changed. Read the settings again.")
}

fn save(
    port: &mut impl FanPort,
    status: Status,
    written: &Settings,
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    unchanged(port, status, written, &check)?;
    command(port, aquaero::SAVE_SETTINGS, &check).map_err(|e| e.to_string())
}

/// Returns the reading that came with the comparison.
fn unchanged(
    port: &mut impl FanPort,
    status: Status,
    shown: &Settings,
    check: &impl Fn() -> Result<(), String>,
) -> Result<Readings, String> {
    check()?;
    let readings = port.fresh_status(status).map_err(|e| e.to_string())?;
    if readings.status != status || port.settings_once().map_err(|e| e.to_string())? != *shown {
        return Err(settings_changed());
    }
    Ok(readings)
}

fn command(
    port: &mut impl FanPort,
    command: [u8; COMMAND_REPORT_LEN],
    check: &impl Fn() -> Result<(), String>,
) -> io::Result<()> {
    port.command_once(command, || {
        check().map_err(|message| io::Error::other(hidraw::Unsent(message)))
    })
}

fn only_a_6(status: Status) -> Result<(), String> {
    if status.writable_model().map_err(|e| e.to_string())? == Model::Aquaero6 {
        Ok(())
    } else {
        Err(tr("Coldplate can do this only on an aquaero 6."))
    }
}

/// Whether Coldplate can use this profile, counted from 1, of this aquaero.
pub fn check_profile(status: Status, profile: u8) -> Result<(), String> {
    only_a_6(status)?;
    if (1..=PROFILE_COUNT).contains(&profile) {
        Ok(())
    } else {
        Err(tr("The aquaero has no profile with this number."))
    }
}

fn save_profile(
    port: &mut impl FanPort,
    status: Status,
    shown: &Settings,
    profile: u8,
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    check_profile(status, profile)?;
    unchanged(port, status, shown, &check)?;
    command(port, aquaero::save_profile(profile), &check).map_err(|e| e.to_string())
}

fn load_profile(
    port: &mut impl FanPort,
    status: Status,
    shown: &Settings,
    profile: u8,
    ready: impl Fn(bool) -> Result<(), String>,
    last: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    check_profile(status, profile)?;
    let before = unchanged(port, status, shown, &|| ready(false))?;
    ready(false)?;
    last()?;
    command(port, aquaero::load_profile(profile), &|| ready(true)).map_err(|e| {
        if hidraw::sent_nothing(&e) {
            e.to_string()
        } else {
            unconfirmed(e)
        }
    })?;
    Ok(before.profile == profile - 1)
}

fn unconfirmed(reason: impl std::fmt::Display) -> String {
    // i18n: {0} is the reason
    trf(
        "The aquaero was told to load the profile, but it is not known whether it did. Check cooling and read the settings again. {0}",
        &[&reason],
    )
}

fn loaded_profile(
    port: &mut impl FanPort,
    status: Status,
    profile: u8,
    active: bool,
    check: impl Fn() -> Result<(), String>,
) -> Result<(Settings, Readings), String> {
    // The status comes once a second. If this profile was active before, its number tells nothing,
    // so the second status after the command counts.
    let known = usize::from(active);
    for turn in 0..PROFILE_STATUSES {
        let readings = port.fresh_status(status).map_err(unconfirmed)?;
        if readings.status != status {
            return Err(unconfirmed(settings_changed()));
        }
        if readings.profile == profile - 1 && turn >= known {
            let settings = port.settings_once().map_err(unconfirmed)?;
            check().map_err(unconfirmed)?;
            return Ok((settings, readings));
        }
    }
    Err(unconfirmed(tr("It still shows another profile.")))
}

fn set_clock(
    port: &mut impl FanPort,
    status: Status,
    now: impl Fn() -> u64,
    check: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    only_a_6(status)?;
    check()?;
    let readings = port.fresh_status(status).map_err(|e| e.to_string())?;
    if readings.status != status {
        return Err(settings_changed());
    }
    let clock = aquaero::set_clock(now())
        .ok_or_else(|| tr("This computer's clock is wrong, so the aquaero's was not set."))?;
    command(port, clock, &check).map_err(|e| e.to_string())
}

fn writable(status: Status, before: &Settings) -> Result<(Model, Controls), String> {
    let model = status.writable_model().map_err(|e| e.to_string())?;
    let controls = before
        .controls()
        .filter(|_| status.firmware >= FIRST_RUNNING)
        .ok_or_else(|| tr("Coldplate cannot write these aquaero settings."))?;
    Ok((model, controls))
}

fn change_fan(
    port: &mut impl FanPort,
    status: Status,
    before: &Settings,
    change: FanChange,
    backup: impl FnOnce(&Settings) -> Result<(), String>,
    check: impl Fn(Option<usize>, bool) -> Result<(), String>,
) -> Result<Settings, String> {
    let (model, controls) = writable(status, before)?;
    let after = match change {
        FanChange::Mode { index, mode } => {
            if !model.can_pwm(index) {
                return Err(tr(
                    "Coldplate cannot change the mode of this aquaero output.",
                ));
            }
            let after = before
                .with_modes(&[(index, mode)], model)
                .map_err(|e| e.to_string())?;
            if after == *before {
                return Err(tr("This aquaero output already uses that mode."));
            }
            after
        }
        FanChange::Assignment { index, from, to } => before
            .with_fan_assignment(model, index, from, to)
            .map_err(|e| e.to_string())?,
        FanChange::SharedAssignment {
            index,
            from,
            to,
            from_outputs,
            to_outputs,
        } => before
            .with_shared_fan_assignment(model, index, from, to, from_outputs, to_outputs)
            .map_err(|e| e.to_string())?,
        FanChange::Controller { index, from, to } => before
            .with_fan_controller(model, index, from, to)
            .map_err(|e| e.to_string())?,
        FanChange::Preset {
            index,
            preset,
            hundredths,
        } => before
            .with_fan_preset(model, index, preset, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::SharedPreset {
            outputs,
            aquabus,
            preset,
            hundredths,
        } => before
            .with_group_preset(model, Group { outputs, aquabus }, preset, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::Target {
            index,
            pid,
            hundredths,
        } => before
            .with_fan_target(model, index, pid, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::SharedTarget {
            outputs,
            aquabus,
            pid,
            hundredths,
        } => before
            .with_group_target(model, Group { outputs, aquabus }, pid, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::Point {
            index,
            curve,
            point,
            hundredths,
        } => before
            .with_fan_point(model, index, curve, point, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::SharedPoint {
            outputs,
            aquabus,
            curve,
            point,
            hundredths,
        } => before
            .with_group_point(model, Group { outputs, aquabus }, curve, point, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::PointTemperature {
            index,
            curve,
            point,
            hundredths,
        } => before
            .with_fan_point_temperature(model, index, curve, point, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::SharedPointTemperature {
            outputs,
            aquabus,
            curve,
            point,
            hundredths,
        } => before
            .with_group_point_temperature(
                model,
                Group { outputs, aquabus },
                curve,
                point,
                hundredths,
            )
            .map_err(|e| e.to_string())?,
        FanChange::Software {
            index,
            fallback,
            timeout,
        } => before
            .with_software_sensor(model, index, fallback, timeout)
            .map_err(|e| e.to_string())?,
        FanChange::Start {
            outputs,
            aquabus,
            curve,
            hundredths,
        } => before
            .with_curve_start(model, Group { outputs, aquabus }, curve, hundredths)
            .map_err(|e| e.to_string())?,
        FanChange::Source {
            outputs,
            aquabus,
            curve,
            from,
            to,
        } => before
            .with_curve_source(model, Group { outputs, aquabus }, curve, from, to)
            .map_err(|e| e.to_string())?,
    };
    let input = match change {
        FanChange::Target { pid, .. } | FanChange::SharedTarget { pid, .. } => {
            Some(usize::from(controls.targets[usize::from(pid - 1)].source))
        }
        FanChange::SharedPoint {
            outputs, aquabus, ..
        }
        | FanChange::SharedPointTemperature {
            outputs, aquabus, ..
        }
        | FanChange::Start {
            outputs, aquabus, ..
        }
        | FanChange::Source {
            outputs, aquabus, ..
        } if !outputs.contains(&true) && !aquabus.contains(&true) => None,
        FanChange::Point { curve, .. }
        | FanChange::SharedPoint { curve, .. }
        | FanChange::PointTemperature { curve, .. }
        | FanChange::SharedPointTemperature { curve, .. }
        | FanChange::Start { curve, .. } => {
            Some(usize::from(controls.curves[usize::from(curve - 1)].source))
        }
        FanChange::Source { to, .. } => Some(usize::from(to)),
        FanChange::Controller { to, .. } => match to {
            CONTROLLER_PID..CONTROLLER_TWO_POINT => Some(usize::from(
                controls.targets[usize::from(to - CONTROLLER_PID)].source,
            )),
            CONTROLLER_CURVE..CONTROLLER_PRESET => Some(usize::from(
                controls.curves[usize::from(to - CONTROLLER_CURVE)].source,
            )),
            _ => None,
        },
        FanChange::Mode { .. }
        | FanChange::Assignment { .. }
        | FanChange::SharedAssignment { .. }
        | FanChange::Preset { .. }
        | FanChange::SharedPreset { .. }
        | FanChange::Software { .. } => None,
    };
    let input = input.filter(|&source| source != usize::from(NO_SOURCE));
    write(
        port,
        status,
        before,
        &after,
        input.as_slice(),
        backup,
        check,
    )
}

fn write(
    port: &mut impl FanPort,
    status: Status,
    before: &Settings,
    after: &Settings,
    inputs: &[usize],
    backup: impl FnOnce(&Settings) -> Result<(), String>,
    check: impl Fn(Option<usize>, bool) -> Result<(), String>,
) -> Result<Settings, String> {
    let mut preflight = || {
        check(None, false)?;
        let readings = port.fresh_status(status).map_err(|e| e.to_string())?;
        if readings.status != status || port.settings_once().map_err(|e| e.to_string())? != *before
        {
            return Err(settings_changed());
        }
        let sources = readings.sources();
        if inputs
            .iter()
            .any(|&i| sources.get(i).copied().flatten().is_none())
        {
            return Err(SettingsError::TargetMissing.to_string());
        }
        check(None, false)
    };
    preflight()?;
    backup(after)?;
    preflight()?;
    let unconfirmed = |reason: String| format!("{} {reason}", change_unconfirmed());
    port.send_once(after.as_report(), || {
        let checked = match inputs {
            [] => check(None, false),
            inputs => inputs.iter().try_for_each(|&i| check(Some(i), false)),
        };
        checked.map_err(|message| io::Error::other(hidraw::Unsent(message)))
    })
    .map_err(|e| {
        if hidraw::sent_nothing(&e) {
            e.to_string()
        } else {
            unconfirmed(e.to_string())
        }
    })?;
    let stored = port
        .settings_once()
        .map_err(|e| unconfirmed(e.to_string()))?;
    if stored != *after {
        return Err(unconfirmed(tr(
            "The settings read back differ from the write.",
        )));
    }
    check(None, true).map_err(unconfirmed)?;
    Ok(stored)
}

#[cfg(test)]
mod tests;
