mod undo;
pub(crate) mod write;

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_device::quadro::{Feed, Monitor};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{Part, Target};
use coldplate_ipc::{Event, HostSensorInfo, Request, hex};
use coldplate_proto::quadro::{
    Fan, Names, STATUS_REPORT_ID, Settings, SoftwareSensor, Status, TemperatureSensor,
    USB_PRODUCT_ID,
};
use coldplate_proto::versions::{self, Look};

use crate::readings::{FanPart, Slot, Source, SpeedInput, serial_id};
use crate::reviews::{NOBODY, Reviews};

const STALE: Duration = Duration::from_secs(10);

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

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    slots().map(move |slot| {
        let status = status?;
        match slot {
            Slot::Temperature(index) => Some(i64::from(status.temperatures[index]?.0)),
            Slot::Software(index) => {
                let value = status.software_sensors[index]?;
                (status.software_units[index] == 3).then_some(i64::from(value.0))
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

impl Report {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Settings(s) => s.as_report(),
            Self::Names(n) => n.as_report(),
        }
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

    fn edit(&self, request: &Request, previous: Option<&Self>) -> Result<Self, String> {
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
    ) -> Result<JoinHandle<Result<Answer, String>>, String> {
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
            Ok((report, previous))
        })
        .map_err(|error| crate::threads::problem(&error))
    }
}

struct Reader {
    found: Found,
    feed: Option<(Arc<Monitor>, Feed)>,
    feed_problem: String,
    hid: Option<Arc<Monitor>>,
    last: Instant,
    status: Option<Status>,
    new_status: bool,
    problem: String,
    listed: bool,
    reviews: Reviews<Answer, Kind>,
}

impl Reader {
    fn new(found: &Found) -> Self {
        Self {
            found: found.clone(),
            feed: None,
            feed_problem: String::new(),
            hid: None,
            last: Instant::now(),
            status: None,
            new_status: false,
            problem: tr("Waiting for the first QUADRO status report."),
            listed: false,
            reviews: Reviews::default(),
        }
    }

    fn invalidate(&mut self) {
        self.feed = None;
        self.feed_problem.clear();
        self.reviews = Reviews::default();
    }

    fn target(&self) -> Option<Target> {
        if self.last.elapsed() > Duration::from_secs(3) {
            return None;
        }
        self.status.as_ref().map(Target::from_status)
    }

    fn send(&mut self, session: &crate::session::Session) -> std::io::Result<()> {
        let Some((reserved, values)) = self
            .hid
            .clone()
            .zip(self.target().and_then(|t| session.quadro_values(&t)))
        else {
            self.feed = None;
            return Ok(());
        };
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
        feed.send(values)?;
        if empty {
            self.feed = None;
        }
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
            if self
                .status
                .as_ref()
                .is_some_and(|old| !old.same_session(&status))
                || now.saturating_duration_since(self.last) > STALE
            {
                self.invalidate();
            }
            self.last = now;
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
    /// The client and the number of each request, until its write reads back.
    asked: VecDeque<(u64, u32)>,
}

struct Job {
    connection: Weak<()>,
    writing: Option<Writing>,
    written: Arc<AtomicUsize>,
    kind: Kind,
    worker: JoinHandle<Result<Answer, String>>,
    waiting: BTreeMap<u64, u32>,
    clients: BTreeMap<u64, u32>,
    /// Changes that can only start once this job has ended.
    late: Vec<(u64, Request)>,
    undo: (PathBuf, Target),
}

pub(crate) fn refusal(request: &Request, problem: String) -> Option<Event> {
    let (serial, query, kind) = match request {
        Request::ReadQuadroSettings { serial, query }
        | Request::ApplyQuadroSettings { serial, query, .. } => (serial, query, Kind::Settings),
        Request::ReadQuadroNames { serial, query }
        | Request::ApplyQuadroNames { serial, query, .. } => (serial, query, Kind::Names),
        _ => return None,
    };
    Some(kind.reply(serial, *query, Err(problem), None))
}

#[derive(Default)]
pub(crate) struct Watch {
    readers: BTreeMap<String, Reader>,
    listed: Vec<String>,
    jobs: BTreeMap<String, Job>,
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
        for reader in self.readers.values_mut() {
            let problem = match reader.send(session) {
                Ok(()) => String::new(),
                Err(error) => {
                    reader.feed = None;
                    let name = Source::quadro(&reader.found.serial).name;
                    trf(
                        "Cannot send software sensors to {0}. Check USB access and close other programs using the interface. {1}",
                        &[&name, &error],
                    )
                }
            };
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
        folder: &Path,
    ) -> Result<(), String> {
        let (serial, query, kind, read) = match request {
            Request::ReadQuadroSettings { serial, query } => (serial, *query, Kind::Settings, None),
            Request::ReadQuadroNames { serial, query } => (serial, *query, Kind::Names, None),
            Request::ApplyQuadroSettings {
                serial,
                query,
                read,
                ..
            } => (serial, *query, Kind::Settings, Some(*read)),
            Request::ApplyQuadroNames {
                serial,
                query,
                read,
                ..
            } => (serial, *query, Kind::Names, Some(*read)),
            _ => return Err(write::changed()),
        };
        let Some(reader) = self
            .readers
            .get_mut(serial)
            .filter(|r| r.last.elapsed() <= STALE)
        else {
            return Err(tr("Wait for live readings from this QUADRO and try again."));
        };
        let status = reader.status.as_ref().ok_or_else(write::changed)?;
        let connection = reader.reviews.connection();
        if let Some(job) = self.jobs.get_mut(serial) {
            let busy = || {
                Err(tr(
                    "This QUADRO is busy. Wait for it to finish and read it again.",
                ))
            };
            if !job.connection.ptr_eq(&connection) {
                return busy();
            }
            if let Some(read) = read {
                match &mut job.writing {
                    Some(writing) if job.kind == kind => {
                        if job.clients.get(&client) != Some(&read) {
                            return busy();
                        }
                        let now = &writing.change;
                        let next = now.then(now.after.edit(request, Some(&now.original))?);
                        if writing.further.add(next.clone()) {
                            writing.change = next;
                            writing.asked.push_back((client, query));
                            job.clients.insert(client, query);
                            return Ok(());
                        }
                    }
                    _ => {}
                }
                job.late.push((client, request.clone()));
                return Ok(());
            }
            let clients = if kind == job.kind {
                &mut job.clients
            } else {
                &mut job.waiting
            };
            clients.insert(client, query);
            reader.reviews.take(client, kind);
            return Ok(());
        }
        let undo = (folder.to_owned(), Target::from_status(status));
        let written = Arc::<AtomicUsize>::default();
        let mut writing = None;
        let worker = if let Some(read) = read {
            let (_, (before, previous)) = reader
                .reviews
                .approved(client, kind, read)
                .ok_or_else(write::changed)?;
            let after = before.edit(request, previous.as_ref())?;
            let found = reader.found.clone();
            let expected = status.clone();
            let connection = connection.clone();
            let folder = folder.to_owned();
            let written = Arc::clone(&written);
            let change = write::Change {
                original: before,
                after,
            };
            let further = Arc::<write::Further>::default();
            writing = Some(Writing {
                change: change.clone(),
                further: Arc::clone(&further),
                asked: VecDeque::from([(client, query)]),
            });
            reader.reviews.clear(&kind);
            crate::threads::spawn("QUADRO write", move || {
                write::run(
                    found, expected, connection, folder, written, further, change,
                )
                .map(|done| (done.after, Some(done.original)))
            })
            .map_err(|error| crate::threads::problem(&error))?
        } else {
            reader.reviews.take(client, kind);
            kind.read(reader.hid.clone().ok_or_else(write::changed)?, undo.clone())?
        };
        self.jobs.insert(
            serial.to_owned(),
            Job {
                connection,
                writing,
                written,
                kind,
                waiting: BTreeMap::new(),
                worker,
                clients: BTreeMap::from([(client, query)]),
                late: Vec::new(),
                undo,
            },
        );
        Ok(())
    }

    pub fn left(&mut self, client: u64) {
        for job in self.jobs.values_mut() {
            job.clients.remove(&client);
            job.waiting.remove(&client);
            job.late.retain(|(waiting, _)| *waiting != client);
        }
        for reader in self.readers.values_mut() {
            reader.reviews.left(client);
        }
    }

    pub fn finish(&mut self) {
        for job in std::mem::take(&mut self.jobs)
            .into_values()
            .filter(|j| j.writing.is_some())
        {
            let _ = job.worker.join();
        }
    }

    pub fn settings_answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        let mut queued = Vec::new();
        let mut late = Vec::new();
        for (serial, job) in &mut self.jobs {
            let Some(writing) = &mut job.writing else {
                continue;
            };
            let written = job.written.swap(0, Ordering::Relaxed);
            let told = writing.asked.drain(..written.min(writing.asked.len()));
            if job.kind != Kind::Settings || job.connection.strong_count() == 0 {
                continue;
            }
            let clients = &job.clients;
            answers.extend(told.filter(|(client, _)| clients.contains_key(client)).map(
                |(client, query)| {
                    let serial = serial.clone();
                    (
                        client,
                        Event::QuadroWritten {
                            serial,
                            query,
                            more: true,
                        },
                    )
                },
            ));
        }
        for (serial, job) in self.jobs.extract_if(.., |_, job| job.worker.is_finished()) {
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
            let report = result
                .as_ref()
                .map(|(s, _)| hex::encode(s.bytes()))
                .map_err(Clone::clone);
            let previous = result
                .as_ref()
                .ok()
                .and_then(|(_, p)| p.as_ref())
                .map(|p| hex::encode(p.bytes()));
            if job.writing.is_some() && job.clients.is_empty() {
                let answer = job.kind.reply(&serial, 0, report.clone(), None);
                answers.push((NOBODY, answer));
            }
            for (client, query) in job.clients {
                if let (Some(reader), Ok((data, kept))) = (&mut reader, &result) {
                    reader
                        .reviews
                        .remember(client, job.kind, query, (data.clone(), kept.clone()));
                }
                answers.push((
                    client,
                    job.kind
                        .reply(&serial, query, report.clone(), previous.clone()),
                ));
            }
            late.extend(
                job.late
                    .into_iter()
                    .map(|(client, request)| (client, request, job.undo.0.clone())),
            );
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
                .and_then(|hid| kind.read(hid, job.undo.clone()))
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
                        undo: job.undo,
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
        for (client, request, folder) in late {
            if let Err(problem) = self.settings(&request, client, &folder)
                && let Some(answer) = refusal(&request, problem)
            {
                answers.push((client, answer));
            }
        }
        answers
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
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
mod tests {
    use std::fs::{self, File};
    use std::path::PathBuf;

    use coldplate_device::hidraw::{HeldByColdplate, held_by};
    use coldplate_device::quadro::Quadro;

    use super::*;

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

    fn writing(asked: &[(u64, u32)]) -> Writing {
        let original = settings();
        Writing {
            change: write::Change {
                after: Report::Settings(preset(&original, 3000)),
                original: Report::Settings(original),
            },
            further: Arc::default(),
            asked: asked.iter().copied().collect(),
        }
    }

    fn power(read: u32, query: u32, value: i32) -> Request {
        Request::ApplyQuadroSettings {
            serial: "00001-00002".into(),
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
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("hidraw");
        File::create(&path).unwrap();
        let serial = "00001-00002";
        let nodes = [Found {
            product_id: USB_PRODUCT_ID,
            name: String::new(),
            serial: serial.to_owned(),
            driver: String::new(),
            node: Some(path),
            hid: PathBuf::new(),
            usb_interface: String::new(),
        }];
        let mut watch = Watch::default();
        watch.look(&nodes, true);
        let reader = watch.readers.get_mut(serial).unwrap();
        reader.status = Some(Status::default());
        reader.last = Instant::now();
        let written = Arc::<AtomicUsize>::default();
        let (finish, finished) = std::sync::mpsc::channel::<Answer>();
        let writing = writing(&[(1, 7)]);
        let further = Arc::clone(&writing.further);
        let job = Job {
            connection: reader.reviews.connection(),
            writing: Some(writing),
            written: Arc::clone(&written),
            kind: Kind::Settings,
            worker: crate::threads::spawn("coldplate-test", move || Ok(finished.recv().unwrap()))
                .unwrap(),
            waiting: BTreeMap::new(),
            clients: BTreeMap::from([(1, 7)]),
            late: Vec::new(),
            undo: (
                folder.path().into(),
                Target::from_status(&Status::default()),
            ),
        };
        watch.jobs.insert(serial.to_owned(), job);
        written.fetch_add(1, Ordering::Relaxed);
        assert_eq!(watch.settings_answers().len(), 1);

        assert!(
            watch
                .settings(&power(7, 8, 4000), 2, folder.path())
                .is_err()
        );
        assert!(
            watch
                .settings(&power(6, 8, 4000), 1, folder.path())
                .is_err()
        );
        assert!(
            watch
                .settings(&power(7, 8, 10_001), 1, folder.path())
                .is_err()
        );
        assert!(watch.settings(&power(7, 8, 4000), 1, folder.path()).is_ok());
        assert!(watch.settings_answers().is_empty(), "not written yet");
        let next = further.next(Duration::ZERO).unwrap();
        assert_eq!(next.original, Report::Settings(settings()));
        assert_eq!(next.after, Report::Settings(preset(&settings(), 4000)));
        written.fetch_add(1, Ordering::Relaxed);
        let told = Event::QuadroWritten {
            serial: serial.to_owned(),
            query: 8,
            more: true,
        };
        assert_eq!(watch.settings_answers(), [(1, told)]);

        assert_eq!(further.next(Duration::ZERO), None, "the save is due");
        assert!(watch.settings(&power(8, 9, 5000), 1, folder.path()).is_ok());
        assert_eq!(watch.jobs[serial].late.len(), 1);
        finish.send((next.after, Some(next.original))).unwrap();
        while !watch.jobs[serial].worker.is_finished() {
            std::thread::yield_now();
        }
        let answers = watch.settings_answers();
        let previous = Some(hex::encode(settings().as_report()));
        assert!(matches!(
            &answers[..],
            [(1, Event::QuadroSettings { query: 8, report: Ok(_), previous: kept, .. })]
                if *kept == previous
        ));
        let job = &watch.jobs[serial];
        assert_eq!(job.clients, BTreeMap::from([(1, 9)]));
        let change = &job.writing.as_ref().unwrap().change;
        assert_eq!(change.original, Report::Settings(preset(&settings(), 4000)));
        assert_eq!(change.after, Report::Settings(preset(&settings(), 5000)));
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
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hidraw");
            File::create(&path).unwrap();
            let serial = "00001-00002";
            let nodes = [Found {
                product_id: USB_PRODUCT_ID,
                name: String::new(),
                serial: serial.to_owned(),
                driver: String::new(),
                node: Some(path),
                hid: PathBuf::new(),
                usb_interface: String::new(),
            }];
            let mut watch = Watch::default();
            watch.look(&nodes, true);
            let reader = watch.readers.get_mut(serial).unwrap();
            reader.last = Instant::now();
            let connection = reader.reviews.connection();
            let target = Target::from_status(&Status::default());
            let (finish, finished) = std::sync::mpsc::channel();
            let job = Job {
                connection: connection.clone(),
                writing: Some(writing(&[(1, 7)])),
                written: Arc::default(),
                kind: Kind::Settings,
                worker: crate::threads::spawn("coldplate-test", move || {
                    finished.recv().unwrap();
                    Err("failed".to_owned())
                })
                .unwrap(),
                waiting: BTreeMap::new(),
                clients: BTreeMap::from([(1, 7)]),
                late: Vec::new(),
                undo: (folder.path().into(), target),
            };
            watch.jobs.insert(serial.to_owned(), job);
            watch.left(1);
            assert_eq!(connection.strong_count(), 1);
            let expected = match end {
                "unplugged" => {
                    watch.look(&[], true);
                    write::uncertain()
                }
                "asleep" => {
                    watch.invalidate();
                    write::uncertain()
                }
                _ => "failed".to_owned(),
            };
            assert_eq!(connection.strong_count(), usize::from(end == "finished"));
            finish.send(()).unwrap();
            while !watch.jobs[serial].worker.is_finished() {
                std::thread::yield_now();
            }
            let answers = watch.settings_answers();
            assert_eq!(answers.len(), 1);
            assert_eq!(answers[0].0, NOBODY);
            assert_eq!(crate::reviews::failure(&answers[0].1), Some(&*expected));
        }
    }

    #[test]
    fn a_checked_write_is_told_once_and_keeps_the_quadro_busy_until_the_save_is_answered() {
        for unplugged in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("hidraw");
            File::create(&path).unwrap();
            let serial = "00001-00002";
            let nodes = [Found {
                product_id: USB_PRODUCT_ID,
                name: String::new(),
                serial: serial.to_owned(),
                driver: String::new(),
                node: Some(path),
                hid: PathBuf::new(),
                usb_interface: String::new(),
            }];
            let mut watch = Watch::default();
            watch.look(&nodes, true);
            let reader = watch.readers.get_mut(serial).unwrap();
            reader.status = Some(Status::default());
            reader.last = Instant::now();
            let written = Arc::<AtomicUsize>::default();
            let (finish, finished) = std::sync::mpsc::channel();
            let job = Job {
                connection: reader.reviews.connection(),
                writing: Some(writing(&[(1, 7)])),
                written: Arc::clone(&written),
                kind: Kind::Settings,
                worker: crate::threads::spawn("coldplate-test", move || {
                    finished.recv().unwrap();
                    Err("failed".to_owned())
                })
                .unwrap(),
                waiting: BTreeMap::new(),
                clients: BTreeMap::from([(1, 7)]),
                late: Vec::new(),
                undo: (
                    folder.path().into(),
                    Target::from_status(&Status::default()),
                ),
            };
            watch.jobs.insert(serial.to_owned(), job);
            assert!(watch.settings_answers().is_empty());
            written.fetch_add(1, Ordering::Relaxed);
            if unplugged {
                watch.look(&[], true);
                assert!(watch.settings_answers().is_empty());
            } else {
                let told = Event::QuadroWritten {
                    serial: serial.to_owned(),
                    query: 7,
                    more: true,
                };
                assert_eq!(watch.settings_answers(), [(1, told)]);
                assert!(watch.settings_answers().is_empty());
                let read = Request::ReadQuadroSettings {
                    serial: serial.to_owned(),
                    query: 8,
                };
                assert!(watch.settings(&read, 1, folder.path()).is_ok());
            }
            finish.send(()).unwrap();
            while !watch.jobs[serial].worker.is_finished() {
                std::thread::yield_now();
            }
            let answers = watch.settings_answers();
            assert_eq!(answers.len(), 1);
            assert!(crate::reviews::failure(&answers[0].1).is_some());
        }
    }
}
