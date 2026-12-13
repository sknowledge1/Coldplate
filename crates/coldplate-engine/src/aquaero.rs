use std::collections::{BTreeSet, hash_map::RandomState};
use std::hash::BuildHasher;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_device::aquaero::{Aquaero, AquaeroListener, Error, interface_number};
use coldplate_device::hidraw;
use coldplate_ipc::aquaero::{Snapshot, check_status};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AquaeroStatus, Event, HostSensorInfo, Request};
use coldplate_proto::aquaero::{
    Readings, SETTINGS_REPORT_LEN, Settings, SettingsError, Status, USB_INTERFACE, USB_PRODUCT_ID,
    USB_VENDOR_ID, check_writable, described_length,
};

use crate::readings::Source;
pub use crate::readings::{FanPart, Slot};
use crate::reviews::{Requests, Review};

mod edits;

const READ_WAIT: Duration = Duration::from_millis(200);
const STALE: Duration = Duration::from_secs(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub struct Report {
    at: Instant,
    readings: Readings,
    connection: Arc<RandomState>,
}

impl Report {
    fn fresh(&self) -> bool {
        self.at.elapsed() <= STALE
    }
}

pub type Latest = Arc<Mutex<Option<Report>>>;
type Problem = Arc<Mutex<Option<String>>>;

pub fn folder_name() -> String {
    Source::aquaero().folder
}

pub fn info(slot: Slot) -> HostSensorInfo {
    Source::aquaero().info(slot)
}

pub fn local(slot: Slot) -> bool {
    matches!(
        slot,
        Slot::Temperature(0..8)
            | Slot::Flow(0..2)
            | Slot::Fan(0..4, FanPart::Speed | FanPart::Output)
    )
}

pub fn local_sensors(
    serial: &str,
    slots: impl Iterator<Item = Slot>,
) -> impl Iterator<Item = HostSensorInfo> {
    let source = Source::aquaero_usb(serial, "aquaero");
    slots
        .filter(|&slot| local(slot))
        .map(move |slot| source.info(slot))
}

pub fn present(readings: &Readings) -> Vec<Slot> {
    fn filled<T>(values: &[Option<T>], slot: fn(usize) -> Slot) -> impl Iterator<Item = Slot> {
        values
            .iter()
            .enumerate()
            .filter_map(move |(index, value)| value.as_ref().map(|_| slot(index)))
    }
    let mut slots: Vec<_> = readings
        .temperatures
        .iter()
        .chain(&readings.expansion_temperatures)
        .enumerate()
        .filter_map(|(index, value)| value.map(|_| Slot::Temperature(index)))
        .collect();
    slots.extend(filled(&readings.software_sensors, Slot::Software));
    slots.extend(filled(&readings.virtual_sensors, Slot::Virtual));
    slots.extend(filled(&readings.aquabus_sensors, Slot::Aquabus));
    slots.extend(filled(&readings.amplifiers, Slot::Amplifier));
    slots.extend(filled(&readings.flows, Slot::Flow));
    for (index, fan) in readings.fans.iter().enumerate() {
        if fan.is_some() {
            slots.extend(FanPart::ALL.map(|part| Slot::Fan(index, part)));
        }
    }
    slots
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
        Slot::Supply | Slot::Firmware | Slot::Profile | Slot::Controller(_) => None,
    }
}

pub fn fresh(latest: &Latest, slot: Slot) -> Option<i64> {
    timed(latest, slot).map(|(_, value)| value)
}

pub(crate) fn timed(latest: &Latest, slot: Slot) -> Option<(Instant, i64)> {
    let latest = lock(latest);
    let report = latest.as_ref().filter(|r| r.fresh())?;
    Some((report.at, hundredths(&report.readings, slot)?))
}

fn problem_line(problem: &str) -> String {
    // i18n: a line of the event log, also shown on an aquaero's page; {0} says what went wrong
    trf(
        "Coldplate cannot read the aquaero's own sensors and fans: {0}. The kernel driver's readings of it are not affected.",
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
    Elsewhere,
    Off,
}

impl State {
    pub fn text(&self) -> String {
        match self {
            Self::Reading => String::new(),
            // i18n: on an aquaero's page, where its readings would be
            Self::Waiting => tr("Coldplate is waiting for the aquaero's first status report."),
            // i18n: why the aquaero's own sensors cannot be read, after "Coldplate cannot read the
            // i18n: aquaero's own sensors and fans:"
            Self::NoInterface => problem_line(&tr(
                "the aquaero is connected, but its USB interface 2, which carries its status report, has no hidraw node",
            )),
            Self::Ambiguous => problem_line(&tr(
                "the first aquaero needs a unique serial number and a single status interface",
            )),
            Self::Failed(problem) => problem_line(problem),
            // i18n: why the aquaero's own sensors cannot be read, after "Coldplate cannot read the
            // i18n: aquaero's own sensors and fans:"
            Self::Silent => problem_line(&tr("it sent no status report in the last 10 s")),
            // i18n: on an aquaero's page, where its readings would be
            Self::Elsewhere => tr(
                "Coldplate reads only one aquaero's own sensors and fans: those of the aquaero with the lowest serial number, which is another one.",
            ),
            // i18n: on an aquaero's page, where its readings would be
            Self::Off => tr(
                "Reading the aquaero's own sensors and fans is switched off on the Service page.",
            ),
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
    if !still_selected(found) {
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
            failures: 0,
            retry: Instant::now(),
            since: Instant::now(),
            failing: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    serial: Option<String>,
    state: State,
    status: Option<Status>,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            serial: None,
            state: State::Waiting,
            status: None,
        }
    }
}

#[derive(Clone)]
struct SettingsRead {
    shown: Snapshot,
    settings: Settings,
    connection: Arc<RandomState>,
    wrote: bool,
}

#[derive(Default)]
pub struct Watch {
    followed: Option<Followed>,
    said: Option<String>,
    missing: Option<State>,
    settings: Requests<SettingsRead>,
    writer: Option<(u64, Arc<()>)>,
}

fn reachable(found: &hidraw::Found) -> bool {
    found.product_id == USB_PRODUCT_ID
        && interface_number(&found.usb_interface) == Some(USB_INTERFACE)
        && found.node.is_some()
}

fn selected(nodes: &[hidraw::Found]) -> Result<&hidraw::Found, State> {
    let first = nodes
        .iter()
        .filter(|f| reachable(f))
        .min_by_key(|f| &f.serial)
        .ok_or(State::NoInterface)?;
    if first.serial.trim().is_empty()
        || nodes.iter().any(|other| {
            other.product_id == USB_PRODUCT_ID
                && other.serial == first.serial
                && (other.usb_device() != first.usb_device()
                    || (other.hid != first.hid && reachable(other)))
        })
    {
        return Err(State::Ambiguous);
    }
    Ok(first)
}

fn still_selected(found: &hidraw::Found) -> bool {
    hidraw::nodes(USB_VENDOR_ID).is_ok_and(|nodes| selected(&nodes) == Ok(found))
}

fn changed() -> String {
    tr("The aquaero changed or stopped reporting. Wait for live readings and try again.")
}

fn check_connection(
    found: &hidraw::Found,
    latest: &Latest,
    connection: &Arc<RandomState>,
) -> Result<[Option<i16>; 8], String> {
    if !still_selected(found) {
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

impl Shown {
    pub(crate) fn status(&self, serial: &str) -> Option<AquaeroStatus> {
        self.status
            .filter(|_| self.serial.as_deref() == Some(serial))
            .map(Into::into)
    }

    pub(crate) fn state(&self, nodes: &[hidraw::Found], serial: &str) -> State {
        if self.serial.as_deref().is_none_or(|s| s == serial) {
            self.state.clone()
        } else if nodes.iter().any(|f| f.serial == serial && reachable(f)) {
            State::Elsewhere
        } else {
            State::NoInterface
        }
    }
}

impl Watch {
    pub fn look(&mut self, nodes: &[hidraw::Found], on: bool) -> bool {
        let wanted = on && nodes.iter().any(|f| f.product_id == USB_PRODUCT_ID);
        let choice = wanted.then(|| selected(nodes)).transpose();
        self.missing = choice.as_ref().err().cloned();
        if !wanted {
            self.said = None;
        }
        let first = choice.ok().flatten();
        if first == self.followed.as_ref().map(|f| &f.found) {
            return false;
        }
        let listed = self.followed.as_ref().is_some_and(|f| !f.seen.is_empty());
        self.invalidate();
        self.followed = first.cloned().map(Followed::new);
        self.said = None;
        listed
    }

    pub fn check(&mut self, now: Instant) -> (bool, Option<String>) {
        let Some(followed) = &mut self.followed else {
            let problem = news(&mut self.said, self.missing.as_ref().map(State::text));
            return (false, problem);
        };
        let taken = lock(&followed.problem).take();
        if taken.is_some() {
            followed.failing.clone_from(&taken);
        }
        let problem = news(&mut self.said, taken);
        if followed.listener.as_ref().is_some_and(Listener::finished) {
            followed.listener = None;
            *lock(&followed.latest) = None;
            let wait = FIRST_RETRY.saturating_mul(1 << followed.failures.min(6));
            followed.retry = now + wait.min(LONGEST_RETRY);
            followed.failures = followed.failures.saturating_add(1);
        }
        if followed.listener.is_none() && now >= followed.retry {
            followed.listener = Some(Listener::start(
                followed.found.clone(),
                Arc::clone(&followed.latest),
                Arc::clone(&followed.problem),
            ));
        }
        let mut grown = false;
        let latest = lock(&followed.latest);
        if let Some(report) = latest.as_ref()
            && followed.checked != Some(report.at)
        {
            followed.checked = Some(report.at);
            followed.failures = 0;
            followed.failing = None;
            for slot in present(&report.readings) {
                grown |= followed.seen.insert(slot);
            }
        }
        (grown, problem.map(|problem| State::Failed(problem).text()))
    }

    pub fn key(&self, on: bool) -> Shown {
        if !on {
            return Shown {
                state: State::Off,
                ..Shown::default()
            };
        }
        let Some(followed) = &self.followed else {
            return Shown {
                state: self.missing.clone().unwrap_or(State::Waiting),
                ..Shown::default()
            };
        };
        let status = lock(&followed.latest)
            .as_ref()
            .filter(|r| r.fresh())
            .map(|r| r.readings.status);
        let state = match (status, &followed.failing) {
            (Some(_), _) => State::Reading,
            (_, Some(problem)) => State::Failed(problem.clone()),
            _ if followed.checked.is_none() && followed.since.elapsed() <= STALE => State::Waiting,
            _ => State::Silent,
        };
        Shown {
            serial: Some(followed.found.serial.clone()),
            state,
            status,
        }
    }

    pub(crate) fn serial(&self) -> Option<&str> {
        self.followed
            .as_ref()
            .map(|device| device.found.serial.as_str())
    }

    pub fn listed(&self) -> Option<(Latest, Vec<Slot>)> {
        let followed = self.followed.as_ref()?;
        Some((
            Arc::clone(&followed.latest),
            followed.seen.iter().copied().collect(),
        ))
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
        let status = shown.status(serial).ok_or_else(changed)?;
        check_status(status)?;
        if self.settings.busy(serial) {
            return Err(tr(
                "This aquaero is busy. Wait for it to finish and read it again.",
            ));
        }
        let followed = self
            .followed
            .as_ref()
            .filter(|f| f.found.serial == *serial)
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
                let check = || check_connection(&found, &latest, &connection);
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
                snapshot.writable = writable;
                snapshot.temperatures = Some(temperatures);
                snapshot.revision = Some(connection.hash_one(settings.as_report()));
                if writable {
                    edits::previous(&folder, &settings, status, &mut snapshot);
                }
                Ok(Review {
                    found,
                    snapshot: SettingsRead {
                        shown: snapshot,
                        settings,
                        connection,
                        wrote,
                    },
                })
            })
    }

    pub(crate) fn answers(&mut self, on: bool) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.settings.answers(
            &mut answers,
            |serial, query, result| {
                let result = result.and_then(|read| {
                    if let Some(followed) = &self.followed
                        && on
                        && followed.found.serial == serial
                        && check_connection(&followed.found, &followed.latest, &read.connection)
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
        if let Some(followed) = &mut self.followed {
            *lock(&followed.latest) = None;
            followed.checked = None;
            followed.since = Instant::now();
        }
    }
}
