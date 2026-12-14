use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map::RandomState};
use std::hash::BuildHasher;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_device::aquaero::{Aquaero, AquaeroListener, Error, status_interface, unique_status};
use coldplate_device::hidraw;
use coldplate_ipc::aquaero::{Snapshot, check_status};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AquaeroStatus, Event, HostSensorInfo, Request};
use coldplate_proto::aquaero::{
    AMPLIFIER_COUNT, AQUABUS_SENSOR_COUNT, FAN_COUNT, FLOW_COUNT, PUMP_COUNT, Readings,
    SETTINGS_REPORT_LEN, SOFTWARE_SENSOR_COUNT, Settings, SettingsError, Status, TEMPERATURE_COUNT,
    USB_PRODUCT_ID, USB_VENDOR_ID, VIRTUAL_SENSOR_COUNT, check_writable, described_length,
};

pub use crate::readings::{AuxOutput, FanPart, PumpPart, Slot};
use crate::readings::{Source, SpeedInput, serial_id};
use crate::reviews::{Requests, Review};

mod edits;

const READ_WAIT: Duration = Duration::from_millis(200);
const STALE: Duration = Duration::from_secs(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

#[derive(Debug)]
struct Report {
    at: Instant,
    readings: Readings,
    connection: Arc<RandomState>,
}

impl Report {
    fn fresh(&self) -> bool {
        self.at.elapsed() <= STALE
    }
}

type Latest = Arc<Mutex<Option<Report>>>;
type Problem = Arc<Mutex<Option<String>>>;

pub fn folder_name() -> String {
    Source::aquaero().folder
}

pub fn info(slot: Slot) -> HostSensorInfo {
    Source::aquaero().info(slot)
}

pub fn usb_sensors(
    serial: &str,
    slots: impl Iterator<Item = Slot>,
) -> impl Iterator<Item = HostSensorInfo> {
    let source = Source::aquaero_usb(serial, "aquaero");
    slots.map(move |slot| source.info(slot))
}

fn slots() -> impl Iterator<Item = Slot> {
    (0..2 * TEMPERATURE_COUNT)
        .map(Slot::Temperature)
        .chain((0..SOFTWARE_SENSOR_COUNT).map(Slot::Software))
        .chain((0..VIRTUAL_SENSOR_COUNT).map(Slot::Virtual))
        .chain((0..AQUABUS_SENSOR_COUNT).map(Slot::Aquabus))
        .chain((0..AMPLIFIER_COUNT).map(Slot::Amplifier))
        .chain((0..FLOW_COUNT).map(Slot::Flow))
        .chain((0..FAN_COUNT).flat_map(|i| FanPart::ALL.map(|part| Slot::Fan(i, part))))
        .chain((0..PUMP_COUNT).flat_map(|i| {
            [PumpPart::Speed, PumpPart::Voltage, PumpPart::Current].map(|part| Slot::Pump(i, part))
        }))
        .chain((0..3).map(|i| Slot::Aux(AuxOutput::Led(i))))
        .chain([Slot::Aux(AuxOutput::Relay)])
        .chain((0..2).map(|i| Slot::Aux(AuxOutput::Power(i))))
}

pub fn slot(key: &str) -> Option<Slot> {
    static SLOTS: LazyLock<HashMap<String, Slot>> =
        LazyLock::new(|| slots().map(|slot| (slot.key(), slot)).collect());
    SLOTS.get(key).copied()
}

pub fn label(key: &str) -> Option<String> {
    slot(key).map(Slot::name)
}

pub fn present(readings: &Readings) -> Vec<Slot> {
    slots()
        .filter(|&slot| hundredths(readings, slot).is_some())
        .collect()
}

pub fn hundredths(readings: &Readings, slot: Slot) -> Option<i64> {
    let fan = |index: usize| readings.fans.get(index).copied().flatten();
    match slot {
        Slot::Temperature(index) => readings
            .temperatures
            .iter()
            .chain(&readings.expansion_temperatures)
            .nth(index)?
            .map(i64::from),
        Slot::Software(index) => readings.software_sensors.get(index)?.map(i64::from),
        Slot::Virtual(index) => readings.virtual_sensors.get(index)?.map(i64::from),
        Slot::Aquabus(index) => readings.aquabus_sensors.get(index)?.map(i64::from),
        Slot::Amplifier(index) => readings.amplifiers.get(index)?.map(i64::from),
        Slot::Flow(index) => readings
            .flows
            .get(index)?
            .map(|tenths| i64::from(tenths) * 10),
        Slot::Fan(index, part) => {
            let fan = fan(index)?;
            Some(part.hundredths(
                fan.rpm,
                fan.power_centipercent,
                fan.voltage_centivolts,
                fan.current_milliamps,
                fan.power_centiwatts,
            ))
        }
        Slot::Pump(index, PumpPart::Speed) => {
            Some(i64::from(readings.pumps.get(index)?.rpm?) * 100)
        }
        Slot::Pump(index, PumpPart::Voltage) => {
            readings.pumps.get(index)?.voltage_centivolts.map(i64::from)
        }
        Slot::Pump(index, PumpPart::Current) => {
            Some(i64::from(readings.pumps.get(index)?.current_milliamps?) * 100)
        }
        Slot::Aux(output) => {
            let raw = match output {
                AuxOutput::Led(index) => *readings.led_channels.get(index)?,
                AuxOutput::Relay => readings.relay,
                AuxOutput::Power(index) => *readings.power_outputs.get(index)?,
            };
            Some(i64::from(raw) * 100)
        }
        Slot::Supply | Slot::Firmware | Slot::Profile | Slot::Controller(_) => None,
    }
}

fn problem_line(problem: &str) -> String {
    // i18n: a line of the event log, also shown on an aquaero's page; {0} says what went wrong
    trf(
        "Coldplate cannot read the aquaero over USB ({0}). This does not affect the kernel driver.",
        &[&problem],
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Reading,
    Waiting,
    NoInterface,
    Ambiguous,
    Failed(String),
    Silent,
    Monitor,
    Off,
}

impl State {
    pub fn text(&self) -> String {
        match self {
            Self::Reading => String::new(),
            // i18n: on an aquaero's page, where its readings would be
            Self::Waiting => tr("Coldplate is waiting for the aquaero's first status report."),
            // i18n: reason in parentheses after "Coldplate cannot read the aquaero over USB"
            Self::NoInterface => problem_line(&tr(
                "the aquaero is connected, but its USB interface 2, which carries its status report, has no hidraw node",
            )),
            Self::Ambiguous => problem_line(&tr(
                "this aquaero needs a unique serial number and a single status interface",
            )),
            Self::Failed(problem) => problem_line(problem),
            // i18n: reason in parentheses after "Coldplate cannot read the aquaero over USB"
            Self::Silent => problem_line(&tr("it sent no status report in the last 10 s")),
            // i18n: on an aquaero's page, where its readings would be
            Self::Monitor => tr("Update the Coldplate window to see readings from this aquaero."),
            // i18n: on an aquaero's page, where its readings would be
            Self::Off => tr("Reading the aquaero over USB is switched off on the Service page."),
        }
    }
}

fn news(said: &mut Option<String>, problem: Option<String>) -> Option<String> {
    let problem = problem.filter(|problem| said.as_ref() != Some(problem))?;
    *said = Some(problem.clone());
    Some(problem)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Listener {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    fn start(found: hidraw::Found, latest: Latest, problem: Problem) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            let problem = Arc::clone(&problem);
            thread::Builder::new()
                .name("aquaero".to_string())
                .spawn(move || listen(&found, &stop, &latest, &problem))
        };
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                *lock(&problem) = Some(error.to_string());
                None
            }
        };
        Self { stop, thread }
    }

    fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn listen(found: &hidraw::Found, stop: &AtomicBool, latest: &Latest, problem: &Problem) {
    let Some(node) = found.node.as_ref() else {
        return;
    };
    let say = |what: String| {
        *lock(latest) = None;
        *lock(problem) = Some(what);
    };
    if !still_connected(found) {
        say(changed());
        return;
    }
    let mut device = match AquaeroListener::open(node) {
        Ok(device) => device,
        Err(error) => {
            say(hidraw::open_refused(
                node,
                &error,
                coldplate_ipc::udev::how_to_install_briefly,
            ));
            return;
        }
    };
    if !still_connected(found) {
        say(tr(
            "the selected aquaero changed while its status interface was opening",
        ));
        return;
    }
    while !stop.load(Ordering::Relaxed) {
        match device.read_status_report(READ_WAIT) {
            Ok(report) => match Readings::from_report(&report) {
                Ok(readings) if !stop.load(Ordering::Relaxed) => {
                    let mut latest = lock(latest);
                    let connection = latest
                        .take()
                        .filter(|r| r.fresh() && r.readings.status == readings.status)
                        .map_or_else(|| Arc::new(RandomState::new()), |r| r.connection);
                    *latest = Some(Report {
                        at: Instant::now(),
                        readings,
                        connection,
                    });
                }
                Ok(_) => return,
                Err(error) => say(error.to_string()),
            },
            Err(Error::NoStatus) => {}
            Err(error) => {
                // i18n: why the aquaero's own sensors cannot be read; {0} is a device file such as
                // i18n: /dev/hidraw3, {1} the system's error message
                say(trf("reading {0} failed: {1}", &[&node.display(), &error]));
                return;
            }
        }
    }
}

struct Followed {
    found: hidraw::Found,
    latest: Latest,
    problem: Problem,
    seen: BTreeSet<Slot>,
    listener: Option<Listener>,
    checked: Option<Instant>,
    sampled: Option<Instant>,
    said: Option<String>,
    failures: u32,
    retry: Instant,
    since: Instant,
    failing: Option<String>,
}

impl Followed {
    fn new(found: hidraw::Found) -> Self {
        Self {
            found,
            latest: Arc::default(),
            problem: Arc::default(),
            seen: BTreeSet::new(),
            listener: None,
            checked: None,
            sampled: None,
            said: None,
            failures: 0,
            retry: Instant::now(),
            since: Instant::now(),
            failing: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    primary: Option<String>,
    devices: BTreeMap<String, (State, Option<Status>)>,
    off: bool,
}

#[derive(Clone)]
struct SettingsRead {
    shown: Snapshot,
    settings: Settings,
    connection: Arc<RandomState>,
    access: Access,
    wrote: bool,
}

#[derive(Default)]
pub struct Watch {
    followed: BTreeMap<String, Followed>,
    primary: Option<String>,
    missing: BTreeMap<String, State>,
    settings: Requests<SettingsRead>,
    writer: Option<(u64, Arc<()>)>,
}

fn reachable(found: &hidraw::Found) -> bool {
    status_interface(found) && found.node.is_some()
}

pub(crate) fn for_display(nodes: &[hidraw::Found], found: &hidraw::Found) -> bool {
    found.product_id != USB_PRODUCT_ID
        || reachable(found)
        || !nodes
            .iter()
            .any(|f| reachable(f) && f.usb_device() == found.usb_device())
}

fn identified(serial: &str, problem: String) -> String {
    if serial.trim().is_empty() {
        return problem;
    }
    let name = Source::aquaero_usb(serial, "aquaero").name;
    format!("{name} · {problem}")
}

fn identifiable(nodes: &[hidraw::Found], found: &hidraw::Found) -> bool {
    unique_status(nodes, found)
        && !nodes.iter().any(|other| {
            reachable(other)
                && other.serial != found.serial
                && serial_id(&other.serial) == serial_id(&found.serial)
        })
}

fn selected(nodes: &[hidraw::Found]) -> Result<&hidraw::Found, State> {
    let first = nodes
        .iter()
        .filter(|f| reachable(f))
        .min_by_key(|f| &f.serial)
        .ok_or(State::NoInterface)?;
    identifiable(nodes, first)
        .then_some(first)
        .ok_or(State::Ambiguous)
}

fn still_connected(found: &hidraw::Found) -> bool {
    hidraw::nodes(USB_VENDOR_ID)
        .is_ok_and(|nodes| nodes.contains(found) && identifiable(&nodes, found))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Primary,
    ReadOnly,
}

impl Access {
    fn matches(self, found: &hidraw::Found) -> bool {
        hidraw::nodes(USB_VENDOR_ID).is_ok_and(|nodes| {
            let primary = selected(&nodes) == Ok(found);
            match self {
                Self::Primary => primary,
                Self::ReadOnly => !primary && nodes.contains(found) && identifiable(&nodes, found),
            }
        })
    }
}

fn changed() -> String {
    tr("The aquaero changed or stopped reporting. Wait for live readings and try again.")
}

fn check_connection(
    access: Access,
    found: &hidraw::Found,
    latest: &Latest,
    connection: &Arc<RandomState>,
) -> Result<[Option<i16>; 8], String> {
    if !access.matches(found) {
        return Err(changed());
    }
    lock(latest)
        .as_ref()
        .filter(|r| r.fresh() && Arc::ptr_eq(connection, &r.connection))
        .map(|r| r.readings.temperatures)
        .ok_or_else(changed)
}

fn read_settings(
    device: &mut Aquaero,
    status: Status,
    check: impl Fn() -> Result<(), String>,
) -> Result<(Settings, bool, [Option<i16>; 8]), String> {
    let descriptor = device.report_descriptor().map_err(|e| e.to_string())?;
    let length = described_length(&descriptor);
    if length != Some(SETTINGS_REPORT_LEN) {
        return Err(SettingsError::DescribedLength {
            expected: SETTINGS_REPORT_LEN,
            found: length,
        }
        .to_string());
    }
    let report = device
        .read_status_report(Duration::from_secs(3))
        .map_err(|e| e.to_string())?;
    let live = Readings::from_report(&report).map_err(|e| e.to_string())?;
    if live.status != status {
        return Err(changed());
    }
    check()?;
    let settings = device.read_settings().map_err(|e| e.to_string())?;
    check()?;
    Ok((
        settings,
        check_writable(&descriptor).is_ok(),
        live.temperatures,
    ))
}

impl Followed {
    fn check(&mut self, now: Instant) -> (bool, Option<String>) {
        let taken = lock(&self.problem).take();
        if taken.is_some() {
            self.failing.clone_from(&taken);
        }
        let problem = news(&mut self.said, taken);
        if self.listener.as_ref().is_some_and(Listener::finished) {
            self.listener = None;
            *lock(&self.latest) = None;
            let wait = FIRST_RETRY.saturating_mul(1 << self.failures.min(6));
            self.retry = now + wait.min(LONGEST_RETRY);
            self.failures = self.failures.saturating_add(1);
        }
        if self.listener.is_none() && now >= self.retry {
            self.listener = Some(Listener::start(
                self.found.clone(),
                Arc::clone(&self.latest),
                Arc::clone(&self.problem),
            ));
        }
        let mut grown = false;
        let latest = lock(&self.latest);
        if let Some(report) = latest.as_ref()
            && self.checked != Some(report.at)
        {
            self.checked = Some(report.at);
            self.failures = 0;
            self.failing = None;
            for slot in present(&report.readings) {
                grown |= self.seen.insert(slot);
            }
        }
        (grown, problem.map(|problem| State::Failed(problem).text()))
    }

    fn state(&self) -> (State, Option<Status>) {
        let status = lock(&self.latest)
            .as_ref()
            .filter(|r| r.fresh())
            .map(|r| r.readings.status);
        let state = match (status, &self.failing) {
            (Some(_), _) => State::Reading,
            (_, Some(problem)) => State::Failed(problem.clone()),
            _ if self.checked.is_none() && self.since.elapsed() <= STALE => State::Waiting,
            _ => State::Silent,
        };
        (state, status)
    }

    fn sample(
        &mut self,
        shared: bool,
        values: &mut Vec<Option<i64>>,
        speeds: &mut Vec<SpeedInput>,
    ) {
        let start = values.len();
        let latest = lock(&self.latest);
        let report = latest.as_ref().filter(|r| r.fresh());
        let at = report.map(|r| r.at);
        let fresh = at != self.sampled;
        self.sampled = at;
        for &slot in &self.seen {
            let value = report.and_then(|r| hundredths(&r.readings, slot));
            values.push(value);
            if matches!(
                slot,
                Slot::Fan(_, FanPart::Speed) | Slot::Pump(_, PumpPart::Speed)
            ) {
                let rpm = value
                    .filter(|_| fresh)
                    .and_then(|v| u32::try_from(v / 100).ok());
                speeds.push(SpeedInput::aquaero(
                    &self.found.serial,
                    &slot.key(),
                    rpm,
                    shared,
                ));
            }
        }
        if shared {
            values.extend_from_within(start..);
        }
    }
}

impl Shown {
    pub(crate) fn problems(&self, previous: &Self) -> impl Iterator<Item = String> {
        self.devices.iter().filter_map(|(serial, (state, _))| {
            if matches!(state, State::NoInterface | State::Ambiguous)
                && previous
                    .devices
                    .get(serial)
                    .is_none_or(|(old, _)| old != state)
            {
                Some(identified(serial, state.text()))
            } else {
                None
            }
        })
    }

    fn live(&self, serial: &str) -> Option<AquaeroStatus> {
        self.devices.get(serial)?.1.map(Into::into)
    }

    pub(crate) fn status(&self, serial: &str) -> Option<AquaeroStatus> {
        self.live(serial)
            .filter(|_| self.primary.as_deref() == Some(serial))
    }

    pub(crate) fn monitor(&self, serial: &str) -> Option<AquaeroStatus> {
        self.live(serial)
            .filter(|_| self.primary.as_deref() != Some(serial))
    }

    pub(crate) fn state(&self, serial: &str) -> State {
        if self.off {
            State::Off
        } else if self.monitor(serial).is_some() {
            State::Monitor
        } else {
            self.devices
                .get(serial)
                .map_or(State::NoInterface, |d| d.0.clone())
        }
    }
}

impl Watch {
    pub fn look(&mut self, nodes: &[hidraw::Found], devices: &[hidraw::Found], on: bool) -> bool {
        let primary = on.then(|| selected(nodes).ok()).flatten();
        let current = self.primary.as_ref().and_then(|s| self.followed.get(s));
        let changed = current.map(|f| &f.found) != primary;
        if changed {
            self.writer = None;
            self.settings.reviews.clear();
            let next = primary.and_then(|f| self.followed.get(&f.serial));
            for reader in [current, next].into_iter().flatten() {
                if let Some(report) = lock(&reader.latest).as_mut() {
                    report.connection = Arc::new(RandomState::new());
                }
            }
            self.primary = primary.map(|f| f.serial.clone());
        }
        let mut previous = std::mem::take(&mut self.followed);
        let mut removed = false;
        self.missing.clear();
        for found in nodes.iter().filter(|f| on && reachable(f)) {
            let serial = &found.serial;
            if !identifiable(nodes, found) {
                self.missing.insert(serial.clone(), State::Ambiguous);
                continue;
            }
            let reader = match previous.remove(serial) {
                Some(reader) if reader.found == *found => reader,
                old => {
                    removed |= old.is_some_and(|reader| !reader.seen.is_empty());
                    Followed::new(found.clone())
                }
            };
            self.followed.insert(serial.clone(), reader);
        }
        for found in devices
            .iter()
            .filter(|f| on && f.product_id == USB_PRODUCT_ID)
        {
            if !self.followed.contains_key(&found.serial) {
                self.missing
                    .entry(found.serial.clone())
                    .or_insert(State::NoInterface);
            }
        }
        changed || removed || previous.values().any(|f| !f.seen.is_empty())
    }

    pub fn check(&mut self, now: Instant) -> (bool, Vec<String>) {
        let mut problems = Vec::new();
        let mut grown = false;
        for (serial, reader) in &mut self.followed {
            let (added, problem) = reader.check(now);
            grown |= added;
            if let Some(problem) = problem {
                problems.push(identified(serial, problem));
            }
        }
        (grown, problems)
    }

    pub fn key(&self, on: bool) -> Shown {
        let devices = self
            .followed
            .iter()
            .map(|(serial, f)| (serial.clone(), f.state()))
            .chain(
                self.missing
                    .iter()
                    .map(|(serial, state)| (serial.clone(), (state.clone(), None))),
            )
            .collect();
        Shown {
            primary: self.primary.clone(),
            devices,
            off: !on,
        }
    }

    pub(crate) fn serial(&self) -> Option<&str> {
        self.primary.as_deref()
    }

    pub(crate) fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        let shared = self
            .primary
            .as_ref()
            .and_then(|s| self.followed.get(s))
            .into_iter()
            .flat_map(|f| f.seen.iter().copied().map(info));
        shared.chain(
            self.followed
                .iter()
                .flat_map(|(serial, f)| usb_sensors(serial, f.seen.iter().copied())),
        )
    }

    pub(crate) fn sample(&mut self, values: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for (serial, reader) in &mut self.followed {
            reader.sample(self.primary.as_ref() == Some(serial), values, speeds);
        }
    }

    pub(crate) fn settings(
        &mut self,
        client: u64,
        request: &Request,
        shown: &Shown,
        folder: &Path,
        stop: &Arc<AtomicBool>,
        connected: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let (serial, query, reviewed) = match request {
            Request::ReadAquaeroSettings { serial, query } => (serial, *query, None),
            Request::SetAquaeroAssignment {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedAssignment {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroMode {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedPreset {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroPreset {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedTarget {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroTarget {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroSharedPointTemperature {
                serial,
                query,
                edit,
            }
            | Request::SetAquaeroSharedPoint {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            Request::SetAquaeroPointTemperature {
                serial,
                query,
                edit,
            }
            | Request::SetAquaeroPoint {
                serial,
                query,
                edit,
            } => (serial, *query, Some(edit.review)),
            _ => return Err(changed()),
        };
        let (access, status) = if let Some(status) = shown.status(serial) {
            (Access::Primary, status)
        } else {
            let status = shown.monitor(serial).ok_or_else(changed)?;
            if reviewed.is_some() {
                return Err(tr("Coldplate can only read these aquaero settings."));
            }
            (Access::ReadOnly, status)
        };
        check_status(status)?;
        if self.settings.busy(serial) {
            return Err(tr(
                "This aquaero is busy. Wait for it to finish and read it again.",
            ));
        }
        let followed = self
            .followed
            .get(serial)
            .filter(|_| (self.primary.as_ref() == Some(serial)) == (access == Access::Primary))
            .ok_or_else(changed)?;
        let (status, connection) = lock(&followed.latest)
            .as_ref()
            .filter(|r| r.fresh() && AquaeroStatus::from(r.readings.status) == status)
            .map(|r| (r.readings.status, Arc::clone(&r.connection)))
            .ok_or_else(changed)?;
        let found = followed.found.clone();
        let latest = Arc::clone(&followed.latest);
        let review = self.settings.reviews.remove(&(client, serial.clone()));
        let write = if let Some(reviewed) = reviewed {
            if !connected.load(Ordering::Acquire) {
                return Err(changed());
            }
            let (_, old) = review
                .filter(|(query, old)| {
                    *query == reviewed
                        && old.snapshot.access == Access::Primary
                        && old.found == found
                        && old.snapshot.shown.status == status.into()
                        && Arc::ptr_eq(&old.snapshot.connection, &connection)
                })
                .ok_or_else(changed)?;
            let change = edits::checked(request, &old.snapshot.shown)?;
            self.settings.reviews.clear();
            let active = Arc::new(());
            let writer = Arc::downgrade(&active);
            self.writer = Some((client, active));
            Some((old.snapshot.settings, change, writer))
        } else {
            None
        };
        let folder = edits::folder(folder, serial, status);
        let stop = Arc::clone(stop);
        let wrote = write.is_some();
        self.settings
            .start(client, serial.clone(), query, wrote, move || {
                let check = || check_connection(access, &found, &latest, &connection);
                check()?;
                let node = found.node.as_ref().ok_or_else(changed)?;
                let mut device = if wrote {
                    Aquaero::open_read_write(node)
                } else {
                    Aquaero::open_read_only(node)
                }
                .map_err(|e| {
                    hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly)
                })?;
                check()?;
                let (settings, writable, temperatures) = if let Some((before, change, writer)) =
                    write
                {
                    let stored =
                        edits::change(&mut device, status, &before, change, &folder, |input| {
                            let temperatures = check()?;
                            if input.is_some_and(|i| temperatures[i].is_none()) {
                                return Err(SettingsError::TargetMissing.to_string());
                            }
                            if writer.strong_count() == 0
                                || stop.load(Ordering::Relaxed)
                                || !connected.load(Ordering::Acquire)
                            {
                                return Err(changed());
                            }
                            Ok(())
                        })?;
                    let temperatures = check().map_err(|_| edits::uncertain())?;
                    (stored, true, temperatures)
                } else {
                    read_settings(&mut device, status, || check().map(|_| ()))?
                };
                let mut snapshot = Snapshot::read(status.into(), &settings)?;
                snapshot.temperatures = Some(temperatures);
                if access == Access::Primary {
                    snapshot.writable = writable;
                    snapshot.revision = Some(connection.hash_one(settings.as_report()));
                    if writable {
                        edits::previous(&folder, &settings, status, &mut snapshot);
                    }
                }
                Ok(Review {
                    found,
                    snapshot: SettingsRead {
                        shown: snapshot,
                        settings,
                        connection,
                        access,
                        wrote,
                    },
                })
            })
    }

    pub(crate) fn answers(&mut self, on: bool) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.settings.answers_if(
            &mut answers,
            |serial, query, result| {
                let result = result.and_then(|read| {
                    if let Some(followed) = self.followed.get(&serial)
                        && on
                        && (self.primary.as_ref() == Some(&serial))
                            == (read.access == Access::Primary)
                        && check_connection(
                            read.access,
                            &followed.found,
                            &followed.latest,
                            &read.connection,
                        )
                        .is_ok()
                    {
                        Ok(Box::new(read.shown))
                    } else if read.wrote {
                        Err(edits::uncertain())
                    } else {
                        Err(changed())
                    }
                });
                Event::AquaeroSettings {
                    serial,
                    query,
                    result,
                }
            },
            changed,
            edits::uncertain,
            |read| read.access == Access::Primary,
        );
        for (client, event) in &answers {
            if let Event::AquaeroSettings {
                serial,
                result: Err(_),
                ..
            } = event
            {
                self.settings.reviews.remove(&(*client, serial.clone()));
            }
        }
        answers
    }

    pub(crate) fn left(&mut self, client: u64) {
        self.settings.left(client);
        if self.writer.as_ref().is_some_and(|(id, _)| *id == client) {
            self.writer = None;
        }
    }

    pub(crate) fn finish(&mut self) {
        self.invalidate();
        self.settings.finish();
    }

    pub fn invalidate(&mut self) {
        self.writer = None;
        self.settings.reviews.clear();
        for followed in self.followed.values_mut() {
            *lock(&followed.latest) = None;
            followed.checked = None;
            followed.since = Instant::now();
        }
    }
}
