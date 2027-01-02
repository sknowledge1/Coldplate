use std::collections::{BTreeMap, BTreeSet, HashMap, hash_map::RandomState};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_device::aquaero::{Aquaero, Error, status_interface, unique_status};
use coldplate_device::hidraw;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AquaeroStatus, Event, HostSensorInfo};
use coldplate_proto::aquaero::{
    AMPLIFIER_COUNT, AQUABUS_SENSOR_COUNT, FAN_COUNT, FLOW_COUNT, PUMP_COUNT, Readings,
    SOFTWARE_SENSOR_COUNT, Status, TEMPERATURE_COUNT, USB_PRODUCT_ID, USB_VENDOR_ID,
    VIRTUAL_SENSOR_COUNT,
};

pub use crate::readings::{AuxOutput, FanPart, PumpPart, Slot};
use crate::readings::{Source, SpeedInput, serial_id};
use crate::reviews::Requests;

mod edits;
mod feed;
mod names;
mod saves;
mod settings;

use settings::SettingsRead;

const READ_WAIT: Duration = Duration::from_millis(200);
const STALE: Duration = Duration::from_secs(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);
pub(crate) const SETTLE: Duration = Duration::from_secs(30);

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

fn original_name(id: &str) -> Option<String> {
    let slot = id.strip_prefix("aquaero/").or_else(|| {
        let (_, slot) = id.strip_prefix("aquaero-usb/")?.split_once('/')?;
        Some(slot)
    })?;
    label(slot)
}

pub(crate) fn has_own_name(id: &str, name: &str) -> bool {
    original_name(id).is_some_and(|label| label != name)
}

/// Older charts saved the full catalogue title in the same field as a typed name.
/// Require the same device prefix and original reading before following a rename.
pub fn was_reading_title(info: &coldplate_ipc::values::ValueInfo, saved: &str) -> bool {
    let Some(original) = info.id.strip_prefix("host/").and_then(original_name) else {
        return false;
    };
    let Some(prefix) = info
        .title
        .strip_suffix(&info.name)
        .filter(|p| !p.is_empty())
    else {
        return false;
    };
    let Some(name) = saved.strip_prefix(prefix) else {
        return false;
    };
    name == original
        || name
            .strip_suffix(&format!(" ({original})"))
            .is_some_and(|alias| {
                !alias.is_empty() && alias.chars().count() <= coldplate_ipc::aquaero::LONGEST_NAME
            })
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
    let mut device = match Aquaero::open_for_service(node, false) {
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
    feeder: feed::Feeder,
    saver: saves::Saver,
    /// The active profile, counted from 0, as last noticed.
    profile: Option<u8>,
    /// Set until the undo of the profile that was active before is gone.
    switched: Arc<AtomicBool>,
    /// Whether the latest request loads a profile or works on the names.
    loading: bool,
    /// The names the last write of names replaced, by their keys.
    renamed: names::Renamed,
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
            feeder: feed::Feeder::default(),
            saver: saves::Saver::default(),
            profile: None,
            switched: Arc::default(),
            loading: false,
            renamed: names::Renamed::default(),
        }
    }

    /// Values for its software sensors wait for a write or a save, but go on while a profile
    /// loads or names are read, which takes longer than the shortest timeout of such a sensor.
    fn feed_waits(&self, writing: bool) -> bool {
        self.saver.busy() || (writing && !self.loading)
    }

    /// The keys, a timer or an alarm of the aquaero can load another profile too.
    fn notice_profile(&mut self) {
        let Some(shown) = lock(&self.latest)
            .as_ref()
            .filter(|r| r.fresh())
            .map(|r| r.readings.profile)
        else {
            return;
        };
        if self.profile.replace(shown).is_some_and(|old| old != shown) {
            self.switched.store(true, Ordering::Release);
        }
    }
}

/// What the windows hear of an aquaero that reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Live {
    status: Status,
    /// Counted from 0.
    profile: u8,
    alarm: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    primary: Option<String>,
    devices: BTreeMap<String, (State, Option<Live>)>,
    off: bool,
}

#[derive(Default)]
pub struct Watch {
    followed: BTreeMap<String, Followed>,
    primary: Option<String>,
    missing: BTreeMap<String, State>,
    settings: Requests<SettingsRead>,
    remembered: Option<String>,
    listed: BTreeSet<String>,
    listed_since: Option<Instant>,
    unsaved: Vec<String>,
    listed_changes: BTreeSet<(u64, u32)>,
    saved: Vec<(u64, Event)>,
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

fn selected<'a>(
    nodes: &'a [hidraw::Found],
    remembered: Option<&str>,
) -> Result<&'a hidraw::Found, State> {
    let mut units = nodes.iter().filter(|f| reachable(f));
    let chosen = match remembered {
        Some(serial) => units.find(|f| f.serial == serial),
        None => units.min_by_key(|f| &f.serial),
    }
    .ok_or(State::NoInterface)?;
    identifiable(nodes, chosen)
        .then_some(chosen)
        .ok_or(State::Ambiguous)
}

fn still_connected(found: &hidraw::Found) -> bool {
    hidraw::nodes(USB_VENDOR_ID)
        .is_ok_and(|nodes| nodes.contains(found) && identifiable(&nodes, found))
}

pub(crate) fn open(node: &Path, writing: bool) -> Result<Aquaero, String> {
    Aquaero::open_for_service(node, writing)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

fn changed() -> String {
    tr("The aquaero changed or stopped reporting. Wait for live readings and try again.")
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

    fn state(&self) -> (State, Option<Live>) {
        let live = lock(&self.latest)
            .as_ref()
            .filter(|r| r.fresh())
            .map(|r| Live {
                status: r.readings.status,
                profile: self.profile.unwrap_or(r.readings.profile),
                alarm: r.readings.alarm,
            });
        let state = match (live, &self.failing) {
            (Some(_), _) => State::Reading,
            (_, Some(problem)) => State::Failed(problem.clone()),
            _ if self.checked.is_none() && self.since.elapsed() <= STALE => State::Waiting,
            _ => State::Silent,
        };
        (state, live)
    }

    fn sample(
        &mut self,
        shared: bool,
        values: &mut Vec<Option<i64>>,
        speeds: &mut Vec<SpeedInput>,
    ) {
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
        self.devices.get(serial)?.1.map(|live| live.status.into())
    }

    /// The active profile, counted from 1.
    pub(crate) fn profile(&self, serial: &str) -> Option<u8> {
        self.devices.get(serial)?.1?.profile.checked_add(1)
    }

    pub(crate) fn alarm(&self, serial: &str) -> Option<u8> {
        self.devices.get(serial)?.1.map(|live| live.alarm)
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

/// Tells each window that waits for the save how it ended, and returns what went wrong.
fn tell(
    serial: &str,
    reader: &mut Followed,
    saved: &mut Vec<(u64, Event)>,
    result: Result<(), String>,
) -> Option<String> {
    saved.extend(reader.saver.told().into_iter().map(|(client, query)| {
        let serial = serial.to_owned();
        let result = result.clone();
        (
            client,
            Event::DeviceSaved {
                serial,
                query,
                result,
            },
        )
    }));
    result.err()
}

impl Watch {
    pub fn look(
        &mut self,
        nodes: &[hidraw::Found],
        devices: &[hidraw::Found],
        on: bool,
        remembered: Option<&str>,
    ) -> bool {
        let primary = on.then(|| selected(nodes, remembered).ok()).flatten();
        let current = self.primary.as_ref().and_then(|s| self.followed.get(s));
        let changed = current.map(|f| &f.found) != primary;
        if changed {
            self.settings.retain(|found| {
                self.primary.as_ref() != Some(&found.serial) && Some(found) != primary
            });
            self.save_now();
            let current = self.primary.as_ref().and_then(|s| self.followed.get(s));
            let next = primary.and_then(|f| self.followed.get(&f.serial));
            for reader in [current, next].into_iter().flatten() {
                if let Some(report) = lock(&reader.latest).as_mut() {
                    report.connection = Arc::new(RandomState::new());
                }
            }
            self.primary = primary.map(|f| f.serial.clone());
        }
        self.remembered = remembered.map(str::to_owned);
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
        self.settings.retain(|found| {
            self.followed
                .get(&found.serial)
                .is_some_and(|reader| reader.found == *found)
        });
        let listed: BTreeSet<String> = self
            .followed
            .keys()
            .chain(self.missing.keys())
            .cloned()
            .collect();
        if self.listed_since.is_none() || listed != self.listed {
            self.listed = listed;
            self.listed_since = Some(Instant::now());
        }
        changed || removed || previous.values().any(|f| !f.seen.is_empty())
    }

    pub(crate) fn settled(&self, now: Instant) -> Option<&str> {
        let quiet = self
            .listed_since
            .is_some_and(|since| now.saturating_duration_since(since) >= SETTLE);
        let reported = self.followed.values().all(|f| f.checked.is_some());
        self.primary
            .as_deref()
            .filter(|_| quiet && reported && self.missing.is_empty())
    }

    pub fn check(&mut self, now: Instant) -> (bool, Vec<String>) {
        let mut problems = std::mem::take(&mut self.unsaved);
        let mut grown = false;
        for (serial, reader) in &mut self.followed {
            let (added, problem) = reader.check(now);
            if !self.settings.writing(serial) {
                reader.notice_profile();
            }
            grown |= added;
            let saved = reader
                .saver
                .poll(&reader.found, &reader.latest, self.remembered.as_deref())
                .and_then(|result| tell(serial, reader, &mut self.saved, result));
            for problem in problem.into_iter().chain(saved) {
                problems.push(identified(serial, problem));
            }
        }
        (grown, problems)
    }

    fn save_now(&mut self) {
        for (serial, reader) in &mut self.followed {
            let problem = reader
                .saver
                .save_now(&reader.found, &reader.latest, self.remembered.as_deref())
                .and_then(|result| tell(serial, reader, &mut self.saved, result));
            self.unsaved
                .extend(problem.map(|problem| identified(serial, problem)));
        }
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

    pub(crate) fn busy(&self) -> bool {
        self.primary
            .as_ref()
            .is_some_and(|serial| self.settings.busy(serial))
    }

    fn shared_slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.primary
            .as_ref()
            .and_then(|s| self.followed.get(s))
            .into_iter()
            .flat_map(|f| f.seen.iter().copied())
    }

    pub(crate) fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.shared_slots().map(info).chain(
            self.followed
                .iter()
                .flat_map(|(serial, f)| usb_sensors(serial, f.seen.iter().copied())),
        )
    }

    pub(crate) fn sample(&mut self, values: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        let shared = values.len();
        values.resize(shared + self.shared_slots().count(), None);
        for (serial, reader) in &mut self.followed {
            let start = values.len();
            let followed = self.primary.as_ref() == Some(serial);
            reader.sample(followed, values, speeds);
            if followed {
                values.copy_within(start.., shared);
            }
        }
    }

    pub(crate) fn left(&mut self, client: u64) {
        self.settings.left(client);
        self.listed_changes.retain(|(id, _)| *id != client);
        self.saved.retain(|(id, _)| *id != client);
        for reader in self.followed.values_mut() {
            reader.saver.left(client);
        }
    }

    #[must_use]
    pub(crate) fn finish(&mut self) -> Vec<String> {
        self.invalidate();
        self.settings.finish();
        std::mem::take(&mut self.unsaved)
    }

    /// Ends open reviews at once. The save waits for `finish`, so it holds up no other device.
    pub fn stop(&mut self) {
        self.settings.invalidate();
    }

    /// Saves first what was written and not yet saved, which can take a few seconds.
    pub fn invalidate(&mut self) {
        self.settings.invalidate();
        self.save_now();
        for followed in self.followed.values_mut() {
            *lock(&followed.latest) = None;
            followed.checked = None;
            followed.since = Instant::now();
            followed.feeder = feed::Feeder::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_chart_titles_follow_the_reading_but_typed_labels_stay() {
        use coldplate_ipc::{aquaero::Names, values::catalogue};

        let source = Source::aquaero_usb("55555-00001", "aquaero 6");
        for source in [source, Source::aquaero()] {
            let reading = source.info(Slot::Fan(7, FanPart::Speed));
            let title = |alias: &str| {
                let mut sensor = reading.clone();
                let mut names = Names::default();
                names.set("fan8", alias).unwrap();
                sensor.name = names.reading("fan8/speed", sensor.name);
                catalogue(&[sensor], None, &[]).remove(0)
            };
            let plain = title("");
            let first = title("GPU Radiator Fans");
            let second = title("Exhaust");
            assert!(was_reading_title(&first, &plain.title));
            assert!(was_reading_title(&second, &first.title));
            assert!(was_reading_title(&plain, &second.title));
            assert!(!was_reading_title(&second, "Exhaust"));
            assert!(!was_reading_title(&second, "My fans (Fan 8 speed)"));
            assert!(!was_reading_title(
                &second,
                &first.title.replace("speed", "output")
            ));
        }
    }

    fn feed(watch: &mut Watch, serial: &str, temp: i16, flow: u16, rpm: u16, extra: bool) {
        let mut bytes = [0; coldplate_proto::aquaero::READINGS_STATUS_LENS[1]];
        bytes[0] = coldplate_proto::aquaero::STATUS_REPORT_ID;
        bytes[5..7].copy_from_slice(&coldplate_proto::aquaero::STRUCTURE_VERSION.to_be_bytes());
        let mut readings = Readings::from_report(&bytes).unwrap();
        readings.temperatures[0] = Some(temp);
        readings.flows[0] = Some(flow);
        readings.fans[0].as_mut().unwrap().rpm = rpm;
        let reader = watch.followed.get_mut(serial).unwrap();
        reader.seen.extend([
            Slot::Temperature(0),
            Slot::Flow(0),
            Slot::Fan(0, FanPart::Speed),
        ]);
        if extra {
            reader.seen.insert(Slot::Temperature(1));
            readings.temperatures[1] = Some(2925);
        }
        *lock(&reader.latest) = Some(Report {
            at: Instant::now(),
            readings,
            connection: Arc::default(),
        });
    }

    #[test]
    fn shared_values_follow_the_chosen_aquaero_and_coded_values_stay_with_each_unit() {
        let lower = unit("10000-00001", "1-1");
        let higher = unit("20000-00002", "1-2");
        let low = &lower.serial;
        let high = &higher.serial;
        let pair = [higher.clone(), lower.clone()];
        for extra in [false, true] {
            let mut watch = Watch::default();
            watch.look(&pair, &[], true, None);
            for serial in [low, high, low] {
                watch.look(&pair, &[], true, Some(serial));
                feed(&mut watch, low, 2350, 1234, 1100, false);
                feed(&mut watch, high, 4150, 2176, 1810, extra);
                let mut values = vec![Some(123)];
                let mut speeds = Vec::new();
                watch.sample(&mut values, &mut speeds);
                assert_eq!(values.remove(0), Some(123));
                assert_eq!(watch.sensors().count(), values.len());
                let ids = watch.sensors().map(|s| s.id);
                let sample: HashMap<_, _> = ids.zip(values).collect();
                for (source, owner) in [
                    (Source::aquaero(), serial),
                    (Source::aquaero_usb(low, "aquaero"), low),
                    (Source::aquaero_usb(high, "aquaero"), high),
                ] {
                    let (temp, flow, rpm) = if owner == low {
                        (2350, 12340, 110000)
                    } else {
                        (4150, 21760, 181000)
                    };
                    let get = |key: &str| sample.get(&format!("{}{key}", source.prefix)).copied();
                    assert_eq!(get("temp1"), Some(Some(temp)));
                    assert_eq!(get("flow1"), Some(Some(flow)));
                    assert_eq!(get("fan1/speed"), Some(Some(rpm)));
                    assert_eq!(get("temp2"), (extra && owner == high).then_some(Some(2925)));
                }
                assert_eq!(speeds.len(), 2);
                for (speed, owner, rpm) in [(&speeds[0], low, 1100), (&speeds[1], high, 1810)] {
                    let expected =
                        SpeedInput::aquaero(owner, "fan1/speed", Some(rpm), owner == serial);
                    assert_eq!(speed.id, expected.id);
                    assert_eq!(speed.rpm, expected.rpm);
                    assert_eq!(speed.shared, expected.shared);
                }
                let reader = &watch.followed[serial];
                lock(&reader.latest).as_mut().unwrap().at -= STALE + Duration::from_secs(1);
                let mut values = Vec::new();
                let mut speeds = Vec::new();
                watch.sample(&mut values, &mut speeds);
                assert!(speeds.iter().all(|speed| speed.rpm.is_none()));
                let peer = if serial == low { high } else { low };
                let prefix = Source::aquaero_usb(peer, "aquaero").prefix;
                for (sensor, value) in watch.sensors().zip(values) {
                    assert_eq!(value.is_some(), sensor.id.starts_with(&prefix));
                }
            }
        }
    }

    #[test]
    fn a_request_to_stop_leaves_the_save_to_the_end_of_the_service() {
        let found = unit("10000-00001", "1-1");
        let serial = &found.serial;
        let mut watch = Watch::default();
        watch.look(std::slice::from_ref(&found), &[], true, None);
        feed(&mut watch, serial, 2350, 1234, 1100, false);
        let status = lock(&watch.followed[serial].latest)
            .as_ref()
            .unwrap()
            .readings
            .status;
        let mut report = [0; coldplate_proto::aquaero::SETTINGS_REPORT_LEN];
        report[0] = coldplate_proto::aquaero::SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&coldplate_proto::aquaero::STRUCTURE_VERSION.to_be_bytes());
        let settings = coldplate_proto::aquaero::Settings::from_report(&report).unwrap();
        let kept = watch.followed[serial].saver.kept.clone();
        *kept.hold() = Some(saves::Unsaved::new(
            settings,
            status,
            Arc::default(),
            edits::Step::default(),
        ));

        watch.stop();
        assert!(kept.hold().is_some());
        assert!(lock(&watch.followed[serial].latest).is_some());
        watch.followed.get_mut(serial).unwrap().saver.tell(1, 7);
        assert_eq!(watch.finish().len(), 1);
        assert!(matches!(
            &watch.last_answers()[..],
            [(
                1,
                Event::DeviceSaved {
                    query: 7,
                    result: Err(_),
                    ..
                }
            )]
        ));
        assert!(watch.finish().is_empty());
    }

    pub(super) fn unit(serial: &str, port: &str) -> hidraw::Found {
        hidraw::Found {
            product_id: USB_PRODUCT_ID,
            name: "aquaero".into(),
            serial: serial.into(),
            driver: String::new(),
            node: Some(format!("/dev/hidraw-{port}").into()),
            hid: format!("{port}-2").into(),
            usb_interface: format!("{port}:1.2"),
        }
    }

    #[test]
    fn readings_and_edits_without_a_code_follow_the_remembered_or_else_the_lowest_aquaero() {
        let first = unit("20000-00002", "1-1");
        let lower = unit("10000-00001", "1-2");
        let remembered = Some(first.serial.as_str());
        let alone = [first.clone()];
        let pair = [first.clone(), lower.clone()];
        let reversed = [lower.clone(), first.clone()];
        assert_eq!(selected(&alone, None), Ok(&alone[0]));
        assert_eq!(selected(&pair, None), Ok(&pair[1]));
        assert_eq!(selected(&reversed, None), Ok(&reversed[0]));
        assert_eq!(selected(&pair, remembered), Ok(&pair[0]));
        assert_eq!(selected(&reversed, remembered), Ok(&reversed[1]));
        assert!(selected(std::slice::from_ref(&lower), remembered).is_err());

        let mut watch = Watch::default();
        assert!(watch.look(&alone, &[], true, remembered));
        assert_eq!(watch.serial(), remembered);
        watch.look(&reversed, &[], true, remembered);
        assert_eq!(watch.serial(), remembered);
        assert!(watch.look(std::slice::from_ref(&lower), &[], true, remembered));
        assert_eq!(watch.serial(), None);
        assert!(watch.look(&reversed, &[], true, None));
        assert_eq!(watch.serial(), Some(lower.serial.as_str()));
        watch.look(std::slice::from_ref(&lower), &[], true, None);
        assert_eq!(watch.serial(), Some(lower.serial.as_str()));
        watch.look(&reversed, &[], false, remembered);
        assert_eq!(watch.serial(), None);
    }

    #[test]
    fn a_profile_loaded_at_the_aquaero_ends_the_undo_and_waits_for_a_write_under_way() {
        let found = unit("20000-00002", "1-1");
        let serial = found.serial.as_str();
        let mut watch = Watch::default();
        watch.look(std::slice::from_ref(&found), &[], true, None);
        let mut check = |profile: u8, writing: bool| {
            feed(&mut watch, serial, 2000, 100, 1000, false);
            let reader = watch.followed.get_mut(serial).unwrap();
            lock(&reader.latest).as_mut().unwrap().readings.profile = profile;
            if !writing {
                reader.notice_profile();
            }
            let switched = reader.switched.swap(false, Ordering::Relaxed);
            (watch.key(true).profile(serial), switched)
        };
        assert_eq!(check(0, false), (Some(1), false));
        assert_eq!(check(0, false), (Some(1), false));
        assert_eq!(check(2, true), (Some(1), false));
        assert_eq!(check(2, false), (Some(3), true));
        assert_eq!(check(2, false), (Some(3), false));
    }

    #[test]
    fn software_sensors_wait_for_a_write_but_not_for_a_profile_load() {
        let mut reader = Followed::new(unit("20000-00002", "1-1"));
        assert!(!reader.feed_waits(false));
        assert!(reader.feed_waits(true));
        reader.loading = true;
        assert!(!reader.feed_waits(true));
    }

    #[test]
    fn the_lowest_aquaero_is_saved_only_after_every_unit_reported_and_the_list_held() {
        let higher = unit("20000-00002", "1-1");
        let lower = unit("10000-00001", "1-2");
        let mut starting = lower.clone();
        starting.node = None;
        let report = |watch: &mut Watch| {
            for reader in watch.followed.values_mut() {
                reader.checked.get_or_insert_with(Instant::now);
            }
        };
        let later = || Instant::now() + SETTLE;
        let both = [higher.clone(), lower.clone()];

        let mut watch = Watch::default();
        let early = [higher.clone(), starting];
        watch.look(&early, &early, true, None);
        report(&mut watch);
        assert_eq!(watch.serial(), Some(higher.serial.as_str()));
        assert_eq!(watch.settled(later()), None);
        watch.look(&both, &both, true, None);
        assert_eq!(watch.serial(), Some(lower.serial.as_str()));
        assert_eq!(watch.settled(later()), None);
        report(&mut watch);
        assert_eq!(watch.settled(Instant::now()), None);
        assert_eq!(watch.settled(later()), Some(lower.serial.as_str()));

        let mut watch = Watch::default();
        watch.look(std::slice::from_ref(&lower), &[], true, None);
        report(&mut watch);
        watch.look(&both, &[], true, None);
        assert_eq!(watch.serial(), Some(lower.serial.as_str()));
        assert_eq!(watch.settled(later()), None);
        report(&mut watch);
        assert_eq!(watch.settled(later()), Some(lower.serial.as_str()));
        watch.look(&both, &[], false, None);
        assert_eq!(watch.settled(later()), None);
    }
}
