mod profiles;
mod rules;
mod undo;
pub(crate) mod write;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_device::quadro::{Feed, Monitor};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{Part, Target, records, sensors_of_fans, shown_as, suits_a_fan};
use coldplate_ipc::{Event, HostSensorInfo, Request, Unit, hex};
use coldplate_proto::quadro::{
    Fan, Names, Overrides, STATUS_REPORT_ID, Settings, SoftwareSensor, SoftwareValues, Status,
    TemperatureSensor, USB_PRODUCT_ID,
};
use coldplate_proto::versions::{self, Look};

use crate::profiles::ProfileStore;
use crate::readings::{FanPart, Slot, Source, SpeedInput, serial_id};
use crate::reviews::{NOBODY, Reviews};
use crate::session::quadro_overrides::Held;

const STALE: Duration = Duration::from_secs(10);
const READ_AGAIN: Duration = Duration::from_secs(5);
/// The client number of the reads for the software sensors.
const FEEDS: u64 = u64::MAX - 3;

/// How long after its write a loaded profile may still appear in the status, which comes every second.
const LOAD_SHOWS: Duration = Duration::from_secs(5);

fn slots() -> impl Iterator<Item = Slot> {
    (0..TemperatureSensor::COUNT)
        .map(Slot::Temperature)
        .chain([Slot::Flow(0), Slot::Supply])
        .chain((0..Fan::COUNT).flat_map(|fan| FanPart::ALL.map(|part| Slot::Fan(fan, part))))
        .chain([Slot::Firmware, Slot::Profile])
        .chain((0..SoftwareSensor::COUNT).map(Slot::Software))
        .chain((0..Fan::COUNT).map(Slot::Controller))
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::quadro(serial);
    slots().map(move |slot| source.info(slot))
}

/// With the units the QUADRO reports for its software sensors.
pub fn sensors_in(
    serial: &str,
    units: [Unit; SoftwareSensor::COUNT],
) -> impl Iterator<Item = HostSensorInfo> + use<> {
    slots().zip(sensors(serial)).map(move |(slot, info)| {
        let unit = match slot {
            Slot::Software(index) => units[index],
            _ => info.unit,
        };
        HostSensorInfo { unit, ..info }
    })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    slots().map(move |slot| {
        let status = status?;
        match slot {
            Slot::Temperature(index) => Some(i64::from(status.temperatures[index]?.0)),
            Slot::Software(index) => {
                let value = status.software_sensors[index]?;
                let (_, places) = shown_as(status.software_units[index])?;
                Some(i64::from(value.0) * 10_i64.pow(2 - places))
            }
            Slot::Flow(_) => Some(i64::from(status.flow_decilitres_per_hour) * 10),
            Slot::Supply => Some(i64::from(status.supply_centivolts)),
            Slot::Firmware => Some(i64::from(status.firmware) * 100),
            Slot::Profile => Some(i64::from(status.profile?) * 100),
            Slot::Controller(index) => status.fans[index].controller_centipercent.map(i64::from),
            Slot::Fan(index, part) => {
                let fan = status.fans[index];
                Some(part.hundredths(
                    fan.rpm,
                    fan.power_centipercent,
                    fan.voltage_centivolts,
                    fan.current_milliamps,
                    fan.power_centiwatts,
                ))
            }
            Slot::Amplifier(_)
            | Slot::Virtual(_)
            | Slot::Aquabus(_)
            | Slot::Pump(_, _)
            | Slot::Aux(_) => None,
        }
    })
}

pub fn off() -> String {
    tr("To read this device, switch on QUADRO over USB on the Service page.")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Settings,
    Names,
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Report {
    Settings(Settings),
    Names(Names),
}

type Answer = (Report, Option<Report>);
/// With the reason why the last changes were not written.
type Finished = (Answer, Option<String>);
type Worker = JoinHandle<Result<Finished, String>>;

/// Where the copies for the undo and the stored profiles are.
#[derive(Clone, Debug)]
pub(crate) struct Folders {
    pub undo: PathBuf,
    pub profiles: PathBuf,
}

impl Folders {
    fn profiles_of(&self, serial: &str) -> ProfileStore {
        // An OCTO may have the same serial number.
        ProfileStore::new(&self.profiles, &format!("quadro-{serial}"))
    }
}

impl Report {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Settings(s) => s.as_report(),
            Self::Names(n) => n.as_report(),
        }
    }

    fn profile(&self) -> Option<u8> {
        match self {
            Self::Settings(settings) => settings.profile(),
            Self::Names(_) => None,
        }
    }

    /// The profile that a change to these settings loads.
    fn loads(&self, after: &Self) -> Option<u8> {
        after
            .profile()
            .filter(|_| self.profile() != after.profile())
    }

    fn part(&self) -> Part {
        match self {
            Self::Settings(_) => Part::Settings,
            Self::Names(_) => Part::Names,
        }
    }

    fn like(&self, bytes: &[u8]) -> Option<Self> {
        match self {
            Self::Settings(_) => Settings::from_report(bytes).ok().map(Self::Settings),
            Self::Names(_) => Names::from_report(bytes).ok().map(Self::Names),
        }
    }

    fn edit(
        &self,
        request: &Request,
        previous: Option<&Self>,
        folders: &Folders,
    ) -> Result<Self, String> {
        let previous = match previous {
            Some(Self::Settings(s)) => Some(s),
            _ => None,
        };
        match (self, request) {
            (
                Self::Settings(s),
                Request::ApplyQuadroSettings {
                    changes,
                    allow_low,
                    aquabus_review,
                    ..
                },
            ) => coldplate_ipc::quadro::checked_against(
                s,
                changes,
                *allow_low,
                *aquabus_review,
                previous,
            )
            .map(Self::Settings),
            (
                Self::Settings(_),
                Request::SwitchQuadroProfile {
                    serial, profile, ..
                },
            ) => profiles::load(&folders.profiles_of(serial), *profile).map(Self::Settings),
            (
                Self::Settings(s),
                Request::SetQuadroLed {
                    controller,
                    before,
                    after,
                    ..
                },
            ) => records::replaced(s, *controller, [before, after], previous).map(Self::Settings),
            (Self::Names(n), Request::ApplyQuadroNames { changes, .. }) => {
                coldplate_ipc::quadro::renamed(n, changes).map(Self::Names)
            }
            _ => Err(write::changed()),
        }
    }
}

impl Kind {
    fn reply(
        self,
        serial: &str,
        query: u32,
        report: Result<String, String>,
        previous: Option<String>,
    ) -> Event {
        let serial = serial.to_owned();
        match self {
            Self::Settings => Event::QuadroSettings {
                serial,
                query,
                report,
                previous,
            },
            Self::Names => Event::QuadroNames {
                serial,
                query,
                report,
                previous,
            },
        }
    }

    fn read(
        self,
        hid: Arc<Monitor>,
        (folder, target): (PathBuf, Target),
    ) -> Result<Worker, String> {
        crate::threads::spawn("QUADRO read", move || {
            let report = match self {
                Self::Settings => hid.settings().map(Report::Settings).map_err(|error| {
                    // i18n: {0} is the system or report error
                    trf("Cannot read the QUADRO settings: {0}", &[&error])
                }),
                Self::Names => hid.names().map(Report::Names).map_err(|error| {
                    // i18n: {0} is the system or report error
                    trf("Cannot read the QUADRO names: {0}", &[&error])
                }),
            }?;
            let previous = undo::recall(&folder, &target, report.part(), report.bytes())
                .and_then(|bytes| report.like(&bytes));
            Ok(((report, previous), None))
        })
        .map_err(|error| crate::threads::problem(&error))
    }
}

struct Reader {
    found: Found,
    feed: Option<(Arc<Monitor>, Feed)>,
    feed_problem: String,
    /// The overrides this QUADRO was sent last, since it was found or restarted.
    sent: Option<Overrides>,
    hid: Option<Arc<Monitor>>,
    last: Instant,
    status: Option<Status>,
    new_status: bool,
    problem: String,
    listed: bool,
    reviews: Reviews<Answer, Kind>,
    /// The profiles that loads have written, in order. The status may report each soon.
    loaded: Vec<u8>,
    /// Until when, once the write has ended.
    loaded_until: Option<Instant>,
    /// The settings as last read or written on this connection.
    settings: Option<Settings>,
    /// A value waits until it is known which software sensors the fans use.
    unsure: bool,
    asked: Option<Instant>,
    /// The unit each software sensor was reported with last.
    units: [Unit; SoftwareSensor::COUNT],
    new_units: bool,
}

impl Reader {
    fn new(found: &Found) -> Self {
        Self {
            found: found.clone(),
            feed: None,
            feed_problem: String::new(),
            sent: None,
            hid: None,
            last: Instant::now(),
            status: None,
            new_status: false,
            problem: tr("Waiting for the first QUADRO status report."),
            listed: false,
            reviews: Reviews::default(),
            loaded: Vec::new(),
            loaded_until: None,
            settings: None,
            unsure: false,
            asked: None,
            units: [Unit::Celsius; SoftwareSensor::COUNT],
            new_units: false,
        }
    }

    fn invalidate(&mut self) {
        self.feed = None;
        self.feed_problem.clear();
        self.sent = None;
        self.reviews = Reviews::default();
        self.loaded.clear();
        self.settings = None;
        self.asked = None;
    }

    /// Leaves out what a fan would take for a wrong temperature. It then runs at its fallback power.
    fn safe_values(
        &mut self,
        wanted: &SoftwareValues,
        writing: Option<&Writing>,
    ) -> SoftwareValues {
        let mut values = *wanted;
        let unsafe_for_fans = |code| !suits_a_fan(code);
        self.unsure = false;
        if !values.iter().flatten().any(|v| unsafe_for_fans(v.code)) {
            return values;
        }
        self.unsure = self.settings.is_none();
        let change = writing.map(|writing| &writing.change);
        let reports = change.into_iter().flat_map(|c| [&c.original, &c.after]);
        let written = reports.filter_map(|report| match report {
            Report::Settings(settings) => Some(settings),
            Report::Names(_) => None,
        });
        let used: BTreeSet<_> = written
            .chain(&self.settings)
            .flat_map(sensors_of_fans)
            .map(SoftwareSensor::index)
            .collect();
        for (index, value) in values.iter_mut().enumerate() {
            if (self.unsure || used.contains(&index))
                && value.is_some_and(|value| unsafe_for_fans(value.code))
            {
                *value = None;
            }
        }
        values
    }

    fn note_units(&mut self, status: &Status) {
        let shown = status.software_sensors.iter().zip(status.software_units);
        for (unit, (value, code)) in self.units.iter_mut().zip(shown) {
            if let Some((new, _)) = value.and(shown_as(code))
                && new != *unit
            {
                *unit = new;
                self.new_units = true;
            }
        }
    }

    fn still(&mut self, status: &Status, now: Instant) -> bool {
        if self.loaded_until.is_some_and(|until| now > until) {
            self.loaded.clear();
        }
        let Some(old) = &self.status else {
            return true;
        };
        if old.same_session(status) {
            return true;
        }
        let seen = |number: &u8| Some(*number) == status.profile;
        let Some(at) = self.loaded.iter().position(seen) else {
            return false;
        };
        if old.same_start(status) {
            self.loaded.drain(..=at);
            return true;
        }
        false
    }

    fn loads(&mut self, profile: Option<u8>) {
        if profile.is_some() {
            self.loaded.extend(profile);
            self.loaded_until = None;
        }
    }

    /// The write has ended with this profile, or failed.
    fn loads_ended(&mut self, profile: Option<u8>, now: Instant) {
        self.loaded.retain(|loaded| Some(*loaded) == profile);
        self.loaded.truncate(1);
        self.loaded_until = Some(now + LOAD_SHOWS);
    }

    fn target(&self) -> Option<Target> {
        if self.last.elapsed() > Duration::from_secs(3) {
            return None;
        }
        self.status.as_ref().map(Target::from_status)
    }

    fn send(
        &mut self,
        session: &crate::session::Session,
        writing: Option<&Writing>,
    ) -> std::io::Result<()> {
        let wanted = self.target().and_then(|t| session.quadro_values(&t));
        let Some((reserved, wanted)) = self.hid.clone().zip(wanted) else {
            self.feed = None;
            self.unsure = false;
            return Ok(());
        };
        let values = self.safe_values(wanted, writing);
        let empty = values.iter().all(Option::is_none);
        if self.feed.is_none() && empty {
            return Ok(());
        }
        let feed = match &self.feed {
            Some((_, feed)) => feed,
            None => &self.feed.insert((reserved, Feed::claim(&self.found)?)).1,
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to feed a QUADRO's software sensors"
        )]
        feed.send(&values)?;
        if empty {
            self.feed = None;
        }
        Ok(())
    }

    /// Once for every change. The QUADRO keeps them by itself.
    fn send_overrides(&mut self, wanted: Overrides) -> std::io::Result<()> {
        let Some(reserved) = self.hid.clone() else {
            return Ok(());
        };
        if self.sent == Some(wanted) {
            return Ok(());
        }
        let claimed;
        let feed = match &self.feed {
            Some((_, feed)) => feed,
            None => {
                claimed = (reserved, Feed::claim(&self.found)?);
                &claimed.1
            }
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to override the outputs of a QUADRO"
        )]
        feed.send_overrides(&wanted)?;
        self.sent = Some(wanted);
        Ok(())
    }

    fn open(&mut self) {
        if self.hid.is_some() {
            return;
        }
        let Some(node) = &self.found.node else {
            self.problem = tr("The QUADRO has no hidraw device file.");
            return;
        };
        match Monitor::open(node) {
            Ok(hid) => {
                self.hid = Some(Arc::new(hid));
                self.last = Instant::now();
            }
            Err(error) => {
                self.problem =
                    hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install_briefly)
            }
        }
    }

    fn read(&mut self, now: Instant) -> Result<(), String> {
        let Some(hid) = self.hid.clone() else {
            return Ok(());
        };
        for _ in 0..64 {
            let report = match hid.next_report() {
                Ok(Some(report)) if report.is_empty() => {
                    self.hid = None;
                    return Err(tr("The QUADRO disconnected."));
                }
                Ok(Some(report)) => report,
                Ok(None) => break,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    self.hid = None;
                    // i18n: {0} is the system's error message
                    return Err(trf("Cannot read the QUADRO: {0}", &[&error]));
                }
            };
            if report.first() != Some(&STATUS_REPORT_ID) {
                continue;
            }
            let status = Status::parse(&report).map_err(|error| error.to_string())?;
            if !matches!(versions::of_firmware(status.firmware), Look::Running(_)) {
                return Err(tr(
                    "The QUADRO has yet to report a running firmware version.",
                ));
            }
            let (first, second) = status.serial;
            if self.found.serial != format!("{first:05}-{second:05}") {
                return Err(tr(
                    "The serial numbers in the QUADRO status report and on USB differ.",
                ));
            }
            if !self.still(&status, now) || now.saturating_duration_since(self.last) > STALE {
                self.invalidate();
            }
            self.last = now;
            self.note_units(&status);
            self.status = Some(status);
            self.new_status = true;
            self.listed = true;
            self.problem.clear();
        }
        if now.saturating_duration_since(self.last) > STALE {
            return Err(tr("The QUADRO has stopped sending status reports."));
        }
        Ok(())
    }
}

struct Writing {
    change: write::Change,
    further: Arc<write::Further>,
    client: u64,
    /// The client has left. Its changes are still written.
    left: bool,
    /// The newest change. The next one has to name it.
    last: u32,
    /// The newest change that read back.
    told: Option<u32>,
    /// The changes that read back, but whose client does not know yet.
    untold: Vec<u32>,
    /// The changes that do not read back yet, for each write.
    asked: VecDeque<Vec<u32>>,
}

struct Late {
    client: u64,
    request: Request,
    /// What the change was made on. A read before it must not take that away.
    basis: Option<Answer>,
}

struct Job {
    connection: Weak<()>,
    writing: Option<Writing>,
    written: Arc<AtomicUsize>,
    kind: Kind,
    worker: Worker,
    /// Who reads the other kind of report next.
    waiting: BTreeMap<u64, u32>,
    /// Who only reads the report this job ends with.
    clients: BTreeMap<u64, u32>,
    /// What can only start once this job has ended.
    late: Vec<Late>,
    folders: Folders,
    target: Target,
}

impl Job {
    /// Notes which changes read back since the last time.
    fn note_written(&mut self) {
        if let Some(writing) = &mut self.writing {
            let written = self.written.swap(0, Ordering::Relaxed);
            let read_back = writing.asked.drain(..written.min(writing.asked.len()));
            writing.untold.extend(read_back.flatten());
            writing.told = writing.untold.last().copied().or(writing.told);
        }
    }

    /// The number the next change of this kind has to name.
    fn last(&self, kind: Kind) -> Option<u32> {
        let late = self
            .late
            .iter()
            .rev()
            .filter_map(|late| asked(&late.request));
        late.filter(|asked| asked.kind == kind && asked.read.is_some() && !asked.keeps)
            .map(|asked| asked.query)
            .next()
            .or_else(|| {
                let writing = self.writing.as_ref().filter(|_| self.kind == kind)?;
                Some(writing.last)
            })
    }
}

struct Asked<'a> {
    serial: &'a String,
    query: u32,
    kind: Kind,
    /// The read a change was made on.
    read: Option<u32>,
    /// Only stores what is on the device, so the next change names the same read.
    keeps: bool,
}

fn asked(request: &Request) -> Option<Asked<'_>> {
    let (serial, query, kind, read) = match request {
        Request::ReadQuadroSettings { serial, query }
        | Request::ReadQuadroProfiles { serial, query } => (serial, query, Kind::Settings, None),
        Request::ReadQuadroNames { serial, query } => (serial, query, Kind::Names, None),
        Request::ApplyQuadroSettings {
            serial,
            query,
            read,
            ..
        }
        | Request::SwitchQuadroProfile {
            serial,
            query,
            read,
            ..
        }
        | Request::SetQuadroLed {
            serial,
            query,
            read,
            ..
        }
        | Request::KeepQuadroProfile {
            serial,
            query,
            read,
            ..
        } => (serial, query, Kind::Settings, Some(*read)),
        Request::ApplyQuadroNames {
            serial,
            query,
            read,
            ..
        } => (serial, query, Kind::Names, Some(*read)),
        _ => return None,
    };
    Some(Asked {
        serial,
        query: *query,
        kind,
        read,
        keeps: matches!(request, Request::KeepQuadroProfile { .. }),
    })
}

pub(crate) fn refusal(request: &Request, problem: String) -> Option<Event> {
    let asked = asked(request)?;
    if let Request::ReadQuadroProfiles { .. } | Request::KeepQuadroProfile { .. } = request {
        return Some(Event::QuadroProfiles {
            serial: asked.serial.clone(),
            query: asked.query,
            result: Err(problem),
        });
    }
    let kind = asked.kind;
    Some(kind.reply(asked.serial, asked.query, Err(problem), None))
}

fn written(serial: &str, query: u32) -> Event {
    Event::QuadroWritten {
        serial: serial.to_owned(),
        query,
        more: true,
    }
}

#[derive(Default)]
pub(crate) struct Watch {
    readers: BTreeMap<String, Reader>,
    listed: Vec<String>,
    jobs: BTreeMap<String, Job>,
    /// Clients that left while a change of theirs had not started yet.
    left: BTreeSet<u64>,
    /// Answers that need nothing from the device.
    ready: Vec<(u64, Event)>,
    rules: rules::Rules,
}

impl Watch {
    pub fn target(&self, serial: &str) -> Option<Target> {
        self.readers.get(serial).and_then(Reader::target)
    }

    pub fn feed_problem(&self, serial: &str) -> String {
        self.readers
            .get(serial)
            .map(|reader| reader.feed_problem.clone())
            .unwrap_or_default()
    }

    pub fn feed(&mut self, session: &mut crate::session::Session) -> bool {
        let mut changed = false;
        for (serial, reader) in &mut self.readers {
            let writing = self.jobs.get(serial).and_then(|job| job.writing.as_ref());
            let mut problem = String::new();
            let name = Source::quadro(serial).name;
            if let Err(error) = reader.send(session, writing) {
                problem = trf(
                    "Cannot send software sensors to {0}. Check USB access and close other programs using the interface. {1}",
                    &[&name, &error],
                );
                reader.feed = None;
            }
            let wanted = reader
                .target()
                .and_then(|t| session.quadro_overrides(&t.serial).copied());
            if let Some(Err(error)) = wanted.map(|wanted| reader.send_overrides(wanted)) {
                // i18n: {0} is a QUADRO, {1} the system error
                problem = trf(
                    "Cannot send the overrides to {0}. Its fans and pumps keep the last ones. Check USB access and close other programs using the interface. {1}",
                    &[&name, &error],
                );
                reader.feed = None;
            }
            if reader.feed_problem != problem {
                if !problem.is_empty() {
                    session.note(&problem);
                }
                reader.feed_problem = problem;
                changed = true;
            }
        }
        changed
    }

    /// Reads the settings where a value waits to know which software sensors the fans use.
    pub fn read_for_feeds(&mut self, folders: &Folders, now: Instant) {
        let mut asking = Vec::new();
        for (serial, reader) in &mut self.readers {
            let soon = |at| now.saturating_duration_since(at) < READ_AGAIN;
            if !reader.unsure || reader.settings.is_some() || reader.asked.is_some_and(soon) {
                continue;
            }
            reader.asked = Some(now);
            asking.push(serial.clone());
        }
        for serial in asking {
            let read = Request::ReadQuadroSettings { serial, query: 0 };
            // Without an answer, the value stays missing until the next try.
            let _ = self.settings(&read, FEEDS, folders);
        }
    }

    /// Whether a software sensor has a new unit since the last call.
    pub fn new_units(&mut self) -> bool {
        let mut new = false;
        for reader in self.readers.values_mut() {
            new |= std::mem::take(&mut reader.new_units);
        }
        new
    }

    /// What each QUADRO was sent, and what it reports itself.
    pub fn held(&self) -> BTreeMap<String, Held> {
        let held = self.readers.iter().filter_map(|(serial, reader)| {
            let status = reader.status.as_ref()?;
            let reported = status.fans.map(|fan| fan.overridden);
            let reported = reported
                .iter()
                .all(Option::is_some)
                .then(|| reported.map(Option::unwrap_or_default));
            let sent = reader.sent;
            Some((serial.clone(), Held { sent, reported }))
        });
        held.collect()
    }

    /// Nothing updates the linked overrides from now on, so none of them may keep a fan slow.
    pub fn let_go(&mut self, session: &mut crate::session::Session) {
        for (serial, reader) in &mut self.readers {
            let Some(sent) = reader.sent else { continue };
            let released = session.quadro_release(serial, sent);
            if released == sent {
                continue;
            }
            let name = Source::quadro(serial).name;
            session.note(&match reader.send_overrides(released) {
                // i18n: a line of the event log; {0} is a QUADRO
                Ok(()) => trf(
                    "Released the linked overrides that slowed fans of {0}",
                    &[&name],
                ),
                // i18n: a line of the event log; {0} is a QUADRO, {1} says what went wrong
                Err(error) => trf(
                    "Linked overrides may still slow fans of {0}. Releasing them failed: {1}",
                    &[&name, &error],
                ),
            });
        }
    }

    pub fn look(&mut self, nodes: &[Found], on: bool) -> bool {
        let mut previous = std::mem::take(&mut self.readers);
        for found in nodes
            .iter()
            .filter(|found| on && found.product_id == USB_PRODUCT_ID)
        {
            let serial = &found.serial;
            if serial.is_empty()
                || nodes.iter().any(|other| {
                    other.product_id == USB_PRODUCT_ID
                        && other.serial == *serial
                        && other.hid != found.hid
                })
            {
                continue;
            }
            let mut reader = previous
                .remove(serial)
                .filter(|reader| reader.found == *found)
                .unwrap_or_else(|| Reader::new(found));
            reader.open();
            self.readers.insert(serial.clone(), reader);
        }
        let listed: Vec<_> = self
            .readers
            .iter()
            .filter(|(_, reader)| reader.listed)
            .map(|(serial, _)| serial.clone())
            .collect();
        if self.listed == listed {
            return false;
        }
        self.listed = listed;
        true
    }

    pub fn invalidate(&mut self) {
        for reader in self.readers.values_mut() {
            *reader = Reader::new(&reader.found);
        }
    }

    pub fn check(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for reader in self.readers.values_mut() {
            let before = reader.problem.clone();
            let identity = |r: &Reader| r.status.as_ref().map(|s| (s.firmware, s.profile));
            let previous = identity(reader);
            if let Err(problem) = reader.read(now) {
                if reader.status.take().is_some() {
                    reader.invalidate();
                }
                reader.problem = problem;
            }
            changed |= before != reader.problem || previous != identity(reader);
        }
        changed
    }

    pub fn problem(&self, serial: &str, on: bool) -> String {
        if !on {
            return off();
        }
        self.readers.get(serial).map_or_else(
            || tr("Coldplate needs a unique USB serial number to tell this QUADRO apart."),
            |reader| reader.problem.clone(),
        )
    }

    pub fn settings(
        &mut self,
        request: &Request,
        client: u64,
        folders: &Folders,
    ) -> Result<(), String> {
        self.start(request, client, folders, None)
    }

    fn start(
        &mut self,
        request: &Request,
        client: u64,
        folders: &Folders,
        basis: Option<Answer>,
    ) -> Result<(), String> {
        let Asked {
            serial,
            query,
            kind,
            read,
            keeps,
        } = asked(request).ok_or_else(write::changed)?;
        let Some(reader) = self
            .readers
            .get_mut(serial)
            .filter(|r| r.last.elapsed() <= STALE)
        else {
            return Err(tr("Wait for live readings from this QUADRO and try again."));
        };
        let status = reader.status.as_ref().ok_or_else(write::changed)?;
        let connection = reader.reviews.connection();
        let store = folders.profiles_of(serial);
        let result = match request {
            Request::ReadQuadroProfiles { .. } => Some(Ok(profiles::list(&store))),
            Request::KeepQuadroProfile {
                profile,
                name: Some(name),
                ..
            } => Some(profiles::call(&store, *profile, name)),
            Request::KeepQuadroProfile { profile, .. } if !self.jobs.contains_key(serial) => Some(
                match (reader.reviews.shown(client, kind, read.unwrap_or(0))).or(basis.as_ref()) {
                    Some((Report::Settings(settings), _)) => {
                        profiles::keep(&store, *profile, settings)
                    }
                    _ => Err(write::changed()),
                },
            ),
            _ => None,
        };
        if let Some(result) = result {
            let serial = serial.clone();
            self.ready.push((
                client,
                Event::QuadroProfiles {
                    serial,
                    query,
                    result: Ok(result?),
                },
            ));
            return Ok(());
        }
        if let Some(job) = self.jobs.get_mut(serial) {
            let busy = || {
                Err(tr(
                    "This QUADRO is busy. Wait for it to finish and read it again.",
                ))
            };
            if !job.connection.ptr_eq(&connection) {
                return busy();
            }
            let writer = job.writing.as_ref().map(|writing| writing.client);
            if let Some(read) = read {
                let known = job.last(kind).is_none_or(|last| last == read);
                if writer.is_some_and(|writer| writer != client) || !known {
                    return busy();
                }
                let stores = |late: &Late| asked(&late.request).is_some_and(|asked| asked.keeps);
                if let Some(writing) = &mut job.writing
                    && job.kind == kind
                    && writing.last == read
                    && !keeps
                    && !job.late.iter().any(stores)
                {
                    let now = &writing.change;
                    let after = now.after.edit(request, Some(&now.original), folders)?;
                    if after == now.after && writing.further.open() {
                        // Nothing to write. The save and the undo stay those of the change before.
                        writing.last = query;
                        if let Some(asked) = writing.asked.back_mut() {
                            asked.push(query);
                        } else {
                            writing.untold.push(query);
                            writing.told = Some(query);
                        }
                        return Ok(());
                    }
                    let profile = now.after.loads(&after);
                    let next = now.then(after);
                    if writing.further.add(next.clone()) {
                        reader.loads(profile);
                        writing.change = next;
                        writing.last = query;
                        writing.asked.push_back(vec![query]);
                        return Ok(());
                    }
                }
            }
            if read.is_some() || writer == Some(client) {
                let held = || reader.reviews.shown(client, kind, read?).cloned();
                job.late.push(Late {
                    client,
                    request: request.clone(),
                    basis: basis.or_else(held),
                });
                return Ok(());
            }
            let clients = if kind == job.kind {
                &mut job.clients
            } else {
                &mut job.waiting
            };
            clients.insert(client, query);
            return Ok(());
        }
        let target = Target::from_status(status);
        let undo = folders.undo.clone();
        let written = Arc::<AtomicUsize>::default();
        let mut writing = None;
        let worker = if let Some(read) = read {
            let approved = reader.reviews.approved(client, kind, read);
            let (before, previous) = approved
                .map(|(_, shown)| shown)
                .or(basis)
                .ok_or_else(write::changed)?;
            let after = before.edit(request, previous.as_ref(), folders)?;
            if after == before {
                let bytes = |report: &Report| hex::encode(report.bytes());
                let kept = previous.as_ref().map(bytes);
                self.ready
                    .push((client, kind.reply(serial, query, Ok(bytes(&after)), kept)));
                reader
                    .reviews
                    .remember(client, kind, query, (before, previous));
                return Ok(());
            }
            let found = reader.found.clone();
            let expected = status.clone();
            let profile = before.loads(&after);
            let connection = connection.clone();
            let folder = undo;
            let written = Arc::clone(&written);
            let change = write::Change::new(before, after);
            let further = Arc::new(write::Further::new(kind == Kind::Settings));
            writing = Some(Writing {
                change: change.clone(),
                further: Arc::clone(&further),
                client,
                left: false,
                last: query,
                told: None,
                untold: Vec::new(),
                asked: VecDeque::from([vec![query]]),
            });
            reader.reviews.clear(&kind);
            let worker = crate::threads::spawn("QUADRO write", move || {
                write::run(
                    found, expected, connection, folder, written, further, change,
                )
                .map(|done| {
                    let change = done.change;
                    ((change.after, Some(change.original)), done.refused)
                })
            })
            .map_err(|error| crate::threads::problem(&error))?;
            reader.loads(profile);
            worker
        } else {
            kind.read(
                reader.hid.clone().ok_or_else(write::changed)?,
                (undo, target.clone()),
            )?
        };
        let clients = writing.is_none().then_some((client, query));
        self.jobs.insert(
            serial.to_owned(),
            Job {
                connection,
                writing,
                written,
                kind,
                waiting: BTreeMap::new(),
                worker,
                clients: clients.into_iter().collect(),
                late: Vec::new(),
                folders: folders.clone(),
                target,
            },
        );
        Ok(())
    }

    pub fn left(&mut self, client: u64) {
        let mut waits = false;
        for job in self.jobs.values_mut() {
            job.clients.remove(&client);
            job.waiting.remove(&client);
            if let Some(writing) = &mut job.writing {
                writing.left |= writing.client == client;
            }
            job.late.retain(|late| {
                let own = late.client == client;
                let change = asked(&late.request).is_some_and(|asked| asked.read.is_some());
                waits |= own && change;
                !own || change
            });
        }
        if waits {
            self.left.insert(client);
            return;
        }
        self.ready.retain(|(waiting, _)| *waiting != client);
        for reader in self.readers.values_mut() {
            reader.reviews.left(client);
        }
    }

    /// Every change that was taken is still written before the service ends.
    pub fn finish(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        while self
            .jobs
            .values()
            .any(|job| job.writing.is_some() || !job.late.is_empty())
        {
            std::thread::sleep(Duration::from_millis(20));
            self.check(Instant::now());
            answers.append(&mut self.settings_answers());
        }
        answers
    }

    pub fn settings_answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = std::mem::take(&mut self.ready);
        let mut queued = Vec::new();
        let mut late = Vec::new();
        for (serial, job) in &mut self.jobs {
            job.note_written();
            let Some(writing) = job.writing.as_mut().filter(|writing| !writing.left) else {
                continue;
            };
            if job.kind == Kind::Settings && job.connection.strong_count() > 0 {
                let untold = std::mem::take(&mut writing.untold);
                let client = writing.client;
                answers.extend(untold.iter().map(|query| (client, written(serial, *query))));
            }
        }
        for (serial, mut job) in self.jobs.extract_if(.., |_, job| job.worker.is_finished()) {
            job.note_written();
            let failed = || {
                if job.writing.is_some() {
                    write::uncertain()
                } else {
                    write::changed()
                }
            };
            let mut reader = self.readers.get_mut(&serial).filter(|r| {
                job.connection.ptr_eq(&r.reviews.connection()) && r.last.elapsed() <= STALE
            });
            let result = if reader.is_some() {
                job.worker.join().unwrap_or_else(|_| Err(failed()))
            } else {
                Err(failed())
            };
            if let Some(reader) = &mut reader
                && job.kind == Kind::Settings
            {
                match &result {
                    Ok(((Report::Settings(settings), _), _)) => {
                        reader.settings = Some(settings.clone());
                    }
                    _ if job.writing.is_some() => reader.settings = None,
                    _ => {}
                }
            }
            if let Ok(((Report::Settings(settings), _), _)) = &result
                && let Err(problem) = profiles::fill(&job.folders.profiles_of(&serial), settings)
            {
                eprintln!("QUADRO profiles: {problem}");
            }
            let report = result
                .as_ref()
                .map(|((s, _), _)| hex::encode(s.bytes()))
                .map_err(Clone::clone);
            let previous = result
                .as_ref()
                .ok()
                .and_then(|((_, p), _)| p.as_ref())
                .map(|p| hex::encode(p.bytes()));
            let mut refused = Vec::new();
            if let Some(mut writing) = job.writing {
                if let Some(reader) = &mut reader {
                    let after = result.as_ref().ok().map(|((after, _), _)| after);
                    reader.loads_ended(after.and_then(Report::profile), Instant::now());
                }
                let to = if writing.left { NOBODY } else { writing.client };
                let problem = match &result {
                    Ok((_, problem)) => problem.clone().unwrap_or_else(write::changed),
                    Err(problem) => problem.clone(),
                };
                let no_report = Err(problem);
                writing.untold.retain(|query| Some(*query) != writing.told);
                if reader.is_none() {
                    // The refusals below answer these too.
                    for query in writing.untold.drain(..).rev() {
                        writing.asked.push_front(vec![query]);
                    }
                } else if !writing.left {
                    let untold = writing.untold.iter();
                    answers.extend(untold.map(|query| (to, written(&serial, *query))));
                }
                refused.extend(writing.asked.into_iter().flatten().map(|query| {
                    let answer = job.kind.reply(&serial, query, no_report.clone(), None);
                    (to, answer)
                }));
                if let Some(query) = writing.told {
                    let previous = previous.clone();
                    let answer = job.kind.reply(&serial, query, report.clone(), previous);
                    answers.push((to, answer));
                    if let (Some(reader), Ok((data, _))) = (&mut reader, &result)
                        && (!writing.left || self.left.contains(&writing.client))
                    {
                        let data = data.clone();
                        reader
                            .reviews
                            .remember(writing.client, job.kind, query, data);
                    }
                }
                if writing.left {
                    refused.truncate(1);
                }
            }
            answers.append(&mut refused);
            for (client, query) in job.clients {
                if let (Some(reader), Ok((data, _))) = (&mut reader, &result) {
                    reader
                        .reviews
                        .remember(client, job.kind, query, data.clone());
                }
                answers.push((
                    client,
                    job.kind
                        .reply(&serial, query, report.clone(), previous.clone()),
                ));
            }
            let same = reader.is_some();
            let waited = job.late.into_iter();
            late.extend(waited.map(|late| (late, job.folders.clone(), same)));
            if job.waiting.is_empty() {
                continue;
            }
            let kind = match job.kind {
                Kind::Settings => Kind::Names,
                Kind::Names => Kind::Settings,
            };
            match reader
                .and_then(|r| r.hid.clone())
                .ok_or_else(write::changed)
                .and_then(|hid| kind.read(hid, (job.folders.undo.clone(), job.target.clone())))
            {
                Ok(worker) => queued.push((
                    serial,
                    Job {
                        connection: job.connection,
                        kind,
                        worker,
                        writing: None,
                        written: Arc::default(),
                        clients: job.waiting,
                        late: Vec::new(),
                        waiting: BTreeMap::new(),
                        folders: job.folders,
                        target: job.target,
                    },
                )),
                Err(e) => {
                    for (client, query) in job.waiting {
                        answers.push((client, kind.reply(&serial, query, Err(e.clone()), None)));
                    }
                }
            }
        }
        self.jobs.extend(queued);
        for (late, folders, same) in late {
            // A change was approved for the connection it was made on.
            let change = asked(&late.request).is_some_and(|asked| asked.read.is_some());
            let started = if change && !same {
                Err(write::changed())
            } else {
                self.start(&late.request, late.client, &folders, late.basis)
            };
            if let Err(problem) = started
                && let Some(answer) = refusal(&late.request, problem)
            {
                answers.push((late.client, answer));
            }
        }
        answers.append(&mut self.ready);
        let left = std::mem::take(&mut self.left);
        for (client, _) in &mut answers {
            if left.contains(client) {
                *client = NOBODY;
            }
        }
        for client in left {
            self.left(client);
        }
        let own = answers.extract_if(.., |(client, _)| *client == rules::RULES);
        self.rules.answers.extend(own.map(|(_, event)| event));
        answers.retain(|(client, _)| *client != FEEDS);
        answers
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| {
            let reader = self.readers.get(serial);
            let units = reader.map_or([Unit::Celsius; SoftwareSensor::COUNT], |reader| {
                reader.units
            });
            sensors_in(serial, units)
        })
    }

    pub fn sample(&mut self, host: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for serial in &self.listed {
            let Some(reader) = self.readers.get_mut(serial) else {
                continue;
            };
            let status = reader
                .status
                .as_ref()
                .filter(|_| reader.last.elapsed() <= STALE);
            host.extend(values(status));
            let fresh = std::mem::take(&mut reader.new_status);
            let id = serial_id(serial);
            for index in 0..Fan::COUNT {
                let slot = Slot::Fan(index, FanPart::Speed).key();
                let rpm = status
                    .filter(|_| fresh)
                    .map(|s| u32::from(s.fans[index].rpm));
                speeds.push(SpeedInput::new(format!("host/quadro/{id}/{slot}"), rpm));
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::{self, File};
    use std::io::Write as _;
    use std::path::{Path, PathBuf};

    use coldplate_device::hidraw::{HeldByColdplate, held_by};
    use coldplate_device::quadro::Quadro;

    use super::*;

    fn folders(folder: &Path) -> Folders {
        Folders {
            undo: folder.join("undo"),
            profiles: folder.join("profiles"),
        }
    }

    fn settings() -> Settings {
        use coldplate_proto::quadro::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 3;
        coldplate_proto::checksum::seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn preset(from: &Settings, power: i32) -> Settings {
        let mut settings = from.clone();
        let preset = "fan1.power".parse().unwrap();
        settings.set(preset, power).unwrap();
        settings
    }

    /// A write by client 1 with number 7 that ends when the test says so.
    struct Running {
        watch: Watch,
        folder: tempfile::TempDir,
        written: Arc<AtomicUsize>,
        further: Arc<write::Further>,
        finish: std::sync::mpsc::Sender<Result<Finished, String>>,
        device: File,
    }

    const SERIAL: &str = "00001-00002";

    impl Running {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hidraw");
            let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            // SAFETY: the name is a valid string that ends with a zero.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            let device = File::options().read(true).write(true).open(&path).unwrap();
            let nodes = [Found {
                product_id: USB_PRODUCT_ID,
                name: String::new(),
                serial: SERIAL.to_owned(),
                driver: String::new(),
                node: Some(path),
                hid: PathBuf::new(),
                usb_interface: String::new(),
            }];
            let mut watch = Watch::default();
            watch.look(&nodes, true);
            let reader = watch.readers.get_mut(SERIAL).unwrap();
            reader.status = Some(Status::default());
            reader.last = Instant::now();
            let written = Arc::<AtomicUsize>::default();
            let further = Arc::new(write::Further::new(true));
            let (finish, finished) = std::sync::mpsc::channel();
            let start = settings();
            let after = Report::Settings(preset(&start, 3000));
            let job = Job {
                connection: reader.reviews.connection(),
                writing: Some(Writing {
                    change: write::Change::new(Report::Settings(start), after),
                    further: Arc::clone(&further),
                    client: 1,
                    left: false,
                    last: 7,
                    told: None,
                    untold: Vec::new(),
                    asked: VecDeque::from([vec![7]]),
                }),
                written: Arc::clone(&written),
                kind: Kind::Settings,
                worker: crate::threads::spawn("coldplate-test", move || finished.recv().unwrap())
                    .unwrap(),
                waiting: BTreeMap::new(),
                clients: BTreeMap::new(),
                late: Vec::new(),
                folders: folders(folder.path()),
                target: Target::from_status(&Status::default()),
            };
            watch.jobs.insert(SERIAL.to_owned(), job);
            Self {
                watch,
                folder,
                written,
                further,
                finish,
                device,
            }
        }

        /// The job that started by itself ends like this instead.
        fn replace_worker(&mut self, result: Result<Finished, String>) {
            let job = self.watch.jobs.get_mut(SERIAL).unwrap();
            job.worker = crate::threads::spawn("coldplate-test", move || result).unwrap();
            while !job.worker.is_finished() {
                std::thread::yield_now();
            }
        }

        fn ask(&mut self, client: u64, request: &Request) -> Result<(), String> {
            self.watch
                .settings(request, client, &folders(self.folder.path()))
        }

        fn write(&mut self, writes: usize) -> Vec<(u64, Event)> {
            self.written.fetch_add(writes, Ordering::Relaxed);
            self.watch.settings_answers()
        }

        fn end(&mut self, result: Result<Finished, String>) -> Vec<(u64, Event)> {
            self.finish.send(result).unwrap();
            while !self.watch.jobs[SERIAL].worker.is_finished() {
                std::thread::yield_now();
            }
            self.watch.settings_answers()
        }

        fn saved(&self, power: i32, refused: Option<&str>) -> Finished {
            let after = Report::Settings(preset(&settings(), power));
            let before = Some(Report::Settings(settings()));
            ((after, before), refused.map(str::to_owned))
        }

        fn remember_names(&mut self, client: u64, query: u32) {
            let reader = self.watch.readers.get_mut(SERIAL).unwrap();
            reader
                .reviews
                .remember(client, Kind::Names, query, (names(), None));
        }
    }

    fn status() -> Vec<u8> {
        let mut report = vec![0; coldplate_proto::quadro::STATUS_REPORT_MIN_LEN];
        report[0] = STATUS_REPORT_ID;
        report[4] = 1;
        report[6] = 2;
        report[0x0D..0x0F].copy_from_slice(&1034_u16.to_be_bytes());
        report
    }

    fn names() -> Report {
        use coldplate_proto::quadro::{NAMES_REPORT_ID, NAMES_REPORT_LEN};
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        bytes[2] = 3;
        coldplate_proto::checksum::seal_report(&mut bytes);
        Report::Names(Names::from_report(&bytes).unwrap())
    }

    fn name(read: u32, query: u32, name: &str) -> Request {
        Request::ApplyQuadroNames {
            serial: SERIAL.into(),
            read,
            query,
            changes: vec![coldplate_ipc::quadro::NameChange {
                slot: "fan1".into(),
                name: name.into(),
            }],
        }
    }

    fn read(query: u32) -> Request {
        Request::ReadQuadroSettings {
            serial: SERIAL.into(),
            query,
        }
    }

    fn read_names(query: u32) -> Request {
        Request::ReadQuadroNames {
            serial: SERIAL.into(),
            query,
        }
    }

    /// Client, number and either the reason of a refusal or "written" or "saved".
    fn told(answers: &[(u64, Event)]) -> Vec<(u64, u32, String)> {
        let told = |event: &Event| match event {
            Event::QuadroWritten { query, .. } => (*query, "written".to_owned()),
            Event::QuadroSettings { query, report, .. }
            | Event::QuadroNames { query, report, .. } => {
                let result = report.as_ref().map(|_| "saved".to_owned());
                (*query, result.unwrap_or_else(Clone::clone))
            }
            other => panic!("{other:?}"),
        };
        let all = answers.iter().map(|(client, event)| {
            let (query, result) = told(event);
            (*client, query, result)
        });
        all.collect()
    }

    fn told_as(answers: &[(u64, Event)], expected: &[(u64, u32, &str)]) {
        let expected: Vec<_> = expected
            .iter()
            .map(|(client, query, result)| (*client, *query, (*result).to_owned()))
            .collect();
        assert_eq!(told(answers), expected);
    }

    fn power(read: u32, query: u32, value: i32) -> Request {
        Request::ApplyQuadroSettings {
            serial: SERIAL.into(),
            read,
            query,
            changes: vec![coldplate_ipc::SettingChange {
                name: "fan1.power".into(),
                value,
            }],
            allow_low: true,
            aquabus_review: None,
        }
    }

    #[test]
    fn a_window_changes_more_before_the_save_and_a_later_change_waits_for_it() {
        let mut run = Running::new();
        told_as(&run.write(1), &[(1, 7, "written")]);
        assert!(run.ask(2, &power(7, 8, 4000)).is_err(), "another client");
        assert!(run.ask(1, &power(6, 8, 4000)).is_err(), "an old read");
        assert!(run.ask(1, &power(7, 8, 10_001)).is_err());
        assert!(run.ask(1, &power(7, 8, 4000)).is_ok());
        assert!(run.watch.settings_answers().is_empty(), "not written yet");
        let next = run.further.next(Duration::ZERO).unwrap();
        assert_eq!(next.original, Report::Settings(settings()));
        assert_eq!(next.after, Report::Settings(preset(&settings(), 4000)));
        told_as(&run.write(1), &[(1, 8, "written")]);

        assert_eq!(run.further.next(Duration::ZERO), None, "the save is due");
        assert!(run.ask(1, &power(8, 9, 5000)).is_ok());
        assert!(run.ask(1, &power(8, 10, 5000)).is_err(), "not the newest");
        assert_eq!(run.watch.jobs[SERIAL].late.len(), 1);
        let saved = run.saved(4000, None);
        let answers = run.end(Ok(saved));
        told_as(&answers, &[(1, 8, "saved")]);
        let start = Some(hex::encode(settings().as_report()));
        assert!(
            matches!(&answers[0].1, Event::QuadroSettings { previous, .. } if *previous == start)
        );
        let writing = run.watch.jobs[SERIAL].writing.as_ref().unwrap();
        assert_eq!((writing.client, writing.last), (1, 9));
        let change = &writing.change;
        assert_eq!(change.original, Report::Settings(preset(&settings(), 4000)));
        assert_eq!(change.after, Report::Settings(preset(&settings(), 5000)));
    }

    fn connected(folder: &Path) -> (Watch, String) {
        let path = folder.join("hidraw");
        File::create(&path).unwrap();
        let serial = "00001-00002".to_owned();
        let nodes = [Found {
            product_id: USB_PRODUCT_ID,
            name: String::new(),
            serial: serial.clone(),
            driver: String::new(),
            node: Some(path),
            hid: PathBuf::new(),
            usb_interface: String::new(),
        }];
        let mut watch = Watch::default();
        watch.look(&nodes, true);
        let reader = watch.readers.get_mut(&serial).unwrap();
        reader.status = Some(Status {
            profile: Some(1),
            firmware: 1033,
            ..Status::default()
        });
        reader.last = Instant::now();
        (watch, serial)
    }

    /// A QUADRO that sends readings but cannot be read, with four stored profiles.
    pub(crate) struct Bench {
        pub watch: Watch,
        pub folders: Folders,
        serial: String,
        _folder: tempfile::TempDir,
    }

    impl Bench {
        pub fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (watch, serial) = connected(folder.path());
            let folders = folders(folder.path());
            let now = settings().with_profile(1).unwrap();
            profiles::fill(&folders.profiles_of(&serial), &now).unwrap();
            Self {
                watch,
                folders,
                serial,
                _folder: folder,
            }
        }

        /// Before the first live reading, with settings from earlier that must not be used.
        pub fn silent(&mut self) {
            let reader = self.watch.readers.get_mut(&self.serial).unwrap();
            reader.status = None;
            let old = Report::Settings(preset(&settings(), 9000).with_profile(1).unwrap());
            let reviews = &mut reader.reviews;
            reviews.remember(rules::RULES, Kind::Settings, 1, (old, None));
        }

        pub fn sends_readings(&mut self) {
            let reader = self.watch.readers.get_mut(&self.serial).unwrap();
            reader.last = Instant::now();
            reader.status = Some(Status {
                profile: Some(1),
                firmware: 1033,
                ..Status::default()
            });
        }

        pub fn idle(&self) -> bool {
            self.watch.jobs.is_empty()
        }

        /// The bytes the QUADRO had and the bytes it is about to get.
        pub fn change(&self) -> [Vec<u8>; 2] {
            let change = &self.watch.jobs[&self.serial]
                .writing
                .as_ref()
                .unwrap()
                .change;
            [&change.original, &change.after].map(|report| report.bytes().to_vec())
        }

        /// The bytes [`Bench::read`] answers with, or those stored as a profile.
        pub fn bytes(profile: u8) -> Vec<u8> {
            let bytes = settings().with_profile(profile).unwrap();
            bytes.as_report().to_vec()
        }

        /// Ends the write that runs, as if the QUADRO had taken and saved it.
        pub fn wrote(&mut self) {
            let job = self.watch.jobs.remove(&self.serial).unwrap();
            let writing = job.writing.unwrap();
            let report = Ok(hex::encode(writing.change.after.bytes()));
            let answer = Kind::Settings.reply(&self.serial, writing.last, report, None);
            self.watch.ready.push((writing.client, answer));
            assert!(self.watch.settings_answers().is_empty());
        }

        /// Ends the read that runs, as if the QUADRO had answered it.
        pub fn read(&mut self) {
            let job = self.watch.jobs.remove(&self.serial).unwrap();
            assert!(job.writing.is_none());
            let (&client, &query) = job.clients.first_key_value().unwrap();
            let now = settings().with_profile(1).unwrap();
            let reader = self.watch.readers.get_mut(&self.serial).unwrap();
            let answer = (Report::Settings(now.clone()), None);
            reader
                .reviews
                .remember(client, Kind::Settings, query, answer);
            let report = Ok(hex::encode(now.as_report()));
            let answer = Kind::Settings.reply(&self.serial, query, report, None);
            self.watch.ready.push((client, answer));
            assert!(self.watch.settings_answers().is_empty());
        }

        /// The profile that is being written, or nothing while no job runs or it reads.
        pub fn loading(&self) -> Option<u8> {
            let job = self.watch.jobs.get(&self.serial)?;
            job.writing.as_ref()?.change.after.profile()
        }

        pub fn end(&mut self) {
            while !self.watch.jobs[&self.serial].worker.is_finished() {
                std::thread::yield_now();
            }
            assert!(self.watch.settings_answers().is_empty());
        }
    }

    fn stored(answers: &[(u64, Event)]) -> Vec<coldplate_ipc::quadro::Profile> {
        match answers {
            [
                (
                    1,
                    Event::QuadroProfiles {
                        result: Ok(stored), ..
                    },
                ),
            ] => stored.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_profile_is_stored_renamed_and_loaded_with_its_own_number() {
        let folder = tempfile::tempdir().unwrap();
        let folders = folders(folder.path());
        let (mut watch, serial) = connected(folder.path());
        let now = settings().with_profile(1).unwrap();
        let store = folders.profiles_of(&serial);
        profiles::fill(&store, &now).unwrap();
        let ask = |watch: &mut Watch, request: &Request| {
            watch.settings(request, 1, &folders)?;
            Ok::<_, String>(watch.settings_answers())
        };
        let list = Request::ReadQuadroProfiles {
            serial: serial.clone(),
            query: 3,
        };
        let first = stored(&ask(&mut watch, &list).unwrap());
        let odd = folders.profiles_of("00001-00003");
        profiles::fill(&odd, &settings()).unwrap();
        let mut odd = profiles::list(&odd);
        for (odd, first) in odd.iter_mut().zip(&first) {
            odd.saved_at = first.saved_at;
        }
        assert_eq!(odd, first, "also from a device that names no profile");
        for (number, profile) in (1..).zip(&first) {
            let own = now.with_profile(number).unwrap();
            assert_eq!(profile.settings, Some(hex::encode(own.as_report())));
        }

        let changed = preset(&now, 4000);
        let seen = |watch: &mut Watch, live: &Settings| {
            let reader = watch.readers.get_mut(&serial).unwrap();
            let answer = (Report::Settings(live.clone()), None);
            reader.reviews.remember(1, Kind::Settings, 7, answer);
        };
        seen(&mut watch, &changed);
        let keep = |read, profile, name: Option<&str>| Request::KeepQuadroProfile {
            serial: serial.clone(),
            read,
            query: 4,
            profile,
            name: name.map(str::to_owned),
        };
        assert!(ask(&mut watch, &keep(6, 2, None)).is_err());
        assert!(ask(&mut watch, &keep(7, 5, None)).is_err());
        let kept = stored(&ask(&mut watch, &keep(7, 2, None)).unwrap());
        let second = changed.with_profile(2).unwrap();
        assert_eq!(kept[1].settings, Some(hex::encode(second.as_report())));
        assert_eq!((&kept[0], &kept[2..]), (&first[0], &first[2..]));
        assert!(ask(&mut watch, &keep(7, 2, Some(&"x".repeat(65)))).is_err());
        let named = stored(&ask(&mut watch, &keep(7, 2, Some("Quiet"))).unwrap());
        assert_eq!(named[1].name, "Quiet");

        let switch = |profile| Request::SwitchQuadroProfile {
            serial: serial.clone(),
            read: 7,
            query: 8,
            profile,
        };
        let live = Report::Settings(now.clone());
        let loaded = live.edit(&switch(2), None, &folders).unwrap();
        assert_eq!(loaded, Report::Settings(second));
        let differing: Vec<_> = (0..)
            .zip(live.bytes().iter().zip(loaded.bytes()))
            .filter_map(|(at, (now, next))| (now != next).then_some(at))
            .collect();
        assert_eq!(differing, [0x37, 0x38, 0x3bd, 0x3bf, 0x3c0]);
        assert!(live.edit(&switch(0), None, &folders).is_err());
        store.save(3, b"damaged").unwrap();
        assert!(live.edit(&switch(3), None, &folders).is_err());

        seen(&mut watch, &now);
        let same = ask(&mut watch, &switch(1)).unwrap();
        assert!(watch.jobs.is_empty(), "nothing to write");
        assert!(matches!(
            &same[..],
            [(1, Event::QuadroSettings { query: 8, report: Ok(live), .. })]
                if *live == hex::encode(now.as_report())
        ));

        seen(&mut watch, &changed);
        let status = watch.readers.get_mut(&serial).unwrap().status.as_mut();
        status.unwrap().firmware = 1;
        assert!(
            ask(&mut watch, &keep(7, 2, Some("Loud"))).is_ok(),
            "any firmware"
        );
        assert_eq!(stored(&ask(&mut watch, &list).unwrap())[1].name, "Loud");
        assert!(watch.jobs.is_empty());
    }

    #[test]
    fn a_profile_kept_during_a_write_gets_what_was_written_before_it() {
        let mut run = Running::new();
        let status = run.watch.readers.get_mut(SERIAL).unwrap().status.as_mut();
        status.unwrap().firmware = 1033;
        run.write(1);
        let keep = Request::KeepQuadroProfile {
            serial: SERIAL.into(),
            read: 7,
            query: 8,
            profile: 2,
            name: None,
        };
        assert!(run.ask(1, &keep).is_ok());
        assert!(run.ask(1, &power(7, 9, 5000)).is_ok());
        assert_eq!(run.further.next(Duration::ZERO), None, "after the profile");
        let saved = run.saved(3000, None);
        let answers = run.end(Ok(saved));
        assert_eq!(answers.len(), 2);
        let kept = stored(&answers[1..]);
        let own = preset(&settings(), 3000).with_profile(2).unwrap();
        assert_eq!(kept[1].settings, Some(hex::encode(own.as_report())));
        let writing = run.watch.jobs[SERIAL].writing.as_ref().unwrap();
        assert_eq!(writing.asked, [[9]]);
        assert_eq!(
            writing.change.after,
            Report::Settings(preset(&settings(), 5000))
        );
    }

    #[test]
    fn a_load_joins_the_save_and_the_same_settings_again_write_nothing() {
        let mut run = Running::new();
        let [first, edited] = [settings(), preset(&settings(), 3000)]
            .map(|settings| settings.with_profile(1).unwrap());
        let second = preset(&first, 4000).with_profile(2).unwrap();
        let store = folders(run.folder.path()).profiles_of(SERIAL);
        for (number, settings) in [(1, &first), (2, &second)] {
            profiles::keep(&store, number, settings).unwrap();
        }
        let report = |settings: &Settings| Report::Settings(settings.clone());
        let job = run.watch.jobs.get_mut(SERIAL).unwrap();
        job.writing.as_mut().unwrap().change = write::Change::new(report(&first), report(&edited));
        let load = |read, query, profile| Request::SwitchQuadroProfile {
            serial: SERIAL.into(),
            read,
            query,
            profile,
        };
        told_as(&run.write(1), &[(1, 7, "written")]);

        assert!(run.ask(1, &load(7, 8, 2)).is_ok());
        assert!(run.ask(1, &load(8, 9, 2)).is_ok(), "before it is written");
        assert!(run.watch.settings_answers().is_empty());
        told_as(&run.write(1), &[(1, 8, "written"), (1, 9, "written")]);
        assert!(run.ask(1, &load(9, 10, 2)).is_ok(), "and after that");
        told_as(&run.write(0), &[(1, 10, "written")]);
        assert!(run.ask(1, &load(10, 11, 1)).is_ok());
        assert!(run.ask(1, &load(11, 12, 1)).is_ok());
        told_as(&run.write(1), &[(1, 11, "written"), (1, 12, "written")]);

        let writes = [(); 2].map(|()| run.further.next(Duration::ZERO).unwrap());
        let shown = writes.each_ref().map(|c| (&c.original, &c.after));
        let [first, second] = [report(&first), report(&second)];
        assert_eq!(shown, [(&first, &second), (&second, &first)]);
        assert_eq!(run.further.next(Duration::ZERO), None, "two writes in all");
        let [_, last] = writes;
        let answers = run.end(Ok(((last.after, Some(last.original)), None)));
        told_as(&answers, &[(1, 12, "saved")]);
        assert!(matches!(
            &answers[0].1,
            Event::QuadroSettings { previous: Some(undo), .. } if *undo == hex::encode(second.bytes())
        ));
        assert_eq!(run.watch.readers[SERIAL].loaded, [1]);
    }

    #[test]
    fn an_led_record_changes_its_seventy_bytes_and_comes_back_whole() {
        use coldplate_proto::octo::{Effect, LED_RECORD_LEN};
        let folder = tempfile::tempdir().unwrap();
        let folders = folders(folder.path());
        let now = settings();
        let led = coldplate_proto::quadro::LedController::from_number(3).unwrap();
        let old = now.led(led);
        let new = Effect::Rain.defaults(0, 0, 15);
        let set = |before: &[u8], after: &[u8]| Request::SetQuadroLed {
            serial: "00001-00002".to_owned(),
            read: 7,
            query: 8,
            controller: 3,
            before: hex::encode(before),
            after: hex::encode(after),
        };
        let (old, new) = (old.to_bytes(), new.to_bytes());
        let live = Report::Settings(now);
        let after = live.edit(&set(&old, &new), None, &folders).unwrap();
        let start = 0x18D + 2 * LED_RECORD_LEN;
        let mut wanted = live.bytes()[..0x3BF].to_vec();
        wanted[start..start + LED_RECORD_LEN].copy_from_slice(&new);
        assert_eq!(after.bytes()[..0x3BF], wanted);
        assert!(after.edit(&set(&old, &new), None, &folders).is_err());
        let back = after.edit(&set(&new, &old), Some(&live), &folders);
        assert_eq!(back.unwrap().bytes(), live.bytes());
        assert!(matches!(
            refusal(&set(&old, &new), String::new()),
            Some(Event::QuadroSettings {
                query: 8,
                report: Err(_),
                ..
            })
        ));
    }

    #[test]
    fn a_loaded_profile_in_the_status_does_not_end_the_connection() {
        let folder = tempfile::tempdir().unwrap();
        let (mut watch, serial) = connected(folder.path());
        let reader = watch.readers.get_mut(&serial).unwrap();
        let reports = |profile| Status {
            profile: Some(profile),
            firmware: 1033,
            ..Status::default()
        };
        let now = Instant::now();
        assert!(reader.still(&reports(1), now));
        assert!(!reader.still(&reports(2), now));
        reader.loads(Some(2));
        reader.loads(Some(1));
        assert!(!reader.still(&reports(3), now));
        let restarted = Status {
            power_ups: 9,
            ..reports(2)
        };
        assert!(!reader.still(&restarted, now));
        assert!(
            reader.still(&reports(1), now),
            "a status that never follows"
        );
        assert!(reader.still(&reports(2), now));
        reader.status = Some(reports(2));
        assert!(
            reader.still(&reports(1), now),
            "loaded 2 and undid that at once"
        );
        reader.status = Some(reports(1));
        assert!(!reader.still(&reports(2), now));

        reader.loads(Some(2));
        reader.loads_ended(None, now);
        assert!(!reader.still(&reports(2), now), "the load was refused");
        for _ in 0..3 {
            reader.loads(Some(2));
            reader.loads(Some(1));
            reader.loads(Some(2));
            reader.loads_ended(Some(2), now);
            assert_eq!(reader.loaded, [2], "nothing piles up");
        }
        let later = now + LOAD_SHOWS;
        assert!(reader.still(&reports(1), later));
        assert!(
            !reader.still(&reports(2), later + Duration::from_millis(1)),
            "somebody else loaded it"
        );
    }

    #[test]
    fn who_reads_during_a_write_gets_the_result_but_never_its_place() {
        let mut run = Running::new();
        run.write(1);
        assert!(run.ask(2, &read(20)).is_ok());
        assert!(run.ask(2, &power(20, 21, 4000)).is_err());
        run.remember_names(2, 22);
        assert!(
            run.ask(2, &name(22, 23, "Rear")).is_err(),
            "busy, not later"
        );
        assert!(run.ask(1, &read(8)).is_ok());
        assert!(run.ask(1, &power(7, 9, 4000)).is_ok(), "the writer goes on");
        run.write(1);
        let saved = run.saved(4000, None);
        let expected = [(1, 9, "saved"), (2, 20, "saved")];
        told_as(&run.end(Ok(saved)), &expected);
        let job = &run.watch.jobs[SERIAL];
        assert!(job.writing.is_none(), "read again after the save");
        assert_eq!(job.clients, BTreeMap::from([(1, 8)]));
    }

    #[test]
    fn names_wait_for_the_settings_and_one_name_for_the_other() {
        let mut run = Running::new();
        run.write(1);
        run.remember_names(1, 5);
        assert!(run.ask(1, &name(5, 8, "Front")).is_ok());
        assert!(run.ask(1, &name(5, 9, "Rear")).is_err(), "not the newest");
        assert!(run.ask(1, &name(8, 9, "Rear")).is_ok());
        assert!(run.ask(1, &power(7, 10, 4000)).is_ok(), "settings go on");
        run.write(1);
        let saved = run.saved(4000, None);
        told_as(&run.end(Ok(saved)), &[(1, 10, "saved")]);
        let job = &run.watch.jobs[SERIAL];
        assert!(job.kind == Kind::Names);
        assert_eq!(job.writing.as_ref().unwrap().asked, [[8]]);
        assert_eq!(job.late.len(), 1, "the second name has not been written");
        let answers = told(&run.watch.finish());
        let numbers: Vec<_> = answers.iter().map(|answer| (answer.0, answer.1)).collect();
        assert_eq!(numbers, [(1, 8), (1, 9)], "both are answered at the end");
    }

    #[test]
    fn a_fan_never_gets_a_speed_as_its_temperature() {
        let value = |raw, code| Some(coldplate_proto::quadro::SoftwareValue { raw, code });
        let mut wanted = SoftwareValues::default();
        wanted[0] = value(1200, 4);
        wanted[1] = value(3300, 5);
        wanted[2] = value(65, 7);
        let mut waits = wanted;
        waits[0] = None;
        waits[2] = None;
        let mut first = wanted;
        first[0] = None;
        let follows = |source| {
            let mut settings = settings();
            settings
                .set("fan1.source".parse().unwrap(), source)
                .unwrap();
            settings
        };

        let mut run = Running::new();
        let reader = run.watch.readers.get_mut(SERIAL).unwrap();
        assert_eq!(reader.safe_values(&wanted, None), waits, "not known yet");
        assert!(reader.unsure);
        reader.settings = Some(follows(5));
        assert_eq!(reader.safe_values(&wanted, None), first);
        assert!(!reader.unsure);
        reader.settings = Some(follows(6));
        assert_eq!(reader.safe_values(&wanted, None), wanted, "a percentage");

        // A fan takes the sensor with a change that is on its way.
        let job = run.watch.jobs.get_mut(SERIAL).unwrap();
        let writing = job.writing.as_mut().unwrap();
        writing.change.after = Report::Settings(follows(5));
        assert_eq!(reader.safe_values(&wanted, job.writing.as_ref()), first);

        run.watch.invalidate();
        let reader = run.watch.readers.get_mut(SERIAL).unwrap();
        assert_eq!(reader.safe_values(&wanted, None), waits, "after a restart");
    }

    #[test]
    fn the_settings_are_read_for_a_value_that_waits_and_kept_from_every_answer() {
        let mut run = Running::new();
        run.write(1);
        let saved = run.saved(3000, None);
        run.end(Ok(saved));
        let reader = run.watch.readers.get_mut(SERIAL).unwrap();
        assert_eq!(reader.settings, Some(preset(&settings(), 3000)));

        reader.settings = None;
        reader.unsure = true;
        let folders = folders(run.folder.path());
        let now = Instant::now();
        run.watch.read_for_feeds(&folders, now);
        assert!(run.watch.jobs.contains_key(SERIAL));
        run.replace_worker(Err("gone".into()));
        assert!(run.watch.settings_answers().is_empty(), "nobody asked");
        run.watch.read_for_feeds(&folders, now);
        assert!(run.watch.jobs.is_empty(), "not again at once");
        run.watch.read_for_feeds(&folders, now + READ_AGAIN);
        assert!(run.watch.jobs.contains_key(SERIAL));
    }

    #[test]
    fn a_software_sensor_shows_the_unit_the_quadro_reports() {
        let mut status = Status::parse(&status()).unwrap();
        status.software_sensors[0] = Some(coldplate_proto::quadro::Temperature(1200));
        status.software_units[0] = 4;
        status.software_sensors[1] = Some(coldplate_proto::quadro::Temperature(1234));
        status.software_units[1] = 6;
        status.software_sensors[2] = None;
        let mut run = Running::new();
        run.watch.listed = vec![SERIAL.to_owned()];
        let reader = run.watch.readers.get_mut(SERIAL).unwrap();
        reader.note_units(&status);
        status.software_sensors[1] = None;
        status.software_units[1] = 0;
        reader.note_units(&status);
        assert!(run.watch.new_units());
        assert!(!run.watch.new_units());
        let shown: Vec<_> = run.watch.sensors().zip(values(Some(&status))).collect();
        let slot = |key: &str| {
            let (info, value) = shown.iter().find(|(info, _)| info.id.ends_with(key))?;
            Some((info.unit, *value))
        };
        assert_eq!(slot("/soft1"), Some((Unit::Rpm, Some(120_000))));
        assert_eq!(slot("/soft2"), Some((Unit::LitrePerHour, None)), "as last");
        assert_eq!(slot("/soft3"), Some((Unit::Celsius, None)));
    }

    #[test]
    fn a_waiting_change_ends_when_the_quadro_restarts() {
        let mut run = Running::new();
        run.write(1);
        run.remember_names(1, 5);
        assert!(run.ask(1, &name(5, 8, "Front")).is_ok());
        assert!(run.ask(1, &name(8, 9, "Rear")).is_ok());
        let reader = run.watch.readers.get_mut(SERIAL).unwrap();
        reader.status = Some(Status::parse(&status()).unwrap());
        let mut restarted = status();
        restarted[0x1B] += 1;
        run.device.write_all(&restarted).unwrap();
        run.watch.check(Instant::now());
        assert!(run.watch.target(SERIAL).is_some(), "it runs again");
        let saved = run.saved(3000, None);
        let (uncertain, changed) = (write::uncertain(), write::changed());
        let expected = [(1, 7, &*uncertain), (1, 8, &*changed), (1, 9, &*changed)];
        told_as(&run.end(Ok(saved)), &expected);
        assert!(run.watch.jobs.is_empty(), "nothing is written any more");
    }

    #[test]
    fn every_change_that_was_not_written_is_answered() {
        let more = |run: &mut Running| {
            run.write(1);
            assert!(run.ask(1, &power(7, 8, 4000)).is_ok());
            assert!(run.ask(1, &power(8, 9, 5000)).is_ok());
        };
        let mut run = Running::new();
        more(&mut run);
        let saved = run.saved(3000, Some("full"));
        let expected = [(1, 7, "saved"), (1, 8, "full"), (1, 9, "full")];
        told_as(&run.end(Ok(saved)), &expected);

        let mut run = Running::new();
        more(&mut run);
        let expected = [(1, 7, "gone"), (1, 8, "gone"), (1, 9, "gone")];
        told_as(&run.end(Err("gone".into())), &expected);

        let mut run = Running::new();
        more(&mut run);
        run.watch.invalidate();
        let uncertain = write::uncertain();
        let expected = [7, 8, 9].map(|query| (1, query, &*uncertain));
        let saved = run.saved(5000, None);
        told_as(&run.end(Ok(saved)), &expected);

        let mut run = Running::new();
        more(&mut run);
        run.watch.invalidate();
        assert!(run.write(2).is_empty());
        let expected = [9, 8].map(|query| (1, query, &*uncertain));
        let saved = run.saved(5000, None);
        told_as(&run.end(Ok(saved)), &expected);

        let mut run = Running::new();
        more(&mut run);
        run.written.fetch_add(2, Ordering::Relaxed);
        let saved = run.saved(5000, None);
        let expected = [(1, 8, "written"), (1, 9, "written"), (1, 9, "saved")];
        told_as(&run.end(Ok(saved)), &expected);
    }

    #[test]
    fn a_read_never_takes_away_what_a_waiting_change_was_made_on() {
        for open in [true, false] {
            let mut run = Running::new();
            run.write(1);
            assert_eq!(run.further.next(Duration::ZERO), None, "the save is due");
            assert!(run.ask(1, &read(8)).is_ok());
            assert!(run.ask(1, &power(7, 9, 4000)).is_ok());
            assert!(run.ask(1, &power(9, 10, 5000)).is_ok());
            if !open {
                run.watch.left(1);
            }
            let saved = run.saved(3000, None);
            let client = if open { 1 } else { NOBODY };
            told_as(&run.end(Ok(saved)), &[(client, 7, "saved")]);
            if open {
                let job = &run.watch.jobs[SERIAL];
                assert!(job.writing.is_none() && job.late.len() == 2);
                let again = (Report::Settings(preset(&settings(), 3000)), None);
                run.replace_worker(Ok((again, None)));
                told_as(&run.watch.settings_answers(), &[(1, 8, "saved")]);
            }
            let writing = run.watch.jobs[SERIAL].writing.as_ref().unwrap();
            let before = Report::Settings(preset(&settings(), 3000));
            assert_eq!(writing.change.original, before);
            assert_eq!(writing.left, !open);
        }
    }

    #[test]
    fn a_name_that_waits_survives_a_read_of_the_names() {
        let mut run = Running::new();
        run.write(1);
        run.remember_names(1, 5);
        assert!(run.ask(1, &read_names(8)).is_ok());
        assert!(run.ask(1, &name(5, 9, "Front")).is_ok());
        let saved = run.saved(3000, None);
        told_as(&run.end(Ok(saved)), &[(1, 7, "saved")]);
        run.replace_worker(Ok(((names(), None), None)));
        told_as(&run.watch.settings_answers(), &[(1, 8, "saved")]);
        let writing = run.watch.jobs[SERIAL].writing.as_ref().unwrap();
        assert_eq!(
            (writing.last, writing.change.original == names()),
            (9, true)
        );
    }

    #[test]
    fn the_service_hears_the_quadro_until_the_last_change_is_saved() {
        let mut run = Running::new();
        run.write(1);
        let reader = run.watch.readers.get_mut(SERIAL).unwrap();
        reader.last = Instant::now().checked_sub(STALE).unwrap() + Duration::from_millis(100);
        reader.status = Some(Status::parse(&status()).unwrap());
        run.device.write_all(&status()).unwrap();
        let (finish, saved) = (run.finish.clone(), run.saved(3000, None));
        let saving = crate::threads::spawn("coldplate-test", move || {
            std::thread::sleep(Duration::from_millis(300));
            finish.send(Ok(saved)).unwrap();
        });
        told_as(&run.watch.finish(), &[(1, 7, "saved")]);
        saving.unwrap().join().unwrap();
    }

    #[test]
    fn what_a_closed_window_changed_last_is_still_written() {
        let mut run = Running::new();
        run.write(1);
        run.remember_names(1, 5);
        assert!(run.ask(1, &name(5, 8, "Front")).is_ok());
        assert!(run.ask(1, &read(9)).is_ok());
        run.watch.left(1);
        let saved = run.saved(3000, None);
        told_as(&run.end(Ok(saved)), &[(NOBODY, 7, "saved")]);
        let writing = run.watch.jobs[SERIAL].writing.as_ref().unwrap();
        assert!(writing.left);
        assert_eq!(writing.asked, [[8]]);
        let answers = told(&run.watch.finish());
        assert_eq!(answers.len(), 1);
        assert_eq!((answers[0].0, answers[0].1), (NOBODY, 8), "for the log");
        assert!(run.watch.left.is_empty());
    }

    #[test]
    fn a_quadro_the_service_can_feed_refuses_direct_writes_until_monitoring_stops() {
        let _no_program_starts = crate::PROGRAM_STARTS.read().unwrap();
        let path =
            std::env::temp_dir().join(format!("coldplate-fed-quadro-{}", std::process::id()));
        File::create(&path).unwrap();
        let serial = "00001-00002";
        let nodes = [Found {
            product_id: USB_PRODUCT_ID,
            name: String::new(),
            serial: serial.to_owned(),
            driver: String::new(),
            node: Some(path.clone()),
            hid: PathBuf::new(),
            usb_interface: String::new(),
        }];
        let mut watch = Watch::default();
        watch.look(&nodes, true);
        let reader = watch.readers.get_mut(serial).unwrap();
        reader.status = Some(Status::default());
        reader.last = Instant::now();
        assert!(watch.target(serial).is_some());
        let refused = Quadro::open_read_write(&path).err().unwrap();
        assert_eq!(held_by(&refused), Some(HeldByColdplate::Service));
        let job = Quadro::open_for_service(&path, true).unwrap();
        watch.look(&nodes, false);
        let refused = Quadro::open_read_write(&path).err().unwrap();
        assert_eq!(held_by(&refused), Some(HeldByColdplate::Service));
        drop(job);
        drop(Quadro::open_read_write(&path).unwrap());
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_closed_window_leaves_the_quadro_write_running_until_it_is_unplugged_or_the_computer_sleeps()
     {
        for end in ["finished", "unplugged", "asleep"] {
            let mut run = Running::new();
            let connection = run.watch.jobs[SERIAL].connection.clone();
            run.watch.left(1);
            assert_eq!(connection.strong_count(), 1);
            let expected = match end {
                "unplugged" => {
                    run.watch.look(&[], true);
                    write::uncertain()
                }
                "asleep" => {
                    run.watch.invalidate();
                    write::uncertain()
                }
                _ => "failed".to_owned(),
            };
            assert_eq!(connection.strong_count(), usize::from(end == "finished"));
            let answers = run.end(Err("failed".into()));
            told_as(&answers, &[(NOBODY, 7, &*expected)]);
        }
    }

    #[test]
    fn a_checked_write_is_told_once_and_keeps_the_quadro_busy_until_the_save_is_answered() {
        for unplugged in [false, true] {
            let mut run = Running::new();
            assert!(run.watch.settings_answers().is_empty());
            if unplugged {
                run.watch.look(&[], true);
                assert!(run.write(1).is_empty());
            } else {
                told_as(&run.write(1), &[(1, 7, "written")]);
                assert!(run.watch.settings_answers().is_empty());
                assert!(run.ask(2, &read(8)).is_ok());
            }
            let answers = run.end(Err("failed".into()));
            assert_eq!(answers.len(), if unplugged { 1 } else { 2 });
            for (_, answer) in &answers {
                assert!(crate::reviews::failure(answer).is_some());
            }
        }
    }
}
