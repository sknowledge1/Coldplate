use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use coldplate_i18n::tr;
use coldplate_proto::aquaero::{
    self, AQUABUS_FAN_COUNT, CONTROLLER_CURVE, CONTROLLER_PID, CONTROLLER_PRESET,
    CONTROLLER_TWO_POINT, Group, OUTPUT_COUNT, OutputMode, Readings, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_REPORT_ID, Settings, SettingsError, Status, USB_INTERFACE,
    USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::versions::FIRST_RUNNING;

use crate::hidraw::{self, Hidraw};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Settings(SettingsError),
    NoStatus,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            // i18n: error reason
            Self::NoStatus => f.write_str(&tr("the aquaero sent no status report in time")),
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
        && interface_number(&found.usb_interface) == Some(USB_INTERFACE)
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

fn read_status_report(hid: &mut Hidraw, timeout: Duration) -> Result<Vec<u8>, Error> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::NoStatus);
        }
        match hid.read_input_report(left)? {
            Some(report) if report.first() == Some(&STATUS_REPORT_ID) => return Ok(report),
            Some(_) => {}
            None => return Err(Error::NoStatus),
        }
    }
}

pub struct AquaeroListener {
    hid: Hidraw,
}

impl AquaeroListener {
    pub fn find() -> io::Result<Vec<(String, PathBuf)>> {
        Ok(reachable()?
            .into_iter()
            .filter_map(|found| Some((found.serial, found.node?)))
            .collect())
    }

    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_for_service(path, false)?,
        })
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        read_status_report(&mut self.hid, timeout)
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

    pub fn open_read_write(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_direct(path)?,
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

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        let report = self.read_status_report(timeout)?;
        Ok(Status::from_report(&report)?)
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        read_status_report(&mut self.hid, timeout)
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
        check: impl Fn(Option<usize>) -> Result<(), String>,
    ) -> Result<Settings, String> {
        self.hid.hold().map_err(|e| e.to_string())?;
        change_fan(self, status, before, change, backup, check)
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
}

pub fn change_unconfirmed() -> String {
    tr("The aquaero change is unconfirmed. Check cooling and read the settings again.")
}

trait FanPort {
    fn fresh_status(&mut self, expected: Status) -> Result<Readings, Error>;
    fn settings_once(&mut self) -> Result<Settings, Error>;
    fn send_once(&mut self, report: &[u8], check: impl FnMut() -> io::Result<()>)
    -> io::Result<()>;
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
}

fn change_fan(
    port: &mut impl FanPort,
    status: Status,
    before: &Settings,
    change: FanChange,
    backup: impl FnOnce(&Settings) -> Result<(), String>,
    check: impl Fn(Option<usize>) -> Result<(), String>,
) -> Result<Settings, String> {
    let model = status.writable_model().map_err(|e| e.to_string())?;
    let Some(controls) = before
        .controls()
        .filter(|_| status.firmware >= FIRST_RUNNING)
    else {
        return Err(tr("Coldplate cannot write these aquaero settings."));
    };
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
    };
    let input = match change {
        FanChange::Target { pid, .. } | FanChange::SharedTarget { pid, .. } => {
            Some(usize::from(controls.targets[usize::from(pid - 1)].source))
        }
        FanChange::Point { curve, .. }
        | FanChange::SharedPoint { curve, .. }
        | FanChange::PointTemperature { curve, .. }
        | FanChange::SharedPointTemperature { curve, .. } => {
            Some(usize::from(controls.curves[usize::from(curve - 1)].source))
        }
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
        | FanChange::SharedPreset { .. } => None,
    };
    let mut preflight = || {
        check(None)?;
        let readings = port.fresh_status(status).map_err(|e| e.to_string())?;
        if readings.status != status || port.settings_once().map_err(|e| e.to_string())? != *before
        {
            return Err(tr(
                "The aquaero or its settings changed. Read the settings again.",
            ));
        }
        if input.is_some_and(|i| readings.sources().get(i).copied().flatten().is_none()) {
            return Err(SettingsError::TargetMissing.to_string());
        }
        check(None)
    };
    preflight()?;
    backup(&after)?;
    preflight()?;
    let unconfirmed = |reason: String| format!("{} {reason}", change_unconfirmed());
    let mut attempted = false;
    port.send_once(after.as_report(), || {
        check(input).map_err(io::Error::other)?;
        attempted = true;
        Ok(())
    })
    .map_err(|e| {
        if attempted {
            unconfirmed(e.to_string())
        } else {
            e.to_string()
        }
    })?;
    let stored = port
        .settings_once()
        .map_err(|e| unconfirmed(e.to_string()))?;
    if stored != after {
        return Err(unconfirmed(tr(
            "The settings read back differ from the write.",
        )));
    }
    check(None).map_err(unconfirmed)?;
    Ok(stored)
}

pub use crate::hidraw::interface_number;

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use coldplate_proto::aquaero::STRUCTURE_VERSION;

    use super::*;

    struct StandIn {
        statuses: VecDeque<Readings>,
        reads: VecDeque<Settings>,
        writes: Vec<Vec<u8>>,
        refuse: bool,
    }

    impl FanPort for StandIn {
        fn fresh_status(&mut self, _: Status) -> Result<Readings, Error> {
            self.statuses.pop_front().ok_or(Error::NoStatus)
        }

        fn settings_once(&mut self) -> Result<Settings, Error> {
            self.reads
                .pop_front()
                .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut).into())
        }

        fn send_once(
            &mut self,
            report: &[u8],
            mut check: impl FnMut() -> io::Result<()>,
        ) -> io::Result<()> {
            check()?;
            self.writes.push(report.to_vec());
            if self.refuse {
                return Err(io::Error::from_raw_os_error(libc::EPIPE));
            }
            Ok(())
        }
    }

    fn readings(hardware: u16) -> Readings {
        let mut report = [0; 903];
        report[0] = STATUS_REPORT_ID;
        report[5..7].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        report[11..13].copy_from_slice(&2104u16.to_be_bytes());
        report[15..17].copy_from_slice(&hardware.to_be_bytes());
        Readings::from_report(&report).unwrap()
    }

    fn reviewed(hardware: u16, index: usize) -> (Status, Settings, StandIn) {
        let sample = readings(hardware);
        let mut report = [0x5a; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for offset in [539, 559, 579, 599] {
            report[offset] = 0;
        }
        let before = Settings::from_report(&report).unwrap();
        report[539 + 20 * index] = 2;
        let after = Settings::from_report(&report).unwrap();
        let port = StandIn {
            statuses: [sample; 2].into(),
            reads: [before.clone(), before.clone(), after].into(),
            writes: Vec::new(),
            refuse: false,
        };
        (sample.status, before, port)
    }

    #[test]
    fn a_reviewed_change_and_its_reverse_send_one_mode_byte_in_one_settings_report_each() {
        for (hardware, index) in [(5600, 3), (6000, 0), (6000, 1), (6000, 2), (6000, 3)] {
            let (status, before, mut port) = reviewed(hardware, index);
            let after = port.reads[2].clone();
            let stored = change_fan(
                &mut port,
                status,
                &before,
                FanChange::Mode {
                    index,
                    mode: OutputMode::Pwm,
                },
                |target| {
                    assert_eq!(target, &after);
                    Ok(())
                },
                |_| Ok(()),
            )
            .unwrap();
            assert_eq!(stored, after);
            assert_eq!(port.writes, [after.as_report()]);
            port.statuses = [readings(hardware); 2].into();
            port.reads = [after.clone(), after.clone(), before.clone()].into();
            let restored = change_fan(
                &mut port,
                status,
                &after,
                FanChange::Mode {
                    index,
                    mode: OutputMode::Dc,
                },
                |_| Ok(()),
                |_| Ok(()),
            )
            .unwrap();
            assert_eq!(restored, before);
            assert_eq!(port.writes, [after.as_report(), before.as_report()]);
        }
    }

    #[test]
    fn single_and_shared_pid_targets_require_a_live_input_through_the_write() {
        for hardware in [5600, 6000] {
            let (status, settings, mut port) = reviewed(hardware, 1);
            let mut raw = settings.as_report().to_vec();
            for i in 0..12 {
                raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
            }
            raw[0x230..0x232].copy_from_slice(&[0, 0x47]);
            raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[0x60C..0x610].copy_from_slice(&[0, 3, 0x0D, 0xAC]);
            let before = Settings::from_report(&raw).unwrap();
            raw[0x60E..0x610].copy_from_slice(&3759i16.to_be_bytes());
            let after = Settings::from_report(&raw).unwrap();
            let change = FanChange::Target {
                index: 1,
                pid: 8,
                hundredths: 3759,
            };
            check_input(status, &mut port, &before, &after, change);

            raw[0x258..0x25A].copy_from_slice(&[0, 0x47]);
            raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
            let after = Settings::from_report(&raw).unwrap();
            raw[0x60E..0x610].copy_from_slice(&3500i16.to_be_bytes());
            let before = Settings::from_report(&raw).unwrap();
            let shared = |hundredths| FanChange::SharedTarget {
                outputs: [false, true, false, true],
                aquabus: [false; AQUABUS_FAN_COUNT],
                pid: 8,
                hundredths,
            };
            check_input(status, &mut port, &before, &after, shared(3759));
            check_input(status, &mut port, &after, &before, shared(3500));
            check_report(status, &mut port, &before, &after, shared(3759));
            check_report(status, &mut port, &after, &before, shared(3500));
        }
    }

    #[test]
    fn targets_on_an_expansion_input_or_software_sensor_need_its_reading_through_the_write() {
        for (hardware, source) in [(5600, 0x0A), (6000, 0x0B), (6000, 0x10), (6000, 0x17)] {
            let (status, settings, mut port) = reviewed(hardware, 1);
            let mut raw = settings.as_report().to_vec();
            for i in 0..12 {
                raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
            }
            raw[0x230..0x232].copy_from_slice(&[0, 0x47]);
            raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[0x60C..0x60E].copy_from_slice(&(source as u16).to_be_bytes());
            raw[0x60E..0x610].copy_from_slice(&3500i16.to_be_bytes());
            let before = Settings::from_report(&raw).unwrap();
            raw[0x60E..0x610].copy_from_slice(&3759i16.to_be_bytes());
            let after = Settings::from_report(&raw).unwrap();
            let change = |hundredths| FanChange::Target {
                index: 1,
                pid: 8,
                hundredths,
            };
            check_source(status, &mut port, &before, &after, change(3759), source);
            check_source(status, &mut port, &after, &before, change(3500), source);
            check_report(status, &mut port, &before, &after, change(3759));
        }
    }

    #[test]
    fn single_and_shared_curve_edits_and_undo_require_a_live_input_through_the_write() {
        for hardware in [5600, 6000] {
            let (status, settings, mut port) = reviewed(hardware, 1);
            let mut raw = settings.as_report().to_vec();
            for i in 0..12 {
                raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
            }
            raw[0x230..0x232].copy_from_slice(&[0, 0x5B]);
            raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[0x6E8..0x6EC].copy_from_slice(&[0, 3, 0, 0]);
            for i in 0..16 {
                let word = (i as u16 * 600).to_be_bytes();
                raw[0x6EC + 2 * i..0x6EE + 2 * i].copy_from_slice(&word);
                raw[0x70C + 2 * i..0x70E + 2 * i].copy_from_slice(&word);
            }
            raw[0x72A..0x72C].copy_from_slice(&10_000u16.to_be_bytes());
            let outputs = [false, true, false, true];
            for shared in [false, true] {
                if shared {
                    raw[0x258..0x25A].copy_from_slice(&[0, 0x5B]);
                    raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
                }
                let before = Settings::from_report(&raw).unwrap();
                let power = |hundredths| {
                    if shared {
                        FanChange::SharedPoint {
                            outputs,
                            aquabus: [false; AQUABUS_FAN_COUNT],
                            curve: 4,
                            point: 15,
                            hundredths,
                        }
                    } else {
                        FanChange::Point {
                            index: 1,
                            curve: 4,
                            point: 15,
                            hundredths,
                        }
                    }
                };
                let temperature = |point, hundredths| {
                    if shared {
                        FanChange::SharedPointTemperature {
                            outputs,
                            aquabus: [false; AQUABUS_FAN_COUNT],
                            curve: 4,
                            point,
                            hundredths,
                        }
                    } else {
                        FanChange::PointTemperature {
                            index: 1,
                            curve: 4,
                            point,
                            hundredths,
                        }
                    }
                };
                for (offset, value, apply, undo) in [
                    (0x728, 8401u16, power(8401), power(8400)),
                    (0x708, 8529, temperature(15, 8529), temperature(15, 8400)),
                    (0x70A, 8440, temperature(16, 8440), temperature(16, 9000)),
                ] {
                    let mut expected = raw.clone();
                    expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                    let after = Settings::from_report(&expected).unwrap();
                    for (from, to, change) in [(&before, &after, apply), (&after, &before, undo)] {
                        check_input(status, &mut port, from, to, change);
                        check_report(status, &mut port, from, to, change);
                    }
                }
            }
        }
    }

    fn check_input(
        status: Status,
        port: &mut StandIn,
        before: &Settings,
        after: &Settings,
        change: FanChange,
    ) {
        check_source(status, port, before, after, change, 3);
    }

    fn check_source(
        status: Status,
        port: &mut StandIn,
        before: &Settings,
        after: &Settings,
        change: FanChange,
        source: usize,
    ) {
        let hardware = status.hardware;
        for missing in [Some(0), Some(1), Some(2), None] {
            port.writes.clear();
            port.statuses = [readings(hardware); 2].into();
            if let Some(i @ 0..=1) = missing {
                let mut report = readings(hardware).to_report(status.firmware, hardware);
                let at = 0x65 + 2 * source;
                report[at..at + 2].copy_from_slice(&[0x7F, 0xFF]);
                port.statuses[i] = Readings::from_report(&report).unwrap();
            }
            port.reads = [before.clone(), before.clone(), after.clone()].into();
            let mut backed_up = false;
            let result = change_fan(
                port,
                status,
                before,
                change,
                |target| {
                    assert_eq!(target, after);
                    backed_up = true;
                    Ok(())
                },
                |input| {
                    if let Some(index) = input {
                        assert_eq!(index, source);
                        if missing == Some(2) {
                            return Err(SettingsError::TargetMissing.to_string());
                        }
                    }
                    Ok(())
                },
            );
            assert_eq!(backed_up, missing != Some(0));
            if missing.is_some() {
                assert_eq!(result, Err(SettingsError::TargetMissing.to_string()));
                assert!(port.writes.is_empty());
            } else {
                assert_eq!(result, Ok(after.clone()));
                assert_eq!(port.writes, [after.as_report()]);
            }
        }
    }

    #[test]
    fn a_fan_assignment_and_its_inverse_send_one_reviewed_report_each() {
        for hardware in [5600, 6000] {
            let (status, settings, mut port) = reviewed(hardware, 3);
            let mut raw = settings.as_report().to_vec();
            for i in 0..12 {
                raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
            }
            raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[0x257..0x25A].copy_from_slice(&[2, 0, 0x68]);
            raw[0x574..0x576].copy_from_slice(&4000u16.to_be_bytes());
            raw[0x562..0x564].copy_from_slice(&4000u16.to_be_bytes());
            let before = Settings::from_report(&raw).unwrap();
            raw[0x258..0x25A].copy_from_slice(&[0, 0x5F]);
            let after = Settings::from_report(&raw).unwrap();
            let change = |from, to| FanChange::Assignment { index: 3, from, to };
            check_report(status, &mut port, &before, &after, change(13, 4));
            check_report(status, &mut port, &after, &before, change(4, 13));

            raw[0x210..0x214].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[0x21C..0x21E].copy_from_slice(&[0, 0x68]);
            let after = Settings::from_report(&raw).unwrap();
            raw[0x258..0x25A].copy_from_slice(&[0, 0x68]);
            let before = Settings::from_report(&raw).unwrap();
            let split = FanChange::SharedAssignment {
                index: 3,
                from: 13,
                to: 4,
                from_outputs: [true, false, false, true],
                to_outputs: [false; 4],
            };
            let join = FanChange::SharedAssignment {
                index: 3,
                from: 4,
                to: 13,
                from_outputs: [false, false, false, true],
                to_outputs: [true, false, false, false],
            };
            check_report(status, &mut port, &before, &after, split);
            check_report(status, &mut port, &after, &before, join);
        }
    }

    #[test]
    fn a_fan_moves_to_a_curve_or_pid_and_back_in_one_reviewed_report_each() {
        for hardware in [5600, 6000] {
            let (status, settings, mut port) = reviewed(hardware, 2);
            let mut raw = settings.as_report().to_vec();
            for i in 0..12 {
                raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
            }
            raw[0x238..0x23C].copy_from_slice(&[0, 0, 0x27, 0x10]);
            raw[0x244..0x246].copy_from_slice(&[0, 0x60]);
            raw[0x564..0x566].copy_from_slice(&4000u16.to_be_bytes());
            raw[0x5AC..0x5B0].copy_from_slice(&[0, 0x11, 0x0D, 0xAC]);
            let curve = 0x61C + 2 * 68;
            raw[curve..curve + 4].copy_from_slice(&[0, 0x0A, 0x0B, 0xB8]);
            for i in 0..16 {
                let at = curve + 4 + 2 * i;
                raw[at..at + 2].copy_from_slice(&(2000 + 400 * i as u16).to_be_bytes());
                let power = if i == 15 { 10_000 } else { 600 * i as u16 };
                raw[at + 32..at + 34].copy_from_slice(&power.to_be_bytes());
            }
            let on_preset = Settings::from_report(&raw).unwrap();
            raw[0x244..0x246].copy_from_slice(&[0, 0x5A]);
            let on_curve = Settings::from_report(&raw).unwrap();
            raw[0x244..0x246].copy_from_slice(&[0, 0x41]);
            let on_pid = Settings::from_report(&raw).unwrap();
            let change = |from, to| FanChange::Controller { index: 2, from, to };
            check_source(
                status,
                &mut port,
                &on_preset,
                &on_curve,
                change(0x60, 0x5A),
                0x0A,
            );
            check_source(
                status,
                &mut port,
                &on_curve,
                &on_pid,
                change(0x5A, 0x41),
                0x11,
            );
            check_report(status, &mut port, &on_pid, &on_preset, change(0x41, 0x60));
            check_report(status, &mut port, &on_curve, &on_preset, change(0x5A, 0x60));
        }
    }

    #[test]
    fn a_preset_sends_only_the_reviewed_word_once_and_checks_the_whole_reply() {
        let (status, bytes, mut port) = reviewed(5600, 1);
        let mut raw = bytes.as_report().to_vec();
        for i in 0..12 {
            raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
        }
        raw[0x230..0x232].copy_from_slice(&0x005Eu16.to_be_bytes());
        raw[0x224..0x228].copy_from_slice(&[0, 0, 0x27, 0x10]);
        raw[0x560..0x562].copy_from_slice(&4000u16.to_be_bytes());
        let before = Settings::from_report(&raw).unwrap();
        raw[0x560..0x562].copy_from_slice(&6150u16.to_be_bytes());
        let after = Settings::from_report(&raw).unwrap();
        let change = FanChange::Preset {
            index: 1,
            preset: 3,
            hundredths: 6150,
        };
        check_report(status, &mut port, &before, &after, change);

        raw[0x258..0x25A].copy_from_slice(&0x005Eu16.to_be_bytes());
        raw[0x24C..0x250].copy_from_slice(&[0, 0, 0x27, 0x10]);
        let after = Settings::from_report(&raw).unwrap();
        raw[0x560..0x562].copy_from_slice(&4000u16.to_be_bytes());
        let before = Settings::from_report(&raw).unwrap();
        let shared = |hundredths| FanChange::SharedPreset {
            outputs: [false, true, false, true],
            aquabus: [false; AQUABUS_FAN_COUNT],
            preset: 3,
            hundredths,
        };
        for hardware in [5600, 6000] {
            let status = readings(hardware).status;
            check_report(status, &mut port, &before, &after, shared(6150));
            check_report(status, &mut port, &after, &before, shared(4000));
        }
    }

    #[test]
    fn aquabus_groups_send_one_reviewed_word_and_need_their_source_through_the_write() {
        for hardware in [5600, 6000] {
            let (status, settings, mut port) = reviewed(hardware, 1);
            let mut raw = settings.as_report().to_vec();
            for i in 0..12 {
                raw[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
            }
            for (slot, id) in [(5, 0x59u16), (6, 0x59), (7, 0x59), (8, 0x41)] {
                let block = 0x20C + 20 * (slot - 1);
                raw[block + 4..block + 8].copy_from_slice(&[0, 0, 0x27, 0x10]);
                raw[block + 0x0F] = 2;
                raw[block + 0x10..block + 0x12].copy_from_slice(&u16::to_be_bytes(id));
            }
            raw[0x5AC..0x5B0].copy_from_slice(&[0, 0x11, 0x05, 0x14]);
            let curve = 0x61C + 68;
            raw[curve..curve + 4].copy_from_slice(&[0, 0x15, 0, 0]);
            for i in 0..16 {
                let level = if i == 15 {
                    10_000
                } else {
                    2000 + 500 * i as u16
                };
                raw[curve + 4 + 2 * i..curve + 6 + 2 * i].copy_from_slice(&level.to_be_bytes());
                raw[curve + 36 + 2 * i..curve + 38 + 2 * i].copy_from_slice(&level.to_be_bytes());
            }
            let before = Settings::from_report(&raw).unwrap();
            let slots = |list: &[usize]| std::array::from_fn(|i| list.contains(&(i + 5)));
            let point = |aquabus, hundredths| FanChange::SharedPoint {
                outputs: [false; OUTPUT_COUNT],
                aquabus,
                curve: 2,
                point: 5,
                hundredths,
            };
            raw[curve + 44..curve + 46].copy_from_slice(&4200u16.to_be_bytes());
            let after = Settings::from_report(&raw).unwrap();
            check_source(
                status,
                &mut port,
                &before,
                &after,
                point(slots(&[5, 6, 7]), 4200),
                0x15,
            );
            check_report(
                status,
                &mut port,
                &after,
                &before,
                point(slots(&[5, 6, 7]), 4000),
            );

            let target = |hundredths| FanChange::SharedTarget {
                outputs: [false; OUTPUT_COUNT],
                aquabus: slots(&[8]),
                pid: 2,
                hundredths,
            };
            raw[0x5AE..0x5B0].copy_from_slice(&1500i16.to_be_bytes());
            let raised = Settings::from_report(&raw).unwrap();
            check_source(status, &mut port, &after, &raised, target(1500), 0x11);
            check_report(status, &mut port, &raised, &after, target(1300));

            raw[0x20C + 20 * 6 + 0x0F] = 1;
            let speed = Settings::from_report(&raw).unwrap();
            for (from, change, problem) in [
                (
                    &before,
                    point(slots(&[5, 6]), 4200),
                    SettingsError::AquabusAssignment,
                ),
                (
                    &before,
                    point(slots(&[5, 6, 7, 8]), 4200),
                    SettingsError::AquabusAssignment,
                ),
                (
                    &speed,
                    point(slots(&[5, 6, 7]), 4300),
                    SettingsError::AquabusSlot,
                ),
            ] {
                port.writes.clear();
                port.statuses = [readings(hardware); 2].into();
                port.reads = [from.clone(), from.clone()].into();
                let result = change_fan(
                    &mut port,
                    status,
                    from,
                    change,
                    |_| Err("no backup".to_owned()),
                    |_| Ok(()),
                );
                assert_eq!(result, Err(problem.to_string()));
                assert!(port.writes.is_empty());
            }
        }
    }

    fn check_report(
        status: Status,
        port: &mut StandIn,
        before: &Settings,
        after: &Settings,
        change: FanChange,
    ) {
        for fault in [None, Some(0), Some(1), Some(2)] {
            port.statuses = [readings(status.hardware); 2].into();
            port.reads = [before.clone(), before.clone(), after.clone()].into();
            port.writes.clear();
            if let Some(n) = fault {
                alter(&mut port.reads[n], 3);
            }
            let result = change_fan(
                port,
                status,
                before,
                change,
                |target| {
                    assert_eq!(target, after);
                    Ok(())
                },
                |_| Ok(()),
            );
            if matches!(fault, Some(0 | 1)) {
                assert!(result.is_err() && port.writes.is_empty());
            } else {
                assert_eq!(port.writes, [after.as_report()]);
                if fault.is_none() {
                    assert_eq!(result, Ok(after.clone()));
                } else {
                    assert!(result.unwrap_err().starts_with(&change_unconfirmed()));
                }
            }
        }
    }

    fn alter(settings: &mut Settings, offset: usize) {
        let mut bytes = settings.as_report().to_vec();
        bytes[offset] ^= 1;
        *settings = Settings::from_report(&bytes).unwrap();
    }

    fn failed_change(
        prepare: impl FnOnce(&mut StandIn),
        backup: Result<(), String>,
    ) -> (String, usize) {
        let (status, before, mut port) = reviewed(6000, 1);
        prepare(&mut port);
        let error = change_fan(
            &mut port,
            status,
            &before,
            FanChange::Mode {
                index: 1,
                mode: OutputMode::Pwm,
            },
            |_| backup,
            |_| Ok(()),
        )
        .unwrap_err();
        (error, port.writes.len())
    }

    #[test]
    fn a_failed_backup_or_a_change_during_backup_prevents_a_mode_write() {
        let (_, sent) = failed_change(|_| {}, Err("backup failed".into()));
        assert_eq!(sent, 0);
        let blocked = |prepare: fn(&mut StandIn)| assert_eq!(failed_change(prepare, Ok(())).1, 0);
        blocked(|port| port.statuses[1].status.hardware = 5600);
        blocked(|port| port.statuses[1].status.firmware += 1);
        blocked(|port| alter(&mut port.reads[1], 3));
    }

    #[test]
    fn an_interrupted_write_or_missing_or_different_read_back_stays_unconfirmed() {
        let uncertain = |prepare: fn(&mut StandIn)| {
            let (error, sent) = failed_change(prepare, Ok(()));
            assert!(error.starts_with(&change_unconfirmed()));
            assert_eq!(sent, 1);
        };
        uncertain(|port| port.refuse = true);
        uncertain(|port| port.reads.truncate(2));
        uncertain(|port| alter(&mut port.reads[2], SETTINGS_REPORT_LEN - 1));
    }
}
