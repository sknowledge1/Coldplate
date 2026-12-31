use coldplate_ipc::assistant::Command;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::net::IpAddr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac;
use coldplate_ipc::values::{self, FanValue, Source, ValueInfo};
use coldplate_ipc::{Unit, is_pump};
use coldplate_proto::octo::{Fan, NameSlot, Setting, Status, TemperatureSensor};
use serde_json::{Map, Value, json};

use super::view::Seen;
use super::{
    ApiWanted, Board, KEEP_ALIVE, Request, SECURITY, Server, Session, VIEWER_QUEUE,
    WRONG_PASSWORD_WAIT, from_hex, hex, near, random, respond_headed,
};

const LABEL: &str = "coldplate-api-1";
const SCHEME: &str = "Coldplate-API ";
const RANGE: &str = r#"{"api":{"min":1,"max":1}}"#;
const MOST_ENTRIES: usize = 16;
const PER_PEER: usize = 6;
const SESSION_IDLE: Duration = Duration::from_secs(90);
const STATE_EVERY: Duration = Duration::from_secs(10);
const BYE_WAIT: Duration = Duration::from_secs(1);
const NUMBER_LEN: usize = 32;
const TAG_LEN: usize = 16;
const SIGNATURE_LEN: usize = 64;
const MOST_ALIVE: usize = 64;

fn sign(key: &[u8; 16], message: &[u8]) -> String {
    hex(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), message).as_ref())
}

fn request_message(
    name: &str,
    number: &str,
    count: u64,
    method: &str,
    path: &str,
    body: &[u8],
) -> Vec<u8> {
    let mut message =
        format!("{LABEL} request\n{name}\n{number}\n{count}\n{method}\n{path}\n").into_bytes();
    message.extend_from_slice(body);
    message
}

fn answer_message(name: &str, number: &str, request: &str, status: &str, body: &[u8]) -> Vec<u8> {
    let mut message =
        format!("{LABEL} answer\n{name}\n{number}\n{request}\n{status}\n").into_bytes();
    message.extend_from_slice(body);
    message
}

fn frame_message(name: &str, number: &str, count: u64, topic: &str, data: &str) -> Vec<u8> {
    format!("{LABEL} frame\n{name}\n{number}\n{count}\n{topic}\n{data}").into_bytes()
}

fn tag(secret: &[u8; 32], n: u64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let signed = hmac::sign(&key, format!("{LABEL} begin\n{n}").as_bytes());
    hex(&signed.as_ref()[..TAG_LEN / 2])
}

fn lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn decimal(text: &str) -> Option<u64> {
    let number: u64 = text.parse().ok()?;
    (number.to_string() == text).then_some(number)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

struct Signed<'a> {
    name: &'a str,
    n: u64,
    tag: &'a str,
    number: &'a str,
    count: u64,
    signature: Vec<u8>,
}

fn parse(authorization: Option<&str>) -> Option<Signed<'_>> {
    let rest = authorization?.strip_prefix(SCHEME)?;
    let mut words = rest.split(' ');
    let (Some(name), Some(number), Some(count), Some(signature), None) = (
        words.next(),
        words.next(),
        words.next(),
        words.next(),
        words.next(),
    ) else {
        return None;
    };
    let (n, tag) = name.split_once('-')?;
    let count = decimal(count).filter(|count| *count >= 1)?;
    if !lower_hex(tag, TAG_LEN)
        || !lower_hex(number, NUMBER_LEN)
        || !lower_hex(signature, SIGNATURE_LEN)
    {
        return None;
    }
    Some(Signed {
        name,
        n: decimal(n)?,
        tag,
        number,
        count,
        signature: from_hex(signature)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Signer {
    key: [u8; 16],
    pub(super) name: String,
    number: String,
    signature: String,
}

impl Signer {
    fn answer(&self, status: &str, body: &[u8]) -> String {
        let status = status.get(..3).unwrap_or(status);
        sign(
            &self.key,
            &answer_message(&self.name, &self.number, &self.signature, status, body),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    Refused {
        status: &'static str,
        code: &'static str,
        wait: bool,
    },
    UsedCount(Signer),
    Yes(Signer),
}

fn refused(status: &'static str, code: &'static str) -> Verdict {
    Verdict::Refused {
        status,
        code,
        wait: false,
    }
}

pub(super) struct Reading {
    text: String,
    fixed: String,
    measures: Vec<(Option<f64>, f64)>,
}

impl Reading {
    fn moved_from(&self, sent: &Self) -> bool {
        self.measures
            .iter()
            .zip(&sent.measures)
            .any(|((now, step), (then, _))| match (now, then) {
                (Some(now), Some(then)) => (now - then).abs() >= step * 0.999,
                (None, None) => false,
                _ => true,
            })
    }
}

#[derive(Clone)]
pub(super) enum Push {
    Catalogue(Arc<str>),
    State(Arc<Reading>),
    Alive(String),
    Bye,
}

#[derive(Clone)]
struct Item {
    id: String,
    entry: Value,
    decimals: usize,
    step: f64,
    measurement: bool,
    flag: Option<Flag>,
}

#[derive(Clone, Copy)]
enum Flag {
    SpeedAlarm(Fan),
    TemperatureAlarm(TemperatureSensor),
    FlowAlarm,
    NoSpeed(Fan),
    Boosting(Fan),
}

impl Flag {
    fn raised(self, status: &Status) -> bool {
        match self {
            Self::SpeedAlarm(fan) => status.alarms_now.fan(fan.index()),
            Self::TemperatureAlarm(sensor) => status.alarms_now.temperature(sensor.index()),
            Self::FlowAlarm => status.alarms_now.flow(),
            Self::NoSpeed(fan) => status.fans[fan.index()].no_speed,
            Self::Boosting(fan) => status.fans[fan.index()].boosting,
        }
    }
}

fn add_flags(items: &mut Vec<Item>, seen: &Seen, device: &str) {
    let (Some(settings), Some(names)) = (&seen.settings, &seen.names) else {
        return;
    };
    let mut add = |id: String, kind: &str, slot: NameSlot, flag: Flag| {
        let mut entry = json!({"id": id, "device": device, "kind": kind, "decimals": 0});
        let name = names.get(slot);
        if !name.is_empty() {
            entry["name"] = Value::from(name);
        }
        if let NameSlot::Fan(fan) = slot {
            entry["fan"] = Value::from(fan.number());
        }
        entry[if kind == "alarm" { "shown" } else { "extra" }] = Value::Bool(true);
        items.push(Item {
            id,
            entry,
            decimals: 0,
            step: 1.0,
            measurement: false,
            flag: Some(flag),
        });
    };
    for fan in Fan::all() {
        let n = fan.number();
        let slot = NameSlot::Fan(fan);
        if settings.get(Setting::FanSpeedAlarm(fan)) != 0 {
            add(
                format!("octo/alarms/fan{n}"),
                "alarm",
                slot,
                Flag::SpeedAlarm(fan),
            );
        }
        add(
            format!("octo/fan{n}/stalled"),
            "stalled",
            slot,
            Flag::NoSpeed(fan),
        );
        add(
            format!("octo/fan{n}/boosting"),
            "boosting",
            slot,
            Flag::Boosting(fan),
        );
    }
    for sensor in TemperatureSensor::all() {
        if settings.get(Setting::TemperatureAlarm(sensor)) != 0 {
            add(
                format!("octo/alarms/sensor{}", sensor.number()),
                "alarm",
                NameSlot::TemperatureSensor(sensor),
                Flag::TemperatureAlarm(sensor),
            );
        }
    }
    if settings.get(Setting::FlowAlarm) != 0 {
        add(
            "octo/alarms/flow".into(),
            "alarm",
            NameSlot::Flow,
            Flag::FlowAlarm,
        );
    }
}

struct Kept {
    serial: String,
    id: String,
    items: Vec<Item>,
}

const FRESH: Duration = Duration::from_secs(30);

pub struct Pending {
    name: String,
    stream: u64,
    command: Command,
    queued: Instant,
}

impl Pending {
    pub(super) fn answer(
        self,
        board: &Board,
        session: &mut crate::session::Session,
        port: Option<&mut dyn crate::session::Port>,
        now: Instant,
    ) -> (Vec<coldplate_ipc::Event>, String) {
        let current = session.home_assistant_wanted();
        let fresh = {
            let api = &board.lock().api;
            api.keeps_session(&current)
                && api.fresh(&self.name, self.command.seen(), now) == Some(self.stream)
        };
        if !fresh
            || session.octo_changed_since(self.queued)
            || now.saturating_duration_since(self.queued) > super::ANSWER_WAIT
        {
            return (Vec::new(), json!({"ok":false,"code":"stale","message":coldplate_ipc::i18n::tr("Wait for a new reading and try again.")}).to_string());
        }
        session.apply_home_assistant(self.command, port, now)
    }
}

struct Entry {
    sent: VecDeque<(u64, Instant)>,
    n: u64,
    number: String,
    counts: Session,
    used: u64,
    last: Instant,
    stream: Option<(u64, SyncSender<Push>)>,
}

pub(super) struct Joined {
    id: u64,
    frames: Receiver<Push>,
    catalogue: Arc<str>,
    reading: Arc<Reading>,
}

#[derive(Default)]
pub(super) struct Api {
    wanted: ApiWanted,
    secret: Option<[u8; 32]>,
    given: u64,
    floor: u64,
    entries: HashMap<String, Entry>,
    uses: u64,
    streams: u64,
    open: usize,
    heard: Option<(u64, String)>,
    catalogue: Option<Arc<str>>,
    items: Vec<Item>,
    kept: Option<Kept>,
    device: Option<(String, u16)>,
    last: Option<Arc<Reading>>,
}

fn connected(seen: &Seen) -> bool {
    seen.device.is_some() && seen.names.is_some() && seen.settings.is_some()
}

fn kind_of(id: &str, source: Source) -> &'static str {
    match (id, source) {
        ("octo/alarm", _) => "alarm",
        ("octo/profile", _) => "profile",
        ("host/coldplate/global-profile", _) => "global-profile",
        (_, Source::Temperature(_)) => "temperature",
        (_, Source::Flow) => "flow",
        (_, Source::Supply | Source::Fan(_, FanValue::Voltage)) => "voltage",
        (_, Source::TotalCurrent | Source::Fan(_, FanValue::Current)) => "current",
        (_, Source::TotalPower | Source::Fan(_, FanValue::Power)) => "power",
        (_, Source::Fan(_, FanValue::Speed)) => "speed",
        (_, Source::Fan(_, FanValue::Output)) => "output",
        _ => "value",
    }
}

fn step_of(unit: Unit, decimals: usize) -> f64 {
    match unit {
        Unit::Celsius | Unit::Fahrenheit | Unit::Kelvin => 0.1,
        Unit::Percent => 1.0,
        Unit::Rpm => 10.0,
        _ => 10f64.powi(-i32::try_from(decimals).unwrap_or(0)),
    }
}

fn item(info: &ValueInfo, seen: &Seen, device: Option<&str>) -> Option<Item> {
    let source = Source::parse(&info.id, &seen.host, &seen.fed_by)?;
    let unit = source.unit(&seen.host, &seen.fed_by)?;
    let difference = values::is_temperature(unit)
        && seen.subtractions.get(&info.id).is_some_and(|ids| {
            ids.iter().all(|id| {
                Source::parse(id, &seen.host, &seen.fed_by)
                    .and_then(|part| part.unit(&seen.host, &seen.fed_by))
                    == Some(unit)
            })
        });
    let kind = if difference {
        "temperature-difference"
    } else {
        kind_of(&info.id, source)
    };
    let state = matches!(kind, "alarm" | "profile" | "global-profile");
    let fan_name = |fan| {
        seen.names
            .as_ref()
            .map(|names| names.get(NameSlot::Fan(fan)))
            .unwrap_or_default()
    };
    let name = match source {
        Source::Fan(fan, _) => fan_name(fan),
        Source::Temperature(_) | Source::Flow | Source::Software(..) => info.name.clone(),
        Source::Host(_)
            if info.id.starts_with("host/virtual/")
                || info.id.starts_with("host/input/")
                || info.id.starts_with("host/remote/")
                || info
                    .id
                    .strip_prefix("host/")
                    .is_some_and(|id| crate::aquaero::has_own_name(id, &info.name)) =>
        {
            info.name.clone()
        }
        _ => String::new(),
    };
    let pump = match source {
        Source::Fan(fan, _) => is_pump(seen.marks.get(fan.index()).copied().flatten(), &name),
        _ => false,
    };
    let read = |id: &str| seen.has_read.contains(id);
    let flow_alarm = seen
        .settings
        .as_ref()
        .is_some_and(|settings| settings.get(Setting::FlowAlarm) != 0);
    let shown = if state {
        Some(true)
    } else {
        match source {
            Source::Temperature(_) => read(&info.id).then_some(true),
            Source::Flow => (read(&info.id) || flow_alarm).then_some(true),
            Source::Fan(fan, FanValue::Speed | FanValue::Output) => {
                (read(&format!("octo/fan{}/speed", fan.number())) || pump).then_some(true)
            }
            _ => Some(false),
        }
    };
    let mut entry = Map::new();
    entry.insert("id".into(), Value::from(info.id.as_str()));
    if let Some(device) = device {
        entry.insert("device".into(), Value::from(device));
    }
    entry.insert("kind".into(), Value::from(kind));
    if !state {
        entry.insert("unit".into(), serde_json::to_value(unit).ok()?);
    }
    entry.insert("decimals".into(), Value::from(info.decimals));
    if let Source::Fan(fan, _) = source {
        entry.insert("fan".into(), Value::from(fan.number()));
    }
    if !name.is_empty() {
        entry.insert("name".into(), Value::from(name));
    }
    if pump {
        entry.insert("pump".into(), Value::Bool(true));
    }
    match shown {
        Some(true) => entry.insert("shown".into(), Value::Bool(true)),
        Some(false) => entry.insert("extra".into(), Value::Bool(true)),
        None => None,
    };
    Some(Item {
        id: info.id.clone(),
        entry: Value::Object(entry),
        decimals: info.decimals,
        step: step_of(unit, info.decimals),
        measurement: !state,
        flag: None,
    })
}

fn number(value: Option<f64>, decimals: usize) -> (Value, Option<f64>) {
    let Some(value) = value.filter(|value| value.is_finite()) else {
        return (Value::Null, None);
    };
    let text = format!("{:.*}", decimals, value + 0.0);
    let text = if text.trim_start_matches(['-', '0', '.']).is_empty() {
        text.trim_start_matches('-').to_string()
    } else {
        text
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(number) => (number, text.parse().ok()),
        Err(_) => (Value::Null, None),
    }
}

impl Api {
    pub(super) fn on(&self) -> bool {
        self.wanted.on && self.wanted.key.is_some()
    }

    pub(super) fn other_networks(&self) -> bool {
        self.wanted.other_networks
    }

    pub(super) fn heard(&self) -> Option<(u64, String)> {
        self.heard.clone()
    }

    pub(super) fn open_streams(&self) -> usize {
        self.open
    }

    fn keeps_session(&self, wanted: &ApiWanted) -> bool {
        wanted.on
            && wanted.key.is_some()
            && wanted.key == self.wanted.key
            && wanted.access == self.wanted.access
            && wanted.controls == self.wanted.controls
            && (!self.wanted.other_networks || wanted.other_networks)
    }

    pub(super) fn set(&mut self, wanted: &ApiWanted) -> bool {
        if self.wanted == *wanted {
            return false;
        }
        if self.on() && !self.keeps_session(wanted) {
            self.end_all(true);
        }
        self.wanted = wanted.clone();
        true
    }

    fn end(&mut self, name: &str, bye: bool) {
        if let Some(entry) = self.entries.remove(name) {
            self.floor = self.floor.max(entry.n);
            if bye && let Some((_, stream)) = &entry.stream {
                let _ = stream.try_send(Push::Bye);
            }
        }
    }

    pub(super) fn end_all(&mut self, bye: bool) {
        let names: Vec<String> = self.entries.keys().cloned().collect();
        for name in names {
            self.end(&name, bye);
        }
    }

    pub(super) fn sweep(&mut self, now: Instant) {
        let idle: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| now.saturating_duration_since(entry.last) > SESSION_IDLE)
            .map(|(name, _)| name.clone())
            .collect();
        for name in idle {
            self.end(&name, false);
        }
    }

    pub(super) fn begin(&mut self) -> io::Result<String> {
        let secret = match self.secret {
            Some(secret) => secret,
            None => *self.secret.insert(random::<32>()?),
        };
        self.given += 1;
        Ok(format!("{}-{}", self.given, tag(&secret, self.given)))
    }

    pub(super) fn check(&mut self, request: &Request, now: Instant, peer: IpAddr) -> Verdict {
        self.sweep(now);
        let Some(key) = self.wanted.key.filter(|_| self.wanted.on) else {
            return refused("403 Forbidden", "switched-off");
        };
        let Some(signed) = parse(request.authorization.as_deref()) else {
            return refused("401 Unauthorized", "bad-key");
        };
        let fits = self.secret.as_ref().is_some_and(|secret| {
            signed.n >= 1 && signed.n <= self.given && tag(secret, signed.n) == signed.tag
        });
        let known = self
            .entries
            .get(signed.name)
            .map(|entry| entry.number.as_str());
        if !fits || (known.is_none() && signed.n <= self.floor) {
            return refused("401 Unauthorized", "no-session");
        }
        let message = request_message(
            signed.name,
            signed.number,
            signed.count,
            &request.method,
            &request.path,
            &request.body,
        );
        let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, &key);
        if hmac::verify(&hmac_key, &message, &signed.signature).is_err() {
            return Verdict::Refused {
                status: "401 Unauthorized",
                code: "bad-key",
                wait: true,
            };
        }
        if known.is_some_and(|number| number != signed.number) {
            return refused("401 Unauthorized", "no-session");
        }
        self.heard = Some((unix_now(), peer.to_string()));
        self.uses += 1;
        let used = self.uses;
        let signer = Signer {
            key,
            name: signed.name.to_string(),
            number: signed.number.to_string(),
            signature: hex(&signed.signature),
        };
        if let Some(entry) = self.entries.get_mut(signed.name) {
            if !entry.counts.takes(signed.count) {
                return Verdict::UsedCount(signer);
            }
            entry.used = used;
            entry.last = now;
            return Verdict::Yes(signer);
        }
        if self.entries.len() >= MOST_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(name, _)| name.clone());
            if let Some(oldest) = oldest {
                self.end(&oldest, false);
            }
        }
        let mut counts = Session::default();
        counts.takes(signed.count);
        self.entries.insert(
            signer.name.clone(),
            Entry {
                sent: VecDeque::new(),
                n: signed.n,
                number: signer.number.clone(),
                counts,
                used,
                last: now,
                stream: None,
            },
        );
        Verdict::Yes(signer)
    }

    fn push(&mut self, push: &Push) {
        let stuck: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry
                    .stream
                    .as_ref()
                    .is_some_and(|(_, stream)| stream.try_send(push.clone()).is_err())
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in stuck {
            self.end(&name, false);
        }
    }

    fn build(&mut self, seen: &Seen) -> Arc<str> {
        let live = connected(seen);
        let serial = seen
            .device
            .as_ref()
            .filter(|_| live)
            .map(|device| device.serial.clone());
        let id = serial
            .as_ref()
            .and_then(|serial| self.wanted.devices.get(serial).cloned());
        let names = seen.names.as_ref().filter(|_| live);
        let infos = values::catalogue(&seen.host, names.map(|names| ("OCTO", names)), &seen.fed_by);
        let mut host = Vec::new();
        let mut device = Vec::new();
        for info in &infos {
            let id_here = info.id.strip_prefix("host/");
            if id_here.is_some_and(values::of_an_automation) {
                continue;
            }
            if id_here.is_some() {
                if let Some(mut item) = item(info, seen, None) {
                    if self.wanted.input_values.contains_key(&info.id) {
                        item.measurement = false;
                    }
                    if info.id.starts_with("host/remote/") || info.id.starts_with("host/virtual/") {
                        item.decimals = item.decimals.max(2);
                    }
                    host.push(item);
                }
            } else if let Some(id) = &id {
                device.extend(item(info, seen, Some(id)));
            }
        }
        if let Some(serial) = serial {
            match id {
                Some(id) => {
                    add_flags(&mut device, seen, &id);
                    self.kept = Some(Kept {
                        serial,
                        id,
                        items: device,
                    });
                }
                None if self.kept.as_ref().is_some_and(|kept| kept.serial == serial) => {
                    self.kept = None;
                }
                None => {}
            }
        }
        self.items = host;
        let entries: Vec<&Value> = self
            .kept
            .iter()
            .flat_map(|kept| &kept.items)
            .chain(&self.items)
            .map(|item| &item.entry)
            .collect();
        let text: Arc<str> = json!({ "values": entries, "controls": self.wanted.controls })
            .to_string()
            .into();
        self.catalogue = Some(Arc::clone(&text));
        text
    }

    fn reading(&self, seen: &Seen) -> Reading {
        let read = |item: &Item, live: bool| {
            if !live {
                return (Value::Null, None);
            }
            if let Some(value) = self.wanted.input_values.get(&item.id) {
                return (value.clone(), value.as_f64());
            }
            if let Some(flag) = item.flag {
                return (
                    seen.status
                        .as_ref()
                        .map_or(Value::Null, |status| Value::Bool(flag.raised(status))),
                    None,
                );
            }
            let value = Source::parse(&item.id, &seen.host, &seen.fed_by)
                .and_then(|source| source.read(seen.status.as_ref(), &seen.host_values));
            number(value, item.decimals)
        };
        let mut measures = Vec::new();
        let mut measured = Vec::new();
        let mut take = |items: &[Item], live: bool| {
            let mut all = Map::new();
            let mut fixed = Map::new();
            for item in items {
                let (value, rounded) = read(item, live);
                if item.measurement {
                    measures.push((rounded, item.step));
                    measured.push(item.id.clone());
                } else {
                    fixed.insert(item.id.clone(), value.clone());
                }
                all.insert(item.id.clone(), value);
            }
            (all, fixed)
        };
        let mut devices = Map::new();
        let mut fixed_devices = Map::new();
        if let Some(kept) = &self.kept {
            let live = connected(seen)
                && seen
                    .device
                    .as_ref()
                    .is_some_and(|device| device.serial == kept.serial);
            let changed = live && seen.notice.is_some();
            let (all, fixed) = take(&kept.items, live);
            devices.insert(
                kept.id.clone(),
                json!({ "connected": live, "changed": changed, "values": all }),
            );
            fixed_devices.insert(
                kept.id.clone(),
                json!({ "connected": live, "changed": changed, "values": fixed }),
            );
        }
        let (host, fixed_host) = take(&self.items, true);
        let resting = seen.maintenance || seen.safe_mode || !seen.profiles_running;
        let text = json!({
            "time": seen.time,
            "blocked": self.wanted.blocked,
            "resting": resting,
            "devices": devices,
            "values": host,
        })
        .to_string();
        let fixed = json!({
            "blocked": self.wanted.blocked,
            "resting": resting,
            "devices": fixed_devices,
            "values": fixed_host,
            "measured": measured,
        })
        .to_string();
        Reading {
            text,
            fixed,
            measures,
        }
    }

    pub(super) fn publish(&mut self, seen: &Seen, dirty: bool) {
        if let Some(device) = &seen.device {
            self.device = Some((device.serial.clone(), device.firmware));
        }
        if dirty || self.catalogue.is_none() {
            let before = self.catalogue.clone();
            let text = self.build(seen);
            if before.as_deref() != Some(&*text) {
                self.push(&Push::Catalogue(text));
            }
        }
        if self.open == 0 {
            self.last = None;
            return;
        }
        let reading = Arc::new(self.reading(seen));
        if self
            .last
            .as_ref()
            .is_some_and(|last| last.text == reading.text)
        {
            return;
        }
        self.last = Some(Arc::clone(&reading));
        self.push(&Push::State(reading));
    }

    pub(super) fn join(&mut self, name: &str, seen: &Seen) -> Result<Joined, &'static str> {
        if !self.entries.contains_key(name) {
            return Err("no-session");
        }
        if self
            .entries
            .get(name)
            .is_some_and(|entry| entry.stream.is_some())
        {
            return Err("stream-open");
        }
        let catalogue = match &self.catalogue {
            Some(catalogue) => Arc::clone(catalogue),
            None => self.build(seen),
        };
        let reading = Arc::new(self.reading(seen));
        self.streams += 1;
        let id = self.streams;
        let (sender, frames) = mpsc::sync_channel(VIEWER_QUEUE);
        if let Some(entry) = self.entries.get_mut(name) {
            entry.stream = Some((id, sender));
        }
        self.open += 1;
        Ok(Joined {
            id,
            frames,
            catalogue,
            reading,
        })
    }

    pub(super) fn closed(&mut self, name: &str, id: u64) {
        self.open = self.open.saturating_sub(1);
        if let Some(entry) = self.entries.get_mut(name)
            && entry.stream.as_ref().is_some_and(|(open, _)| *open == id)
        {
            self.end(name, false);
        }
    }

    fn fresh(&self, name: &str, seen: u64, now: Instant) -> Option<u64> {
        let entry = self.entries.get(name)?;
        let (stream, _) = entry.stream.as_ref()?;
        entry
            .sent
            .iter()
            .any(|&(frame, sent)| frame == seen && now.saturating_duration_since(sent) <= FRESH)
            .then_some(*stream)
    }

    pub(super) fn alive(&mut self, name: &str, number: &str) -> bool {
        let data = json!({ "number": number }).to_string();
        self.entries
            .get(name)
            .and_then(|entry| entry.stream.as_ref())
            .is_some_and(|(_, stream)| stream.try_send(Push::Alive(data)).is_ok())
    }

    pub(super) fn info(&self, seen: &Seen) -> String {
        let devices: Vec<Value> = self
            .device
            .iter()
            .filter_map(|(serial, firmware)| {
                let id = self.wanted.devices.get(serial)?;
                let live = seen
                    .device
                    .as_ref()
                    .filter(|device| &device.serial == serial);
                Some(json!({
                    "id": id,
                    "model": "OCTO",
                    "firmware": live.map_or(*firmware, |device| device.firmware),
                    "connected": live.is_some(),
                }))
            })
            .collect();
        let mut info = Map::new();
        info.insert("api".into(), json!({ "min": 1, "max": 1 }));
        if !self.wanted.name.is_empty() {
            info.insert("name".into(), Value::from(self.wanted.name.as_str()));
        }
        info.insert(
            "instance".into(),
            Value::from(self.wanted.instance.as_str()),
        );
        info.insert("version".into(), Value::from(env!("CARGO_PKG_VERSION")));
        let mut scopes = vec!["read"];
        if self.wanted.access.control {
            scopes.push("control");
        }
        if self.wanted.access.values {
            scopes.push("values");
        }
        info.insert("scopes".into(), json!(scopes));
        info.insert("devices".into(), Value::from(devices));
        Value::Object(info).to_string()
    }
}

impl Board {
    pub(super) fn api_switches(&self) -> (bool, bool) {
        let shown = self.lock();
        (shown.api.on(), shown.api.other_networks())
    }

    pub(super) fn api_begin(&self) -> io::Result<String> {
        self.lock().api.begin()
    }

    pub(super) fn api_check(&self, request: &Request, now: Instant, peer: IpAddr) -> Verdict {
        self.lock().api.check(request, now, peer)
    }

    pub(super) fn api_join(&self, name: &str) -> Result<Joined, &'static str> {
        let mut shown = self.lock();
        let shown = &mut *shown;
        shown.api.join(name, &shown.seen)
    }

    pub(super) fn api_info(&self) -> String {
        let shown = self.lock();
        shown.api.info(&shown.seen)
    }

    pub(super) fn api_end(&self, bye: bool) {
        self.lock().api.end_all(bye);
        if !bye {
            return;
        }
        let until = Instant::now() + BYE_WAIT;
        while self.lock().api.open_streams() > 0 && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(super) struct Slot<'a> {
    peers: &'a Mutex<HashMap<IpAddr, usize>>,
    peer: IpAddr,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = peers.get_mut(&self.peer) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                peers.remove(&self.peer);
            }
        }
    }
}

pub(super) struct Link<'a> {
    peer: IpAddr,
    slot: Option<Slot<'a>>,
    own: Option<Vec<near::Interface>>,
}

impl Link<'_> {
    pub(super) fn new(peer: IpAddr) -> Self {
        Self {
            peer,
            slot: None,
            own: None,
        }
    }
}

struct Opened<'a> {
    board: &'a Board,
    name: &'a str,
    id: u64,
}

impl Drop for Opened<'_> {
    fn drop(&mut self) {
        self.board.lock().api.closed(self.name, self.id);
    }
}

struct Frames<'a> {
    record: Option<(&'a Board, u64)>,
    signer: &'a Signer,
    count: u64,
    at: Instant,
}

impl Frames<'_> {
    fn send<W: Write>(&mut self, stream: &mut W, topic: &str, data: &str) -> io::Result<()> {
        self.count += 1;
        self.at = Instant::now();
        let signer = self.signer;
        let signature = sign(
            &signer.key,
            &frame_message(&signer.name, &signer.number, self.count, topic, data),
        );
        let frame = format!(
            "event: {topic}\nid: {}.{signature}\ndata: {data}\n\n",
            self.count
        );
        stream.write_all(frame.as_bytes())?;
        if let Some((board, id)) = self.record
            && let Some(entry) = board.lock().api.entries.get_mut(&signer.name)
            && entry.stream.as_ref().is_some_and(|(open, _)| *open == id)
        {
            while entry
                .sent
                .front()
                .is_some_and(|(_, at)| self.at.saturating_duration_since(*at) > FRESH)
                || entry.sent.len() >= 1024
            {
                entry.sent.pop_front();
            }
            entry.sent.push_back((self.count, self.at));
        }
        Ok(())
    }
}

fn refuse<W: Write>(stream: &mut W, status: &str, code: &str) -> io::Result<()> {
    let body = format!(r#"{{"ok":false,"code":"{code}"}}"#);
    respond_headed(
        stream,
        status,
        "application/json",
        "no-store",
        "",
        body.as_bytes(),
    )
}

fn answer<W: Write>(stream: &mut W, signer: &Signer, status: &str, body: &str) -> io::Result<()> {
    let signature = signer.answer(status, body.as_bytes());
    respond_headed(
        stream,
        status,
        "application/json",
        "no-store",
        &format!("X-Coldplate-Signature: {signature}\r\n"),
        body.as_bytes(),
    )
}

fn refuse_signed<W: Write>(
    stream: &mut W,
    signer: &Signer,
    status: &str,
    code: &str,
) -> io::Result<()> {
    let body = format!(r#"{{"ok":false,"code":"{code}"}}"#);
    answer(stream, signer, status, &body)
}

fn alive_number(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let number = body.get("number")?.as_str()?;
    (!number.is_empty()
        && number.len() <= MOST_ALIVE
        && number.bytes().all(|byte| byte.is_ascii_hexdigit()))
    .then(|| number.to_string())
}

impl Server {
    fn slot(&self, peer: IpAddr) -> Option<Slot<'_>> {
        let mut peers = self.peers.lock().unwrap_or_else(PoisonError::into_inner);
        let count = peers.entry(peer).or_insert(0);
        if *count >= PER_PEER {
            return None;
        }
        *count += 1;
        Some(Slot {
            peers: &self.peers,
            peer,
        })
    }

    pub(super) fn api<'a, W: Write>(
        &'a self,
        stream: &mut W,
        request: &Request,
        link: &mut Link<'a>,
        queued: Instant,
    ) -> io::Result<bool> {
        let (on, other_networks) = self.board.api_switches();
        if !on {
            return refuse(stream, "403 Forbidden", "switched-off").map(|()| false);
        }
        if request.origin {
            return refuse(stream, "403 Forbidden", "browser").map(|()| false);
        }
        if request.method == "OPTIONS" {
            return refuse(stream, "405 Method Not Allowed", "method").map(|()| false);
        }
        if request.query.is_some() {
            return refuse(stream, "400 Bad Request", "query").map(|()| false);
        }
        if link.own.is_none() && !link.peer.is_loopback() {
            link.own = Some(near::interfaces());
        }
        if !near::api_near(
            link.peer,
            other_networks,
            link.own.as_deref().unwrap_or_default(),
        ) {
            return refuse(stream, "403 Forbidden", "not-near").map(|()| false);
        }
        if link.slot.is_none() {
            match self.slot(link.peer) {
                Some(slot) => link.slot = Some(slot),
                None => {
                    return refuse(stream, "503 Service Unavailable", "busy").map(|()| true);
                }
            }
        }
        let method = request.method.as_str();
        let wanted = match request.path.as_str() {
            "/api" => "GET",
            "/api/1/begin" | "/api/1/alive" | "/api/1/command" => "POST",
            "/api/1/info" | "/api/1/events" => "GET",
            _ => return refuse(stream, "404 Not Found", "unknown").map(|()| false),
        };
        if method != wanted {
            return refuse(stream, "405 Method Not Allowed", "method").map(|()| false);
        }
        match request.path.as_str() {
            "/api" => {
                return respond_headed(
                    stream,
                    "200 OK",
                    "application/json",
                    "no-store",
                    "",
                    RANGE.as_bytes(),
                )
                .map(|()| false);
            }
            "/api/1/begin" => {
                return match self.board.api_begin() {
                    Ok(session) => {
                        let body = json!({ "session": session }).to_string();
                        respond_headed(
                            stream,
                            "200 OK",
                            "application/json",
                            "no-store",
                            "",
                            body.as_bytes(),
                        )
                    }
                    Err(_) => refuse(stream, "503 Service Unavailable", "busy"),
                }
                .map(|()| false);
            }
            _ => {}
        }
        let signer = match self.board.api_check(request, Instant::now(), link.peer) {
            Verdict::Refused { status, code, wait } => {
                if wait {
                    thread::sleep(WRONG_PASSWORD_WAIT);
                }
                return refuse(stream, status, code).map(|()| false);
            }
            Verdict::UsedCount(signer) => {
                return refuse_signed(stream, &signer, "401 Unauthorized", "used-count")
                    .map(|()| false);
            }
            Verdict::Yes(signer) => signer,
        };
        match request.path.as_str() {
            "/api/1/command" => {
                let Ok(command) = serde_json::from_slice::<Command>(&request.body) else {
                    return refuse_signed(stream, &signer, "400 Bad Request", "bad-body")
                        .map(|()| false);
                };
                let Some(id) =
                    self.board
                        .lock()
                        .api
                        .fresh(&signer.name, command.seen(), Instant::now())
                else {
                    return refuse_signed(stream, &signer, "409 Conflict", "stale").map(|()| false);
                };
                let (reply, answered) = mpsc::channel();
                let ask = super::WebRequest::Command(Pending {
                    name: signer.name.clone(),
                    stream: id,
                    command,
                    queued,
                });
                if (self.hand)(super::Asking { ask, reply })
                    && let Ok(body) = answered.recv_timeout(super::ANSWER_WAIT)
                {
                    answer(stream, &signer, "200 OK", &body).map(|()| false)
                } else {
                    refuse_signed(stream, &signer, "503 Service Unavailable", "busy")
                        .map(|()| false)
                }
            }
            "/api/1/info" => {
                answer(stream, &signer, "200 OK", &self.board.api_info()).map(|()| false)
            }
            "/api/1/events" => match self.board.api_join(&signer.name) {
                Ok(joined) => self.api_events(stream, &signer, joined).map(|()| true),
                Err("no-session") => {
                    refuse_signed(stream, &signer, "401 Unauthorized", "no-session").map(|()| false)
                }
                Err(code) => refuse_signed(stream, &signer, "409 Conflict", code).map(|()| false),
            },
            _ => {
                let Some(number) = alive_number(&request.body) else {
                    return refuse_signed(stream, &signer, "400 Bad Request", "bad-body")
                        .map(|()| false);
                };
                if self.board.lock().api.alive(&signer.name, &number) {
                    answer(stream, &signer, "200 OK", r#"{"ok":true}"#).map(|()| false)
                } else {
                    refuse_signed(stream, &signer, "409 Conflict", "stale").map(|()| false)
                }
            }
        }
    }

    fn api_events<W: Write>(
        &self,
        stream: &mut W,
        signer: &Signer,
        joined: Joined,
    ) -> io::Result<()> {
        let _opened = Opened {
            board: &self.board,
            name: &signer.name,
            id: joined.id,
        };
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n{SECURITY}X-Coldplate-Signature: {}\r\n\r\n",
            signer.answer("200", b"")
        );
        stream.write_all(head.as_bytes())?;
        let mut frames = Frames {
            record: Some((&self.board, joined.id)),
            signer,
            count: 0,
            at: Instant::now(),
        };
        frames.send(stream, "catalogue", &joined.catalogue)?;
        frames.send(stream, "state", &joined.reading.text)?;
        stream.flush()?;
        let mut sent = joined.reading;
        let mut state_at = Instant::now();
        let mut pending: Option<Arc<Reading>> = None;
        loop {
            let now = Instant::now();
            let mut wait = (frames.at + KEEP_ALIVE).saturating_duration_since(now);
            if pending.is_some() {
                wait = wait.min((state_at + STATE_EVERY).saturating_duration_since(now));
            }
            match joined.frames.recv_timeout(wait) {
                Ok(Push::Catalogue(text)) => frames.send(stream, "catalogue", &text)?,
                Ok(Push::Alive(data)) => frames.send(stream, "alive", &data)?,
                Ok(Push::Bye) => {
                    frames.send(stream, "bye", "{}")?;
                    return stream.flush();
                }
                Ok(Push::State(reading)) => {
                    if reading.fixed == sent.fixed {
                        pending = reading.moved_from(&sent).then_some(reading);
                    } else {
                        frames.send(stream, "state", &reading.text)?;
                        sent = reading;
                        state_at = Instant::now();
                        pending = None;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            let now = Instant::now();
            if now >= state_at + STATE_EVERY
                && let Some(reading) = pending.take()
            {
                frames.send(stream, "state", &reading.text)?;
                sent = reading;
                state_at = now;
            }
            if now >= frames.at + KEEP_ALIVE {
                frames.send(stream, "alive", "{}")?;
            }
            stream.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    use coldplate_ipc::{Event, HostSensorInfo, Sample};

    use super::*;

    const KEY: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
    const NAME: &str = "1-0123456789abcdef";
    const NUMBER: &str = "00112233445566778899aabbccddeeff";
    const OTHER: &str = "ffeeddccbbaa99887766554433221100";
    const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn wanted() -> ApiWanted {
        ApiWanted {
            on: true,
            key: Some(KEY),
            instance: "9f2c41d7a0b3".into(),
            ..ApiWanted::default()
        }
    }

    fn signed(name: &str, number: &str, count: u64, method: &str, path: &str) -> Request {
        let signature = sign(
            &KEY,
            &request_message(name, number, count, method, path, b""),
        );
        Request {
            method: method.into(),
            path: path.into(),
            authorization: Some(format!("{SCHEME}{name} {number} {count} {signature}")),
            ..Request::default()
        }
    }

    fn info(name: &str, number: &str, count: u64) -> Request {
        signed(name, number, count, "GET", "/api/1/info")
    }

    fn signer(verdict: Verdict) -> Signer {
        match verdict {
            Verdict::Yes(signer) => signer,
            other => panic!("not let through: {other:?}"),
        }
    }

    fn no_session() -> Verdict {
        refused("401 Unauthorized", "no-session")
    }

    fn server(page: bool, api: &ApiWanted) -> Server {
        let board = Arc::new(Board::default());
        board.set_switches(page, api, Instant::now());
        Server {
            board,
            hand: Arc::new(|_| false),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            peers: Mutex::new(HashMap::new()),
        }
    }

    fn route(server: &Server, request: &Request) -> String {
        let mut answer = Vec::new();
        let mut link = Link::new(HERE);
        server.route(&mut answer, request, &mut link).unwrap();
        String::from_utf8(answer).unwrap()
    }

    #[test]
    fn flags_follow_the_live_bits_of_an_octo_report() {
        let text = include_str!("../../../coldplate-proto/testdata/status-firmware-1021.hex");
        let digits: String = text.lines().filter(|line| !line.starts_with('#')).collect();
        let mut report: Vec<_> = (0..digits.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
            .collect();
        let fan = Fan::new(1).unwrap();
        let sensor = TemperatureSensor::new(2).unwrap();
        report[0x96] = 0x08;
        report[0x137..0x139].copy_from_slice(&[0x14, 0x02]);
        let status = Status::parse(&report).unwrap();
        assert!(Flag::SpeedAlarm(fan).raised(&status));
        assert!(Flag::TemperatureAlarm(sensor).raised(&status));
        assert!(Flag::FlowAlarm.raised(&status));
        assert!(Flag::NoSpeed(fan).raised(&status));
        assert!(!Flag::Boosting(fan).raised(&status));

        report[0x96] = 0x04;
        report[0x137..0x139].fill(0);
        report[0x13b..0x13d].copy_from_slice(&[0x14, 0x02]);
        let status = Status::parse(&report).unwrap();
        assert!(!Flag::SpeedAlarm(fan).raised(&status));
        assert!(!Flag::TemperatureAlarm(sensor).raised(&status));
        assert!(!Flag::FlowAlarm.raised(&status));
        assert!(!Flag::NoSpeed(fan).raised(&status));
        assert!(Flag::Boosting(fan).raised(&status));
    }

    #[test]
    fn the_signatures_of_a_request_an_answer_and_a_frame_match_the_fixed_vector() {
        let request = sign(
            &KEY,
            &request_message(NAME, NUMBER, 1, "GET", "/api/1/info", b""),
        );
        assert_eq!(
            request,
            "61f2bc888f93e1a2c6f1a37c30c7184f27f86364e5c88fab0ee6adec53efd6d3"
        );
        let signer = Signer {
            key: KEY,
            name: NAME.into(),
            number: NUMBER.into(),
            signature: request,
        };
        assert_eq!(
            signer.answer("200 OK", br#"{"ok":true}"#),
            "9f5f83e17f0a04919ef3418217c448df4b519ad41a5806c5090d96849165c6e8"
        );
        let mut frames = Frames {
            record: None,
            signer: &signer,
            count: 0,
            at: Instant::now(),
        };
        let mut written = Vec::new();
        frames
            .send(&mut written, "alive", r#"{"number":"5e1f0c9a"}"#)
            .unwrap();
        assert_eq!(
            String::from_utf8(written).unwrap(),
            "event: alive\nid: 1.f50750f2eee26033340c6b0e4354b574a7f4019b795177c2c0537775d2075913\ndata: {\"number\":\"5e1f0c9a\"}\n\n"
        );
        let mut alive = signed(NAME, NUMBER, 2, "POST", "/api/1/alive");
        alive.body = br#"{"number":"5e1f0c9a"}"#.to_vec();
        let message = request_message(NAME, NUMBER, 2, "POST", "/api/1/alive", &alive.body);
        assert_eq!(
            sign(&KEY, &message),
            "62ca551212bde24934c252109607c4dc00b958ac08e3521d492645dabda357c2"
        );
    }

    #[test]
    fn a_command_needs_a_recorded_frame_of_the_same_open_stream_since_the_last_wake() {
        let board = Board::default();
        let now = Instant::now();
        let mut shown = board.lock();
        let api = &mut shown.api;
        api.set(&wanted());
        let name = api.begin().unwrap();
        let signer = signer(api.check(&info(&name, NUMBER, 1), now, HERE));
        let stream = api.join(&name, &Seen::default()).unwrap();
        assert!(api.fresh(&name, 1, now).is_none());
        drop(shown);
        let mut frames = Frames {
            signer: &signer,
            record: Some((&board, stream.id)),
            count: 0,
            at: now,
        };
        frames
            .send(&mut Vec::new(), "state", r#"{"time":1}"#)
            .unwrap();
        let mut shown = board.lock();
        let api = &mut shown.api;
        assert_eq!(api.fresh(&name, 1, frames.at), Some(stream.id));
        assert!(api.fresh(&name, 2, frames.at).is_none());
        assert!(
            api.fresh(&name, 1, frames.at + Duration::from_secs(31))
                .is_none()
        );
        api.closed(&name, stream.id);
        assert!(api.fresh(&name, 1, frames.at).is_none());
        assert!(api.join(&name, &Seen::default()).is_err());
        let new = api.begin().unwrap();
        assert!(matches!(
            api.check(&info(&new, NUMBER, 1), now, HERE),
            Verdict::Yes(_)
        ));
        let _joined = api.join(&new, &Seen::default()).unwrap();
        api.entries.get_mut(&new).unwrap().sent.push_back((1, now));
        api.end_all(false);
        assert!(api.fresh(&new, 1, now).is_none());
    }

    #[test]
    fn an_empty_broadcast_builds_nothing_and_a_change_still_reaches_every_client() {
        let server = server(false, &wanted());
        let board = &server.board;
        let sample = |time, value| {
            Event::Sample(Sample {
                octo_save_pending: false,
                time,
                report: None,
                units: Vec::new(),
                host: vec![Some(value)],
                fine: Default::default(),
            })
        };
        let water = HostSensorInfo {
            id: "input/water".into(),
            name: "Water".into(),
            unit: Unit::Celsius,
            folder: Vec::new(),
        };
        let join = || {
            let name = board.api_begin().unwrap();
            signer(board.api_check(&info(&name, NUMBER, 1), Instant::now(), HERE));
            (board.api_join(&name).unwrap(), name)
        };
        let water_in = |reading: &Reading| {
            let text: Value = serde_json::from_str(&reading.text).unwrap();
            text["values"]["host/input/water"].as_f64()
        };
        let told = |joined: &Joined| match joined.frames.try_recv() {
            Ok(Push::State(reading)) => water_in(&reading),
            _ => None,
        };
        let sensors = vec![water];
        board.begin(&[Event::HostSensors { sensors }, sample(1, 3000)]);

        let (first, name) = join();
        assert_eq!(water_in(&first.reading), Some(30.0));
        board.tell(&[]);
        assert!(board.lock().api.last.is_none());
        assert!(first.frames.try_recv().is_err());

        board.tell(&[sample(2, 3100)]);
        assert_eq!(told(&first), Some(31.0));
        board.tell(&[]);
        let (second, _) = join();
        assert_eq!(water_in(&second.reading), Some(31.0));
        board.tell(&[]);
        assert!(second.frames.try_recv().is_err());
        board.tell(&[sample(3, 3200)]);
        assert_eq!([told(&first), told(&second)], [Some(32.0); 2]);

        board.lock().api.closed(&name, first.id);
        board.tell(&[]);
        let (again, _) = join();
        assert_eq!(water_in(&again.reading), Some(32.0));
        board.tell(&[sample(4, 3300)]);
        assert_eq!([told(&second), told(&again)], [Some(33.0); 2]);

        board.set_switches(false, &ApiWanted::default(), Instant::now());
        for joined in [&second, &again] {
            assert!(matches!(joined.frames.try_recv(), Ok(Push::Bye)));
        }
    }

    #[test]
    fn a_session_that_idled_or_was_evicted_is_refused_no_session() {
        let mut api = Api::default();
        api.set(&wanted());
        let start = Instant::now();
        let name = api.begin().unwrap();
        signer(api.check(&info(&name, NUMBER, 1), start, HERE));
        signer(api.check(
            &info(&name, NUMBER, 2),
            start + Duration::from_secs(89),
            HERE,
        ));
        let late = start + Duration::from_secs(89 + 91);
        assert_eq!(api.check(&info(&name, NUMBER, 3), late, HERE), no_session());

        let first = api.begin().unwrap();
        signer(api.check(&info(&first, NUMBER, 1), late, HERE));
        for _ in 0..MOST_ENTRIES {
            let other = api.begin().unwrap();
            signer(api.check(&info(&other, OTHER, 1), late, HERE));
        }
        assert_eq!(
            api.check(&info(&first, NUMBER, 2), late, HERE),
            no_session()
        );
    }

    #[test]
    fn a_request_recorded_before_a_restart_is_refused_no_session() {
        let before = server(false, &wanted());
        let name = before.board.api_begin().unwrap();
        let recorded = info(&name, NUMBER, 1);
        signer(before.board.api_check(&recorded, Instant::now(), HERE));

        let after = server(false, &wanted());
        assert_eq!(
            after.board.api_check(&recorded, Instant::now(), HERE),
            no_session()
        );
        after.board.api_begin().unwrap();
        assert_eq!(
            after.board.api_check(&recorded, Instant::now(), HERE),
            no_session()
        );
    }

    #[test]
    fn an_answer_replayed_into_a_new_session_fails_its_signature() {
        let server = server(false, &wanted());
        let first = server.board.api_begin().unwrap();
        let answer = route(&server, &info(&first, NUMBER, 1));
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
        let recorded = head
            .lines()
            .find_map(|line| line.strip_prefix("X-Coldplate-Signature: "))
            .and_then(from_hex)
            .unwrap();

        let second = server.board.api_begin().unwrap();
        let now = signer(
            server
                .board
                .api_check(&info(&second, OTHER, 1), Instant::now(), HERE),
        );
        let message = answer_message(
            &now.name,
            &now.number,
            &now.signature,
            "200",
            body.as_bytes(),
        );
        let key = hmac::Key::new(hmac::HMAC_SHA256, &KEY);
        assert!(hmac::verify(&key, &message, &recorded).is_err());
    }

    #[test]
    fn with_the_page_on_and_home_assistant_off_the_api_answers_switched_off() {
        let server = server(true, &ApiWanted::default());
        let answer = route(&server, &info(NAME, NUMBER, 1));
        assert!(answer.starts_with("HTTP/1.1 403 Forbidden\r\n"));
        assert!(!answer.contains("X-Coldplate-Signature"));
        assert!(answer.ends_with("\r\n\r\n{\"ok\":false,\"code\":\"switched-off\"}"));
    }

    #[test]
    fn home_assistant_gets_the_own_name_of_an_aquaero_sensor_under_the_same_id() {
        let entry = |name: &str| {
            let mut seen = Seen::default();
            seen.host = vec![HostSensorInfo {
                id: "aquaero-usb/0123456789abcdef/temp1".into(),
                name: name.into(),
                unit: Unit::Celsius,
                folder: Vec::new(),
            }];
            let infos = values::catalogue(&seen.host, None, &seen.fed_by);
            let info = infos
                .iter()
                .find(|info| info.id == "host/aquaero-usb/0123456789abcdef/temp1")
                .unwrap();
            item(info, &seen, None).unwrap().entry
        };
        let original = crate::aquaero::label("temp1").unwrap();
        assert_eq!(entry(&original)["name"], Value::Null);
        let own = format!("CPU Radiator ({original})");
        assert_eq!(entry(&own)["name"], own);
        assert_eq!(entry(&own)["id"], entry(&original)["id"]);
    }
}
