mod aquaero;
mod pump;
mod quadro;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use aws_lc_rs::digest;
use coldplate_ipc::aquaero::Names;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, HostSensorInfo, Request, SeenDevice, SettingChange};
use serde_json::{Value, json};

use super::{PageAsk, hex, refusal};
use crate::readings::Source;
use crate::session::Ask;

const READ_WAIT: Duration = Duration::from_secs(20);
const WRITE_WAIT: Duration = Duration::from_secs(50);
const RETRY: Duration = Duration::from_secs(30);
const LOOK_AGAIN: Duration = Duration::from_secs(60);
const STILL_WANTED: Duration = Duration::from_secs(60);
const MOST_WAITING: usize = 8;
const MOST_UNDO: usize = 20;
const MOST_MODES: usize = 4;

type Modes = [Option<i32>; MOST_MODES];

#[derive(Debug, Clone, PartialEq)]
enum Edit {
    Settings(Vec<SettingChange>),
    Name(coldplate_ipc::quadro::NameChange),
    Output(coldplate_proto::d5next::Channel, Vec<SettingChange>),
    Offset(i16),
    Aquaero(aquaero::Change),
    FanPower(u8),
    FanPowerBack(u8),
}

struct Check {
    once: Option<String>,
    line: String,
}

impl Check {
    fn once(key: impl Into<String>, line: String) -> Self {
        let once = Some(key.into());
        Self { once, line }
    }

    fn now(line: String) -> Self {
        Self { once: None, line }
    }
}

enum Held {
    Quadro(quadro::Held),
    D5Next(pump::D5Next),
    Xt(pump::Xt),
    Aquaero(aquaero::Held),
    Readings,
}

impl Held {
    fn new(product: u16) -> Self {
        match product {
            coldplate_proto::quadro::USB_PRODUCT_ID => Self::Quadro(quadro::Held::default()),
            coldplate_proto::d5next::USB_PRODUCT_ID => Self::D5Next(pump::D5Next::default()),
            coldplate_proto::aquastream_xt::USB_PRODUCT_ID => Self::Xt(pump::Xt::default()),
            coldplate_proto::aquaero::USB_PRODUCT_ID => Self::Aquaero(aquaero::Held::default()),
            _ => Self::Readings,
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Aquaero(_) => 0,
            Self::Quadro(_) => 1,
            Self::D5Next(_) => 2,
            Self::Xt(_) => 3,
            Self::Readings => 4,
        }
    }

    fn parts(&self) -> usize {
        match self {
            Self::Quadro(_) => 2,
            Self::Readings => 0,
            _ => 1,
        }
    }

    fn part_of(ask: &Ask, back: Option<&Edit>) -> usize {
        usize::from(match ask {
            Ask::Undo { .. } => matches!(back, Some(Edit::Name(_))),
            other => matches!(other, Ask::Name { .. }),
        })
    }

    fn has(&self, part: usize) -> bool {
        match self {
            Self::Quadro(held) if part == 1 => held.names.is_some(),
            Self::Quadro(held) => held.settings.is_some(),
            Self::D5Next(held) => held.0.is_some(),
            Self::Xt(held) => held.0.is_some(),
            Self::Aquaero(held) => held.0.is_some(),
            Self::Readings => true,
        }
    }

    fn missing(&self) -> Option<usize> {
        (0..self.parts()).find(|&part| !self.has(part))
    }

    fn read(&self, part: usize, serial: &str, query: u32) -> Request {
        let serial = serial.to_owned();
        match (self, part) {
            (Self::Quadro(_), 1) => Request::ReadQuadroNames { serial, query },
            (Self::Quadro(_), _) => Request::ReadQuadroSettings { serial, query },
            (Self::Xt(_), _) => Request::AquastreamXtSettings {
                serial,
                query,
                edit: None,
            },
            (Self::Aquaero(_), _) => Request::ReadAquaeroSettings { serial, query },
            (Self::D5Next(_) | Self::Readings, _) => Request::ReadD5NextSettings { serial, query },
        }
    }

    fn take(&mut self, event: &Event) -> Result<(), String> {
        match self {
            Self::Quadro(held) => held.take(event),
            Self::D5Next(held) => held.take(event),
            Self::Xt(held) => held.take(event),
            Self::Aquaero(held) => held.take(event),
            Self::Readings => Ok(()),
        }
    }

    fn edit(&self, ask: &Ask) -> Result<Edit, String> {
        match self {
            Self::Quadro(held) => held.edit(ask),
            Self::D5Next(held) => held.edit(ask),
            Self::Xt(held) => held.edit(ask),
            Self::Aquaero(held) => held.edit(ask),
            Self::Readings => Err(not_here()),
        }
    }

    fn checks(&self, edit: &Edit) -> Result<Vec<Check>, String> {
        match self {
            Self::Quadro(held) => held.checks(edit),
            Self::D5Next(held) => held.checks(edit),
            Self::Xt(held) => held.checks(edit),
            Self::Aquaero(held) => held.checks(edit),
            Self::Readings => Err(not_here()),
        }
    }

    fn request(&self, edit: &Edit, serial: &str, read: u32, query: u32) -> Option<Request> {
        let serial = serial.to_owned();
        match self {
            Self::Quadro(held) => held.request(edit, serial, read, query),
            Self::D5Next(_) => pump::D5Next::request(edit, serial, read, query),
            Self::Xt(_) => pump::Xt::request(edit, serial, read, query),
            Self::Aquaero(_) => aquaero::Held::request(edit, serial, read, query),
            Self::Readings => None,
        }
    }

    fn back(&self, edit: &Edit) -> Option<Edit> {
        match self {
            Self::Quadro(held) => held.back(edit),
            Self::D5Next(held) => held.back(edit),
            Self::Xt(held) => held.back(edit),
            Self::Aquaero(held) => held.back(edit),
            Self::Readings => None,
        }
    }

    fn still(&self, undo: &Undo) -> bool {
        match (self, &undo.back) {
            (Self::Xt(held), Edit::FanPowerBack(to)) => held.can_go_back(&undo.wrote, *to),
            (Self::Aquaero(held), _) if held.stored() != undo.left => false,
            (_, back) => self.back(back).as_ref() == Some(&undo.wrote),
        }
    }

    fn stored(&self) -> Option<aquaero::Stored> {
        match self {
            Self::Aquaero(held) => held.stored(),
            _ => None,
        }
    }

    fn modes(&self) -> Modes {
        match self {
            Self::Quadro(held) => held.modes(),
            Self::D5Next(held) => held.modes(),
            _ => Modes::default(),
        }
    }

    fn view(&self, has: &dyn Fn(&str) -> bool, names: &Names) -> Value {
        match self {
            Self::Quadro(held) => held.view(has),
            Self::D5Next(held) => held.view(),
            Self::Xt(held) => held.view(),
            Self::Aquaero(held) => held.view(has, names),
            Self::Readings => json!({ "fans": [] }),
        }
    }
}

fn not_here() -> String {
    tr("The web page does not change this setting.")
}

fn no_answer() -> String {
    tr("The device did not answer in time. Check the cooling and try again.")
}

struct Undo {
    id: u64,
    back: Edit,
    wrote: Edit,
    left: Option<aquaero::Stored>,
    modes: [Modes; 2],
}

struct Job {
    ask: Ask,
    confirm: Vec<String>,
    reply: Sender<String>,
    queued: Instant,
    again: bool,
}

struct Work {
    query: u32,
    part: usize,
    writes: Option<(Edit, Option<Edit>)>,
    since: Instant,
}

struct Unit {
    id: String,
    product: u16,
    serial: String,
    name: String,
    full: String,
    fan_names: Vec<String>,
    own_names: Names,
    problem: String,
    linux: bool,
    aquabus: bool,
    profile: Option<u8>,
    held: Held,
    reviews: [Option<u32>; 2],
    stale: [bool; 2],
    trouble: String,
    retry_at: Option<Instant>,
    read_at: Option<Instant>,
    work: Option<Work>,
    waiting: VecDeque<Job>,
    undo: Vec<Undo>,
    modes: Modes,
}

struct Counts {
    query: u32,
    undo: u64,
}

impl Unit {
    fn new(source: Source, seen: &SeenDevice) -> Self {
        Self {
            id: source.prefix,
            full: source.name,
            product: seen.product,
            serial: seen.serial.clone(),
            name: seen.name.clone(),
            fan_names: Vec::new(),
            own_names: Names::default(),
            problem: String::new(),
            linux: false,
            aquabus: false,
            profile: None,
            held: Held::new(seen.product),
            reviews: [None; 2],
            stale: [true; 2],
            trouble: String::new(),
            retry_at: None,
            read_at: None,
            work: None,
            waiting: VecDeque::new(),
            undo: Vec::new(),
            modes: Modes::default(),
        }
    }

    fn seen(&mut self, seen: &SeenDevice) {
        let usb = seen.hwmon.as_ref().map(|linux| linux.usb_problem.as_str());
        let problem = match (seen.unreachable, seen.reading_problem(), usb) {
            (true, "", _) => tr("Linux has no hidraw device file for this device."),
            (_, "", Some(problem)) => problem.to_owned(),
            (_, problem, _) => problem.to_owned(),
        };
        let profile = seen
            .quadro_target
            .as_ref()
            .and_then(|target| target.profile);
        let changed = profile.is_some() && self.profile.is_some() && profile != self.profile;
        if changed || (problem.is_empty() && !self.problem.is_empty()) {
            self.look_again();
        }
        if changed {
            self.undo.clear();
            self.modes = Modes::default();
        }
        if profile.is_some() {
            self.profile = profile;
        }
        self.problem = problem;
        if let Some(status) = seen.aquaero4.as_ref().filter(|s| !s.fans.is_empty()) {
            self.fan_names.clone_from(&status.fans);
        }
        self.linux = seen.hwmon.is_some();
        self.name.clone_from(&seen.name);
    }

    fn look_again(&mut self) {
        self.stale = [true; 2];
        self.reviews = [None; 2];
        self.retry_at = None;
    }

    fn answer(&mut self, answer: String) {
        if let Some(job) = self.waiting.pop_front() {
            let _ = job.reply.send(answer);
        }
    }

    fn failed(&mut self, message: &str, now: Instant) {
        let Some(work) = self.work.take() else {
            return;
        };
        self.reviews = [None; 2];
        self.stale = [true; 2];
        if work.writes.is_some() {
            self.retry_at = None;
        } else {
            message.clone_into(&mut self.trouble);
            self.retry_at = Some(now + RETRY);
        }
        self.answer(refusal(message));
    }

    fn not_started(&mut self, message: &str, now: Instant) {
        let writes = self.work.as_ref().is_some_and(|work| work.writes.is_some());
        match self.waiting.front_mut() {
            Some(job) if writes && !job.again => {
                job.again = true;
                self.work = None;
                self.reviews = [None; 2];
            }
            _ => self.failed(message, now),
        }
    }

    fn token(&self, check: &Check, edit: &Edit) -> String {
        match &check.once {
            Some(key) => format!("once/{}{key}", self.id),
            None => {
                let whole = format!("{edit:?}{:?}{}", self.held.back(edit), check.line);
                let hash = digest::digest(&digest::SHA256, whole.as_bytes());
                format!("now/{}", hex(&hash.as_ref()[..8]))
            }
        }
    }

    fn prepare(&self, job: &Job) -> Result<(Edit, u32), String> {
        let message = |message: String| refusal(&message);
        let edit = match (&job.ask, self.undo.last()) {
            (Ask::Undo { id }, Some(undo)) if undo.id == *id => undo.back.clone(),
            (Ask::Undo { .. }, _) => {
                return Err(refusal(&tr("This change can no longer be undone.")));
            }
            (ask, _) => self.held.edit(ask).map_err(message)?,
        };
        let mut checks = vec![Check::once(
            "untested",
            // i18n: a question on the web page before the first change to a device; {0} is a device name such as QUADRO
            trf(
                "Changing settings of the {0} has not yet been tested on real hardware. Check the cooling after the change.",
                &[&self.name],
            ),
        )];
        if self.aquabus {
            checks.push(Check::once("aquabus", aquabus_note()));
        }
        checks.extend(self.held.checks(&edit).map_err(message)?);
        let open: Vec<(String, String)> = checks
            .into_iter()
            .map(|check| (self.token(&check, &edit), check.line))
            .filter(|(token, _)| !job.confirm.contains(token))
            .collect();
        if !open.is_empty() {
            let (tokens, lines): (Vec<_>, Vec<_>) = open.into_iter().unzip();
            let asked = json!({ "ok": false, "error": null, "question": lines, "confirm": tokens });
            return Err(asked.to_string());
        }
        let part = Held::part_of(&job.ask, self.undo.last().map(|undo| &undo.back));
        self.reviews[part]
            .map(|review| (edit, review))
            .ok_or_else(|| refusal(&tr("Coldplate's service did not answer.")))
    }

    fn begin(&mut self, now: Instant, counts: &mut Counts, part: usize) -> u32 {
        counts.query = counts.query.wrapping_add(1).max(1);
        self.work = Some(Work {
            query: counts.query,
            part,
            writes: None,
            since: now,
        });
        counts.query
    }

    fn next(&mut self, now: Instant, viewed: bool, counts: &mut Counts) -> Option<Request> {
        if let Some(work) = &self.work {
            let most = if work.writes.is_some() {
                WRITE_WAIT
            } else {
                READ_WAIT
            };
            if now.saturating_duration_since(work.since) < most {
                return None;
            }
            self.failed(&no_answer(), now);
        }
        while let Some(job) = self.waiting.front() {
            if !self.problem.is_empty() {
                let answer = refusal(&self.problem);
                self.answer(answer);
                continue;
            }
            if now.saturating_duration_since(job.queued) > STILL_WANTED {
                self.answer(refusal(&no_answer()));
                continue;
            }
            let back = self.undo.last().map(|undo| &undo.back);
            let part = Held::part_of(&job.ask, back).min(self.held.parts().saturating_sub(1));
            let unseen = self.reviews[part].is_none().then_some(part);
            if let Some(part) = unseen.or_else(|| self.held.missing()) {
                let query = self.begin(now, counts, part);
                return Some(self.held.read(part, &self.serial, query));
            }
            let undoes = matches!(job.ask, Ask::Undo { .. });
            if let (Ask::Undo { id }, Some(undo)) = (&job.ask, self.undo.last())
                && undo.id == *id
                && !self.held.still(undo)
            {
                self.undo.pop();
            }
            match self.prepare(job) {
                Err(answer) => self.answer(answer),
                Ok((edit, review)) => {
                    let query = self.begin(now, counts, part);
                    let request = self.held.request(&edit, &self.serial, review, query);
                    let back = self.held.back(&edit).filter(|_| !undoes);
                    self.reviews = [None; 2];
                    if let Some(work) = &mut self.work {
                        work.writes = Some((edit, back));
                    }
                    if request.is_some() {
                        return request;
                    }
                    self.failed(&not_here(), now);
                }
            }
        }
        let due = self.retry_at.is_none_or(|at| now >= at);
        if !viewed || !due || !self.problem.is_empty() {
            return None;
        }
        let part = (0..self.held.parts()).find(|&part| self.stale[part])?;
        let query = self.begin(now, counts, part);
        Some(self.held.read(part, &self.serial, query))
    }

    fn answered(&mut self, event: &Event, now: Instant, counts: &mut Counts) -> bool {
        let (Some(work), Some(query)) = (&self.work, query_of(event)) else {
            return false;
        };
        if work.query != query {
            return false;
        }
        let writes = work.writes.is_some();
        let before = self.held.modes();
        if let Err(message) = self.held.take(event) {
            self.failed(&message, now);
            return writes;
        }
        let Some(work) = self.work.take() else {
            return false;
        };
        self.reviews[work.part] = Some(query);
        self.stale[work.part] = false;
        self.trouble.clear();
        self.retry_at = None;
        self.read_at = Some(now);
        let remembered = self.modes;
        self.settle_modes();
        let Some((wrote, back)) = work.writes else {
            return false;
        };
        let ask = self.waiting.front().map(|job| &job.ask);
        if let Some(Ask::Hold { fan, stay, .. }) = ask {
            let index = usize::from(*fan).wrapping_sub(1);
            if let Some(&Some(mode)) = before.get(index) {
                let back = Some(mode).filter(|mode| *mode != 0).or(self.modes[index]);
                self.modes[index] = back.filter(|_| !stay);
            }
        }
        let mut undo = None;
        if matches!(ask, Some(Ask::Undo { .. })) {
            self.undone();
        } else if let Some(back) = back {
            counts.undo += 1;
            undo = Some(counts.undo);
            if self.undo.len() == MOST_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(Undo {
                id: counts.undo,
                back,
                wrote,
                left: self.held.stored(),
                modes: [remembered, self.modes],
            });
        }
        self.answer(json!({ "ok": true, "error": null, "undo": undo }).to_string());
        true
    }

    fn undone(&mut self) {
        let Some(undo) = self.undo.pop() else {
            return;
        };
        if matches!(undo.back, Edit::FanPowerBack(_)) {
            self.undo.clear();
        }
        let [before, after] = undo.modes;
        for ((mode, before), after) in self.modes.iter_mut().zip(before).zip(after) {
            if before != after {
                *mode = before;
            }
        }
        self.settle_modes();
    }

    fn settle_modes(&mut self) {
        for (back, mode) in self.modes.iter_mut().zip(self.held.modes()) {
            *back = back.filter(|_| mode == Some(0));
        }
    }

    fn overheard(&mut self, event: &Event) {
        if self.held.take(event).is_ok() {
            self.settle_modes();
            self.reviews = [None; 2];
            self.trouble.clear();
            self.retry_at = None;
        }
    }

    fn view(&self, host: &[HostSensorInfo], alone: bool, boards: bool) -> Value {
        let has = |slot: &str| {
            host.iter()
                .any(|sensor| sensor.id.strip_prefix(&self.id) == Some(slot))
        };
        let saving = self.work.as_ref().is_some_and(|work| work.writes.is_some());
        let title = if alone { &self.name } else { &self.full };
        let mut view = self.held.view(&has, &self.own_names);
        let known: Vec<String> = view["fans"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|fan| fan["read"].as_str().map(str::to_owned))
            .collect();
        let others = host
            .iter()
            .filter_map(|sensor| sensor.id.strip_prefix(&self.id)?.strip_suffix("/speed"))
            .filter(|read| !known.iter().any(|known| known == read))
            .filter_map(|read| only_read(read, &self.fan_names, &self.own_names));
        let others: Vec<Value> = others.collect();
        if let Some(fans) = view["fans"].as_array_mut() {
            fans.extend(others);
            for (index, fan) in fans.iter_mut().enumerate() {
                fan["back"] = json!(self.modes.get(index).copied().flatten());
            }
        }
        view["id"] = json!(self.id);
        view["product"] = json!(self.product);
        view["name"] = json!(self.name);
        view["title"] = json!(title);
        view["problem"] = json!(self.problem);
        view["trouble"] = json!(if self.linux && !boards {
            tr(
                "To see these readings, turn on “Mainboard and other sensor chips” on the Service page.",
            )
        } else {
            self.trouble.clone()
        });
        view["note"] = json!(self.aquabus.then(aquabus_note));
        view["ready"] = json!(self.held.missing().is_none());
        view["saving"] = json!(saving);
        view
    }
}

fn aquabus_note() -> String {
    // i18n: aquabus is the name of a connection between devices
    tr(
        "An aquaero is connected too. A QUADRO connected to an aquaero by aquabus stores what is written, but does not act on it.",
    )
}

fn output_name(read: &str) -> Option<String> {
    let numbered = |prefix: &str| read.strip_prefix(prefix)?.parse::<u8>().ok();
    match read {
        "pump" => Some(tr("Pump")),
        "fan" => Some(tr("Fan")),
        _ => numbered("fan")
            .map(|number| trf("Fan {0}", &[&number]))
            // i18n: {0} is the number of a pump on the aquabus of an aquaero
            .or_else(|| Some(trf("aquabus pump {0}", &[&numbered("pump")?]))),
    }
}

fn only_read(read: &str, fan_names: &[String], own: &Names) -> Option<Value> {
    let stored = || {
        let number: usize = read.strip_prefix("fan")?.parse().ok()?;
        let name = fan_names.get(number.checked_sub(1)?)?;
        Some(name.clone()).filter(|name| !name.is_empty())
    };
    Some(json!({
        "name": stored().or_else(|| Some(own.reading(read, output_name(read)?)))?,
        "read": read,
        "pump": read.starts_with("pump"),
        "mode": null,
    }))
}

fn serial_of(event: &Event) -> Option<&str> {
    match event {
        Event::QuadroSettings { serial, .. }
        | Event::QuadroNames { serial, .. }
        | Event::D5NextSettings { serial, .. }
        | Event::AquaeroSettings { serial, .. }
        | Event::AquastreamXtSettings { serial, .. } => Some(serial),
        _ => None,
    }
}

fn query_of(event: &Event) -> Option<u32> {
    match event {
        Event::QuadroSettings { query, .. }
        | Event::QuadroNames { query, .. }
        | Event::D5NextSettings { query, .. }
        | Event::AquaeroSettings { query, .. }
        | Event::AquastreamXtSettings { query, .. } => Some(*query),
        _ => None,
    }
}

fn product_of(event: &Event) -> Option<u16> {
    match event {
        Event::QuadroSettings { .. } | Event::QuadroNames { .. } => {
            Some(coldplate_proto::quadro::USB_PRODUCT_ID)
        }
        Event::D5NextSettings { .. } => Some(coldplate_proto::d5next::USB_PRODUCT_ID),
        Event::AquaeroSettings { .. } => Some(coldplate_proto::aquaero::USB_PRODUCT_ID),
        Event::AquastreamXtSettings { .. } => Some(coldplate_proto::aquastream_xt::USB_PRODUCT_ID),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct Devices {
    units: Vec<Unit>,
    octos: Vec<(String, String)>,
    unread: Vec<(String, String)>,
    query: u32,
    undo: u64,
    starting: Option<String>,
    aquaeros: BTreeMap<String, Names>,
}

impl Devices {
    pub fn named(&mut self, names: &BTreeMap<String, Names>) {
        self.aquaeros.clone_from(names);
        let mut units = std::mem::take(&mut self.units);
        for unit in &mut units {
            unit.own_names = self.names_of(unit.product, &unit.serial);
        }
        self.units = units;
    }

    fn names_of(&self, product: u16, serial: &str) -> Names {
        let aquaero = product == coldplate_proto::aquaero::USB_PRODUCT_ID;
        let names = self.aquaeros.get(serial).filter(|_| aquaero);
        names.cloned().unwrap_or_default()
    }

    pub fn seen(&mut self, devices: &[SeenDevice]) {
        let mut before = std::mem::take(&mut self.units);
        let (octos, devices): (Vec<_>, Vec<_>) = devices
            .iter()
            .partition(|seen| seen.product == coldplate_proto::octo::USB_PRODUCT_ID);
        self.octos = octos
            .iter()
            .map(|seen| (seen.name.clone(), seen.serial.clone()))
            .collect();
        self.unread.clear();
        for seen in devices {
            let source = Source::of_device(seen.product, &seen.serial)
                .filter(|_| !seen.serial.trim().is_empty());
            let Some(source) = source else {
                let why = seen
                    .hwmon
                    .as_ref()
                    .map(|linux| linux.usb_problem.clone())
                    .or_else(|| seen.aquaero4.is_some().then(|| seen.reading.clone()))
                    .filter(|problem| !problem.is_empty())
                    .unwrap_or_else(|| tr("Coldplate cannot read this device."));
                self.unread.push((seen.name.clone(), why));
                continue;
            };
            if self.units.iter().any(|unit| unit.id == source.prefix) {
                continue;
            }
            let known = before.iter().position(|unit| unit.id == source.prefix);
            let mut unit = known.map_or_else(|| Unit::new(source, seen), |at| before.remove(at));
            unit.seen(seen);
            unit.own_names = self.names_of(unit.product, &unit.serial);
            self.units.push(unit);
        }
        self.units.sort_by_key(|unit| unit.held.rank());
        let aquaero = coldplate_proto::aquaero::USB_PRODUCT_ID;
        let aquaero_here = self.units.iter().any(|unit| unit.product == aquaero);
        for unit in &mut self.units {
            unit.aquabus = aquaero_here && matches!(unit.held, Held::Quadro(_));
        }
        for mut gone in before {
            while !gone.waiting.is_empty() {
                gone.answer(refusal(&tr("This device is no longer connected.")));
            }
        }
    }

    pub fn ask(&mut self, id: &str, ask: PageAsk, reply: Sender<String>, queued: Instant) {
        let refused = |message: String| {
            let _ = reply.send(refusal(&message));
        };
        let Some(unit) = self.units.iter_mut().find(|unit| unit.id == id) else {
            return refused(tr("This device is no longer connected."));
        };
        if unit.held.parts() == 0 {
            return refused(not_here());
        }
        if unit.waiting.len() >= MOST_WAITING {
            return refused(tr("Wait until the earlier changes are saved."));
        }
        unit.waiting.push_back(Job {
            ask: ask.action,
            confirm: ask.confirm,
            reply,
            queued,
            again: false,
        });
    }

    pub fn forget_waiting(&mut self) {
        for unit in &mut self.units {
            let begun = unit.work.as_ref().is_some_and(|work| work.writes.is_some());
            unit.waiting.truncate(usize::from(begun));
        }
    }

    pub fn joined(&mut self, now: Instant) {
        for unit in &mut self.units {
            let old = unit
                .read_at
                .is_none_or(|at| now.saturating_duration_since(at) > LOOK_AGAIN);
            if old && unit.work.is_none() {
                unit.stale = [true; 2];
                unit.retry_at = None;
            }
        }
    }

    pub fn next(&mut self, now: Instant, viewed: bool) -> Option<Request> {
        let mut counts = Counts {
            query: self.query,
            undo: self.undo,
        };
        let found = self.units.iter_mut().find_map(|unit| {
            let request = unit.next(now, viewed, &mut counts)?;
            Some((unit.id.clone(), request))
        });
        self.query = counts.query;
        let (id, request) = found?;
        self.starting = Some(id);
        Some(request)
    }

    pub fn answered(&mut self, events: &[Event], now: Instant) -> Vec<Event> {
        let mut changed = Vec::new();
        for event in events {
            match event {
                Event::Done => self.starting = None,
                Event::Failed { message } => {
                    let starting = self.starting.take();
                    let unit = self
                        .units
                        .iter_mut()
                        .find(|unit| Some(&unit.id) == starting.as_ref());
                    if let Some(unit) = unit {
                        unit.not_started(message, now);
                    }
                }
                event => {
                    let mut counts = Counts {
                        query: self.query,
                        undo: self.undo,
                    };
                    if let Some(unit) = self.unit_of(event)
                        && unit.answered(event, now, &mut counts)
                    {
                        changed.push(Event::ReadAgain {
                            serial: unit.serial.clone(),
                        });
                    }
                    self.undo = counts.undo;
                }
            }
        }
        changed
    }

    pub fn overheard(&mut self, event: &Event) -> bool {
        let unit = self.unit_of(event);
        let found = unit.is_some();
        if let Some(unit) = unit {
            unit.overheard(event);
        }
        found
    }

    fn unit_of(&mut self, event: &Event) -> Option<&mut Unit> {
        let (product, serial) = (product_of(event)?, serial_of(event)?);
        self.units
            .iter_mut()
            .find(|unit| unit.product == product && unit.serial == serial)
    }

    pub fn view(&self, host: &[HostSensorInfo], octo: Option<&str>, boards: bool) -> Value {
        let alone = |unit: &Unit| {
            let same = self.units.iter().filter(|other| other.name == unit.name);
            same.count() == 1
        };
        let units: Vec<Value> = self
            .units
            .iter()
            .map(|unit| unit.view(host, alone(unit), boards))
            .collect();
        let other_octos = self
            .octos
            .iter()
            .filter(|(_, serial)| octo.is_some_and(|open| open != serial))
            .map(|(name, _)| {
                // i18n: beside another OCTO in a list on the web page
                let why = tr(
                    "This page controls one OCTO. Open this one separately in the Coldplate window to give it its own web page.",
                );
                (name.clone(), why)
            });
        let unread: Vec<Value> = other_octos
            .chain(self.unread.iter().cloned())
            .map(|(name, why)| json!({ "name": name, "why": why }))
            .collect();
        json!({ "devices": units, "unread": unread })
    }
}
