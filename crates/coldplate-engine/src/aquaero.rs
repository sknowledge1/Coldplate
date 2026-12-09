use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_device::aquaero::{AquaeroListener, Error};
use coldplate_device::hidraw;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::aquaero::Readings;

const READ_WAIT: Duration = Duration::from_millis(200);
const STALE: Duration = Duration::from_secs(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

pub type Latest = Arc<Mutex<Option<(Instant, Readings)>>>;
type Problem = Arc<Mutex<Option<String>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FanPart {
    Speed,
    Output,
    Voltage,
    Current,
    Power,
}

impl FanPart {
    const ALL: [Self; 5] = [
        Self::Speed,
        Self::Output,
        Self::Voltage,
        Self::Current,
        Self::Power,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Speed => "speed",
            Self::Output => "output",
            Self::Voltage => "voltage",
            Self::Current => "current",
            Self::Power => "power",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    Temperature(usize),
    Amplifier(usize),
    Flow(usize),
    Fan(usize, FanPart),
}

impl Slot {
    pub fn id(self) -> String {
        match self {
            Self::Temperature(index) => format!("aquaero/temp{}", index + 1),
            Self::Amplifier(index) => format!("aquaero/amplifier{}", index + 1),
            Self::Flow(index) => format!("aquaero/flow{}", index + 1),
            Self::Fan(index, part) => format!("aquaero/fan{}/{}", index + 1, part.key()),
        }
    }

    fn name(self) -> String {
        match self {
            // i18n: a value an aquaero measures; {0} is the number of its temperature input
            Self::Temperature(index) => trf("Temperature input {0}", &[&(index + 1)]),
            // i18n: a value an aquaero measures; {0} is the number of its fan amplifier
            Self::Amplifier(index) => trf("Fan amplifier temperature {0}", &[&(index + 1)]),
            // i18n: a value an aquaero measures; {0} is the number of its flow slot
            Self::Flow(index) => trf("Flow {0}", &[&(index + 1)]),
            // i18n: a value an aquaero measures; {0} is the number of its fan
            Self::Fan(index, FanPart::Speed) => trf("Fan {0} speed", &[&(index + 1)]),
            // i18n: a value an aquaero measures, in percent; {0} is the number of its fan
            Self::Fan(index, FanPart::Output) => trf("Fan {0} output", &[&(index + 1)]),
            // i18n: a value an aquaero measures; {0} is the number of its fan
            Self::Fan(index, FanPart::Voltage) => trf("Fan {0} voltage", &[&(index + 1)]),
            // i18n: a value an aquaero measures; {0} is the number of its fan
            Self::Fan(index, FanPart::Current) => trf("Fan {0} current", &[&(index + 1)]),
            // i18n: a value an aquaero measures, in watts; {0} is the number of its fan
            Self::Fan(index, FanPart::Power) => trf("Fan {0} power consumption", &[&(index + 1)]),
        }
    }

    pub fn unit(self) -> Unit {
        match self {
            Self::Temperature(_) | Self::Amplifier(_) => Unit::Celsius,
            Self::Flow(_) => Unit::LitrePerHour,
            Self::Fan(_, FanPart::Speed) => Unit::Rpm,
            Self::Fan(_, FanPart::Output) => Unit::Percent,
            Self::Fan(_, FanPart::Voltage) => Unit::Volt,
            Self::Fan(_, FanPart::Current) => Unit::Ampere,
            Self::Fan(_, FanPart::Power) => Unit::Watt,
        }
    }
}

pub fn folder_name() -> String {
    // i18n: a folder of values; {0} is a device's name, aquaero, kept as it is
    trf("{0}, read by Coldplate", &[&"aquaero"])
}

pub fn info(slot: Slot) -> HostSensorInfo {
    HostSensorInfo {
        id: slot.id(),
        name: slot.name(),
        unit: slot.unit(),
        folder: vec![folder_name()],
    }
}

pub fn present(readings: &Readings) -> Vec<Slot> {
    let filled = |values: &[bool], slot: fn(usize) -> Slot| {
        values
            .iter()
            .enumerate()
            .filter(|(_, filled)| **filled)
            .map(|(index, _)| slot(index))
            .collect::<Vec<_>>()
    };
    let mut slots = filled(
        &readings.temperatures.map(|value| value.is_some()),
        Slot::Temperature,
    );
    slots.extend(filled(
        &readings.amplifiers.map(|value| value.is_some()),
        Slot::Amplifier,
    ));
    slots.extend(filled(
        &readings.flows.map(|value| value.is_some()),
        Slot::Flow,
    ));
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
        Slot::Temperature(index) => readings.temperatures.get(index)?.map(i64::from),
        Slot::Amplifier(index) => readings.amplifiers.get(index)?.map(i64::from),
        Slot::Flow(index) => readings
            .flows
            .get(index)?
            .map(|tenths| i64::from(tenths) * 10),
        Slot::Fan(index, part) => {
            let fan = fan(index)?;
            Some(match part {
                FanPart::Speed => i64::from(fan.rpm) * 100,
                FanPart::Output => i64::from(fan.power_centipercent),
                FanPart::Voltage => i64::from(fan.voltage_centivolts),
                FanPart::Current => (i64::from(fan.current_milliamps) + 5) / 10,
                FanPart::Power => i64::from(fan.power_centiwatts),
            })
        }
    }
}

pub fn fresh(latest: &Latest, slot: Slot) -> Option<i64> {
    let latest = lock(latest);
    let (at, readings) = latest.as_ref()?;
    if at.elapsed() > STALE {
        return None;
    }
    hundredths(readings, slot)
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
    fn start(node: PathBuf, latest: Latest, problem: Problem) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            let problem = Arc::clone(&problem);
            thread::Builder::new()
                .name("aquaero".to_string())
                .spawn(move || listen(&node, &stop, &latest, &problem))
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

fn listen(node: &Path, stop: &AtomicBool, latest: &Latest, problem: &Problem) {
    let say = |what: String| *lock(problem) = Some(what);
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
    while !stop.load(Ordering::Relaxed) {
        match device.read_status_report(READ_WAIT) {
            Ok(report) => match Readings::from_report(&report) {
                Ok(readings) if !stop.load(Ordering::Relaxed) => {
                    *lock(latest) = Some((Instant::now(), readings));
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
    serial: String,
    node: PathBuf,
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
    fn new(node: PathBuf, serial: String) -> Self {
        Self {
            serial,
            node,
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
    reached: BTreeSet<String>,
    missing: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self {
            serial: None,
            state: State::Waiting,
            reached: BTreeSet::new(),
            missing: false,
        }
    }
}

#[derive(Default)]
pub struct Watch {
    followed: Option<Followed>,
    reached: BTreeSet<String>,
    said: Option<String>,
    missing: bool,
}

impl Watch {
    pub fn look(&mut self, wanted: bool) -> bool {
        let reached = if wanted {
            AquaeroListener::find().unwrap_or_default()
        } else {
            Vec::new()
        };
        let found = reached
            .iter()
            .min()
            .map(|(serial, node)| (node.clone(), serial.clone()));
        self.reached = reached.into_iter().map(|(serial, _)| serial).collect();
        self.missing = wanted && found.is_none();
        let listed = self
            .followed
            .as_ref()
            .is_some_and(|followed| !followed.seen.is_empty());
        if let (Some((node, serial)), Some(followed)) = (&found, &mut self.followed)
            && followed.serial == *serial
        {
            if followed.node != *node {
                followed.node.clone_from(node);
                followed.listener = None;
                followed.failures = 0;
                followed.retry = Instant::now();
            }
            return false;
        }
        if found.is_none() && self.followed.is_none() {
            return false;
        }
        self.followed = found.map(|(node, serial)| Followed::new(node, serial));
        self.said = None;
        listed
    }

    pub fn check(&mut self, now: Instant) -> (bool, Option<String>) {
        let Some(followed) = &mut self.followed else {
            let problem = news(
                &mut self.said,
                self.missing.then(|| State::NoInterface.text()),
            );
            return (false, problem);
        };
        let taken = lock(&followed.problem).take();
        if taken.is_some() {
            followed.failing.clone_from(&taken);
        }
        let problem = news(&mut self.said, taken);
        if followed.listener.as_ref().is_some_and(Listener::finished) {
            followed.listener = None;
            let wait = FIRST_RETRY.saturating_mul(1 << followed.failures.min(6));
            followed.retry = now + wait.min(LONGEST_RETRY);
            followed.failures = followed.failures.saturating_add(1);
        }
        if followed.listener.is_none() && now >= followed.retry {
            followed.listener = Some(Listener::start(
                followed.node.clone(),
                Arc::clone(&followed.latest),
                Arc::clone(&followed.problem),
            ));
        }
        let mut grown = false;
        let latest = lock(&followed.latest);
        if let Some((at, readings)) = latest.as_ref()
            && followed.checked != Some(*at)
        {
            followed.checked = Some(*at);
            followed.failures = 0;
            followed.failing = None;
            for slot in present(readings) {
                grown |= followed.seen.insert(slot);
            }
        }
        (grown, problem.map(|problem| State::Failed(problem).text()))
    }

    pub fn state(&self, serial: &str, on: bool) -> State {
        if !on {
            return State::Off;
        }
        let Some(followed) = &self.followed else {
            return if self.missing {
                State::NoInterface
            } else {
                State::Waiting
            };
        };
        if followed.serial != serial {
            return if self.reached.contains(serial) {
                State::Elsewhere
            } else {
                State::NoInterface
            };
        }
        let heard = lock(&followed.latest).as_ref().map(|(at, _)| at.elapsed());
        match (heard, &followed.failing) {
            (Some(age), _) if age <= STALE => State::Reading,
            (_, Some(problem)) => State::Failed(problem.clone()),
            (None, None) if followed.since.elapsed() <= STALE => State::Waiting,
            _ => State::Silent,
        }
    }

    pub fn key(&self, on: bool) -> Shown {
        let serial = self
            .followed
            .as_ref()
            .map(|followed| followed.serial.clone());
        let state = self.state(serial.as_deref().unwrap_or_default(), on);
        Shown {
            serial,
            state,
            reached: self.reached.clone(),
            missing: self.missing,
        }
    }

    pub fn listed(&self) -> Option<(Latest, Vec<Slot>)> {
        let followed = self.followed.as_ref()?;
        Some((
            Arc::clone(&followed.latest),
            followed.seen.iter().copied().collect(),
        ))
    }

    pub fn woke(&mut self) {
        if let Some(followed) = &mut self.followed {
            *lock(&followed.latest) = None;
            followed.since = Instant::now();
        }
    }
}
