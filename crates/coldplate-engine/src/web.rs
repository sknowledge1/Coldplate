mod api;
mod devices;
mod discovery;
mod near;
mod view;

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read as _, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream, UdpSocket};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::{digest, hmac};
use coldplate_ipc::i18n::{self, tr, trc};
use coldplate_ipc::{Event, WebPage};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};

use crate::session::{Ask, Asked, SLEEP_GAP};
use view::{Seen, TOPICS};

pub const THREAD: &str = "coldplate-web";
const PAGE: &str = include_str!("web/page.html");
const STYLE: &str = include_str!("web/page.css");
const SCRIPT: &str = include_str!("web/page.js");
const REGULAR: &[u8] = include_bytes!("web/NotoSans-Regular.woff2");
const SEMIBOLD: &[u8] = include_bytes!("web/NotoSans-SemiBold.woff2");
const ICONS: &str = include_str!("../../coldplate-ui/ui/icons.slint");
const ICON: &str = include_str!(
    "../../../assets/icons/flow-window/copper/hicolor/scalable/apps/io.github.sknowledge1.Coldplate.svg"
);
const PASSWORD_LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const PASSWORD_GROUPS: usize = 4;
const GROUP_LEN: usize = 4;
const MOST_CONNECTIONS: usize = 32;
const MOST_SESSIONS: usize = 64;
const SESSION_BYTES: usize = 16;
const SIGNED: &str = "Coldplate ";
const REPLAY_WINDOW: u64 = 64;
const MOST_HEAD: u64 = 8 * 1024;
const MOST_BODY: usize = 16 * 1024;
const VIEWER_QUEUE: usize = 256;
const IDLE: Duration = Duration::from_secs(20);
const WRITE_WAIT: Duration = Duration::from_secs(10);
const KEEP_ALIVE: Duration = Duration::from_secs(15);
const PACKING: Compression = Compression::new(3);
const ANSWER_WAIT: Duration = Duration::from_secs(10);
const DEVICE_WAIT: Duration = Duration::from_secs(120);
#[cfg(not(test))]
const WRONG_PASSWORD_WAIT: Duration = Duration::from_millis(300);
#[cfg(test)]
const WRONG_PASSWORD_WAIT: Duration = Duration::ZERO;
const LOOK: Duration = Duration::from_secs(5);
const SECURITY: &str = "X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n";

#[derive(serde::Deserialize)]
pub struct PageAsk {
    #[serde(flatten)]
    pub action: Ask,
    pub pump_edit: Option<String>,
    pub alarm_edit: Option<String>,
    pub device: Option<String>,
    #[serde(default)]
    pub confirm: Vec<String>,
}

impl From<Ask> for PageAsk {
    fn from(action: Ask) -> Self {
        Self {
            action,
            pump_edit: None,
            alarm_edit: None,
            device: None,
            confirm: Vec::new(),
        }
    }
}

pub enum WebRequest {
    Page(PageAsk, Instant),
    Command(api::Pending),
}

pub struct Asking {
    pub ask: WebRequest,
    pub reply: Sender<String>,
}

pub type Hand = Arc<dyn Fn(Asking) -> bool + Send + Sync>;

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut random = [0u8; N];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    Ok(random)
}

pub fn new_password() -> io::Result<String> {
    let letters: Vec<char> = random::<{ PASSWORD_GROUPS * GROUP_LEN }>()?
        .iter()
        .map(|byte| char::from(PASSWORD_LETTERS[usize::from(byte & 31)]))
        .collect();
    let groups: Vec<String> = letters
        .chunks(GROUP_LEN)
        .map(|group| group.iter().collect())
        .collect();
    Ok(groups.join("-"))
}

pub fn new_key() -> io::Result<[u8; 16]> {
    random::<16>()
}

pub fn new_instance() -> io::Result<String> {
    Ok(hex(&random::<6>()?))
}

pub fn new_device_id() -> io::Result<String> {
    Ok(format!("d-{}", hex(&random::<4>()?)))
}

pub fn pairing(address: &str, port: u16, key: &[u8; 16]) -> String {
    format!("coldplate:1:{address}:{port}:{}", hex(key))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApiWanted {
    pub blocked: bool,
    pub access: coldplate_ipc::assistant::Access,
    pub controls: Vec<Value>,
    pub input_values: BTreeMap<String, Value>,
    pub on: bool,
    pub other_networks: bool,
    pub key: Option<[u8; 16]>,
    pub name: String,
    pub instance: String,
    pub devices: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Followed {
    pub addresses: Vec<String>,
    pub problem: Option<String>,
    pub api_addresses: Vec<String>,
    pub public: bool,
    pub heard: Option<(u64, String)>,
}

pub fn answer(asked: &Asked) -> String {
    if asked.pump_edit.is_some() || asked.alarm_edit.is_some() {
        return json!({
            "ok": false,
            "error": tr("Reload the web page and review the change again."),
            "review": asked.question,
            "pump_edit": asked.pump_edit,
            "alarm_edit": asked.alarm_edit,
        })
        .to_string();
    }
    let error = asked.outcome.reply.iter().find_map(|event| match event {
        Event::Failed { message } => Some(message.as_str()),
        _ => None,
    });
    json!({
        "ok": asked.outcome.reply.contains(&Event::Done),
        "error": error,
        "point": asked.point,
        "question": asked.question,
        "switches": asked.switches,
        "unmark": asked.unmark,
        "undo": asked.undo,
    })
    .to_string()
}

fn refusal(message: &str) -> String {
    json!({ "ok": false, "error": message }).to_string()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Allowed {
    Yes,
    NewSession,
    No,
}

#[derive(Default)]
struct Session {
    top: u64,
    seen: u64,
    used: u64,
}

impl Session {
    fn takes(&mut self, count: u64) -> bool {
        if count > self.top {
            let ahead = count - self.top;
            self.seen = if ahead >= REPLAY_WINDOW {
                0
            } else {
                self.seen << ahead
            };
            self.seen |= 1;
            self.top = count;
            return true;
        }
        let behind = self.top - count;
        if count == 0 || behind >= REPLAY_WINDOW || self.seen & (1 << behind) != 0 {
            return false;
        }
        self.seen |= 1 << behind;
        true
    }
}

pub fn near(peer: IpAddr) -> bool {
    let peer = match peer {
        IpAddr::V4(peer) => peer,
        IpAddr::V6(peer) => match peer.to_ipv4_mapped() {
            Some(peer) => peer,
            None => return peer.is_loopback(),
        },
    };
    peer.is_loopback() || peer.is_private() || peer.is_link_local()
}

fn lan_addresses() -> Vec<String> {
    let found = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|socket| {
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        socket.local_addr()
    });
    match found {
        Ok(address) if near(address.ip()) && !address.ip().is_loopback() => {
            vec![address.ip().to_string()]
        }
        _ => Vec::new(),
    }
}

fn literals(script: &str, call: &str, count: usize) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    let mut rest = script;
    while let Some(at) = rest.find(call) {
        let named = rest[..at]
            .chars()
            .next_back()
            .is_some_and(|before| before.is_alphanumeric() || before == '_' || before == '.');
        rest = &rest[at + call.len()..];
        if named {
            continue;
        }
        let mut texts = Vec::new();
        let mut after = rest;
        for _ in 0..count {
            after = after.trim_start_matches([',', ' ', '\n']);
            let mut read = serde_json::Deserializer::from_str(after).into_iter::<String>();
            let Some(Ok(text)) = read.next() else {
                break;
            };
            after = &after[read.byte_offset()..];
            texts.push(text);
        }
        if texts.len() == count {
            found.push(texts);
        }
    }
    found
}

static VERSION: LazyLock<String> = LazyLock::new(|| {
    let mut all = digest::Context::new(&digest::SHA256);
    for part in [PAGE.as_bytes(), STYLE.as_bytes(), SCRIPT.as_bytes()] {
        all.update(part);
    }
    hex(&all.finish().as_ref()[..8])
});

fn page(session: &str) -> String {
    let mut plain = serde_json::Map::new();
    for call in ["tr(", "trf("] {
        for text in literals(SCRIPT, call, 1) {
            plain.insert(text[0].clone(), Value::String(tr(&text[0])));
        }
    }
    let mut contexts = serde_json::Map::new();
    for text in literals(SCRIPT, "trc(", 2) {
        contexts.insert(
            format!("{}\u{4}{}", text[0], text[1]),
            Value::String(trc(&text[0], &text[1])),
        );
    }
    let start = json!({
        "version": *VERSION,
        "session": session,
        "language": i18n::language(),
        "texts": plain,
        "contexts": contexts,
        "icons": icons(),
    });
    PAGE.replace("{version}", &VERSION)
        .replace("{start}", &start.to_string().replace('<', "\\u003c"))
}

fn icons() -> Value {
    let mut drawn: serde_json::Map<String, Value> = ICONS
        .lines()
        .filter_map(|line| {
            let (name, path) = line
                .trim()
                .strip_prefix("out property <string> ")?
                .split_once(": \"")?;
            Some((name.to_string(), Value::from(path.strip_suffix("\";")?)))
        })
        .collect();
    for name in crate::icons::names() {
        drawn
            .entry(name)
            .or_insert_with(|| Value::from(crate::icons::commands(name)));
    }
    drawn.retain(|name, _| SCRIPT.contains(&format!("\"{name}\"")));
    Value::Object(drawn)
}

fn frame(topic: &str, data: &Value) -> Arc<str> {
    format!("event: {topic}\ndata: {data}\n\n").into()
}

#[derive(Default)]
struct Shown {
    seen: Seen,
    frames: HashMap<&'static str, Arc<str>>,
    viewers: Vec<SyncSender<Arc<str>>>,
    password: String,
    sessions: HashMap<String, Session>,
    uses: u64,
    live: bool,
    page: bool,
    api: api::Api,
}

impl Shown {
    fn send(&mut self, frame: &Arc<str>) {
        self.viewers
            .retain(|viewer| viewer.try_send(Arc::clone(frame)).is_ok());
    }

    fn renew(&mut self, topics: &[&'static str]) {
        if self.viewers.is_empty() {
            for topic in topics {
                self.frames.remove(topic);
            }
            return;
        }
        for &topic in topics {
            let now = frame(topic, &self.seen.topic(topic));
            if self.frames.get(topic) != Some(&now) {
                self.frames.insert(topic, Arc::clone(&now));
                self.send(&now);
            }
        }
    }
}

#[derive(Default)]
struct Board {
    shown: Mutex<Shown>,
}

impl Board {
    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, events: &[Event]) {
        let mut shown = self.lock();
        shown.seen = Seen::default();
        shown.frames.clear();
        for event in events {
            shown.seen.take(event);
        }
        shown.live = true;
        shown.renew(&TOPICS);
        let shown = &mut *shown;
        shown.api.publish(&shown.seen, true);
    }

    fn end(&self) {
        let mut shown = self.lock();
        shown.live = false;
        shown.viewers.clear();
        shown.frames.clear();
        shown.seen = Seen::default();
        shown.api.end_all(false);
    }

    fn tell(&self, events: &[Event]) {
        if events.is_empty() {
            return;
        }
        let mut shown = self.lock();
        if !shown.live {
            return;
        }
        let mut changed: Vec<&'static str> = Vec::new();
        let mut dirty = false;
        for event in events {
            if let Event::Sample(sample) = event {
                let last = shown.seen.time;
                if last != 0 && (sample.time > last + SLEEP_GAP || sample.time < last) {
                    shown.api.end_all(false);
                }
            } else {
                dirty = true;
            }
            for &topic in shown.seen.take(event) {
                if !changed.contains(&topic) {
                    changed.push(topic);
                }
            }
        }
        shown.renew(&changed);
        let shown = &mut *shown;
        shown.api.publish(&shown.seen, dirty);
    }

    fn set_switches(&self, page: bool, api: &ApiWanted, now: Instant) {
        let mut shown = self.lock();
        let shown = &mut *shown;
        if !page {
            shown.viewers.clear();
            shown.sessions.clear();
            shown.seen.devices.forget_waiting();
        }
        shown.page = page;
        shown.api.sweep(now);
        if shown.api.set(api) {
            shown.api.publish(&shown.seen, true);
        }
    }

    fn page_on(&self) -> bool {
        self.lock().page
    }

    fn api_heard(&self) -> Option<(u64, String)> {
        self.lock().api.heard()
    }

    fn set_password(&self, password: &str) {
        let mut shown = self.lock();
        shown.password = password.to_string();
        shown.viewers.clear();
        shown.sessions.clear();
        shown.seen.devices.forget_waiting();
    }

    fn open(&self) -> io::Result<String> {
        let session = hex(&random::<SESSION_BYTES>()?);
        let mut shown = self.lock();
        if shown.sessions.len() >= MOST_SESSIONS {
            let oldest = shown
                .sessions
                .iter()
                .min_by_key(|(_, session)| session.used)
                .map(|(name, _)| name.clone());
            if let Some(oldest) = oldest {
                shown.sessions.remove(&oldest);
            }
        }
        shown.uses += 1;
        let used = shown.uses;
        shown.sessions.insert(
            session.clone(),
            Session {
                used,
                ..Session::default()
            },
        );
        Ok(session)
    }

    fn allows(&self, request: &Request) -> Allowed {
        let signed = request
            .authorization
            .as_deref()
            .and_then(|value| value.strip_prefix(SIGNED))
            .map(|value| value.trim().splitn(3, '.').collect::<Vec<_>>());
        let Some([name, count, signature]) = signed.as_deref() else {
            return Allowed::No;
        };
        let (Ok(count), Some(signature)) = (count.parse::<u64>(), from_hex(signature)) else {
            return Allowed::No;
        };
        let mut shown = self.lock();
        if shown.password.is_empty() {
            return Allowed::No;
        }
        let key = hmac::Key::new(hmac::HMAC_SHA256, shown.password.as_bytes());
        shown.uses += 1;
        let used = shown.uses;
        let Some(session) = shown.sessions.get_mut(*name) else {
            return Allowed::NewSession;
        };
        let mut message =
            format!("{name}\n{count}\n{}\n{}\n", request.method, request.path).into_bytes();
        message.extend_from_slice(&request.body);
        if hmac::verify(&key, &message, &signature).is_err() || !session.takes(count) {
            return Allowed::No;
        }
        session.used = used;
        Allowed::Yes
    }

    fn devices<T>(&self, change: impl FnOnce(&mut devices::Devices) -> T) -> T {
        let mut shown = self.lock();
        let answer = change(&mut shown.seen.devices);
        shown.renew(&["devices"]);
        answer
    }

    fn join(&self, viewer: SyncSender<Arc<str>>) -> String {
        let mut shown = self.lock();
        if !shown.live {
            return String::new();
        }
        shown.seen.devices.joined(Instant::now());
        let Shown { seen, frames, .. } = &mut *shown;
        let mut first = String::new();
        for topic in TOPICS {
            let now = frames
                .entry(topic)
                .or_insert_with(|| frame(topic, &seen.topic(topic)));
            first.push_str(now);
        }
        first.push_str(&frame("history", &seen.history()));
        shown.viewers.push(viewer);
        first
    }
}

#[derive(Default)]
struct Request {
    method: String,
    path: String,
    authorization: Option<String>,
    body: Vec<u8>,
    close: bool,
    query: Option<String>,
    origin: bool,
    gzip: bool,
}

fn takes_gzip(offered: &str) -> bool {
    offered.split(',').any(|coding| {
        let mut parts = coding.split(';').map(str::trim);
        parts
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("gzip"))
            && parts.all(|part| {
                part.to_ascii_lowercase()
                    .strip_prefix("q=")
                    .is_none_or(|weight| weight.parse::<f32>().is_ok_and(|weight| weight > 0.0))
            })
    })
}

fn follow<W: Write>(stream: &mut W, first: String, frames: &Receiver<Arc<str>>) -> io::Result<()> {
    stream.write_all(first.as_bytes())?;
    drop(first);
    stream.flush()?;
    loop {
        match frames.recv_timeout(KEEP_ALIVE) {
            Ok(frame) => stream.write_all(frame.as_bytes())?,
            Err(RecvTimeoutError::Timeout) => stream.write_all(b": still here\n\n")?,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        stream.flush()?;
    }
}

fn read_request<R: BufRead>(reader: &mut R) -> io::Result<Option<Request>> {
    let too_long = || io::Error::new(io::ErrorKind::InvalidData, "the request is too long");
    let mut head = reader.by_ref().take(MOST_HEAD);
    let mut line = String::new();
    if head.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut words = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (words.next(), words.next(), words.next())
    else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "no request line",
        ));
    };
    let mut request = Request {
        method: method.to_string(),
        path: target
            .split(['?', '#'])
            .next()
            .unwrap_or(target)
            .to_string(),
        authorization: None,
        body: Vec::new(),
        close: version != "HTTP/1.1",
        query: target.split_once('?').map(|(_, query)| query.to_string()),
        origin: false,
        gzip: false,
    };
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if head.read_line(&mut line)? == 0 || !line.ends_with('\n') {
            return Err(too_long());
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "authorization" => request.authorization = Some(value.to_string()),
            "content-length" => {
                length = value
                    .parse()
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "no length"))?;
            }
            "connection" => request.close |= value.eq_ignore_ascii_case("close"),
            "origin" => request.origin = true,
            "accept-encoding" => request.gzip |= takes_gzip(value),
            "transfer-encoding" => return Err(too_long()),
            _ => {}
        }
    }
    if length > MOST_BODY {
        return Err(too_long());
    }
    request.body = vec![0; length];
    reader.read_exact(&mut request.body)?;
    Ok(Some(request))
}

fn respond_headed<W: Write>(
    stream: &mut W,
    status: &str,
    kind: &str,
    caching: &str,
    extra: &str,
    body: &[u8],
) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: {caching}\r\n{SECURITY}{extra}\r\n",
        body.len()
    );
    stream.write_all(&[head.as_bytes(), body].concat())?;
    stream.flush()
}

fn respond<W: Write>(
    stream: &mut W,
    status: &str,
    kind: &str,
    caching: &str,
    body: &[u8],
) -> io::Result<()> {
    respond_headed(stream, status, kind, caching, "", body)
}

fn respond_json<W: Write>(stream: &mut W, status: &str, body: &str) -> io::Result<()> {
    respond(
        stream,
        status,
        "application/json",
        "no-store",
        body.as_bytes(),
    )
}

struct Server {
    board: Arc<Board>,
    hand: Hand,
    stop: AtomicBool,
    connections: AtomicUsize,
    peers: Mutex<HashMap<IpAddr, usize>>,
}

struct Connection<'a>(&'a AtomicUsize);

impl Drop for Connection<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Server {
    fn accept(self: &Arc<Self>, listener: &TcpListener) {
        for stream in listener.incoming() {
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) if error.kind() == io::ErrorKind::InvalidInput => return,
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            if self.connections.fetch_add(1, Ordering::Relaxed) >= MOST_CONNECTIONS {
                self.connections.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let server = Arc::clone(self);
            let spawned = thread::Builder::new()
                .name(THREAD.to_string())
                .spawn(move || {
                    let _connection = Connection(&server.connections);
                    let _ = server.serve(stream);
                });
            if spawned.is_err() {
                self.connections.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn serve(&self, mut stream: TcpStream) -> io::Result<()> {
        stream.set_read_timeout(Some(IDLE))?;
        stream.set_write_timeout(Some(WRITE_WAIT))?;
        stream.set_nodelay(true)?;
        let peer = stream.peer_addr()?.ip();
        if !near(peer) {
            return respond(
                &mut stream,
                "403 Forbidden",
                "text/plain; charset=utf-8",
                "no-store",
                b"Coldplate answers only to the network it is in.\n",
            );
        }
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut link = api::Link::new(peer);
        while !self.stop.load(Ordering::Relaxed) {
            let Some(request) = read_request(&mut reader)? else {
                break;
            };
            let close = request.close;
            if self.route(&mut stream, &request, &mut link)? || close {
                break;
            }
        }
        stream.shutdown(Shutdown::Both)
    }

    fn route<'a, W: Write>(
        &'a self,
        stream: &mut W,
        request: &Request,
        link: &mut api::Link<'a>,
    ) -> io::Result<bool> {
        let queued = Instant::now();
        if request.path == "/api" || request.path.starts_with("/api/") {
            return self.api(stream, request, link, queued);
        }
        let open = |kind: &str, caching: &str, body: &[u8], stream: &mut W| {
            respond(stream, "200 OK", kind, caching, body).map(|()| false)
        };
        let get = request.method == "GET";
        let path = if self.board.page_on() {
            request.path.as_str()
        } else {
            ""
        };
        let caching = if request.query.as_ref() == Some(&*VERSION) {
            "max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        match path {
            "/" if get => open(
                "text/html; charset=utf-8",
                "no-store",
                page(&self.board.open()?).as_bytes(),
                stream,
            ),
            "/page.css" if get => {
                open("text/css; charset=utf-8", caching, STYLE.as_bytes(), stream)
            }
            "/page.js" if get => open(
                "text/javascript; charset=utf-8",
                caching,
                SCRIPT.as_bytes(),
                stream,
            ),
            "/icon.svg" if get => open("image/svg+xml", "max-age=86400", ICON.as_bytes(), stream),
            "/NotoSans-Regular.woff2" if get => {
                open("font/woff2", "max-age=86400", REGULAR, stream)
            }
            "/NotoSans-SemiBold.woff2" if get => {
                open("font/woff2", "max-age=86400", SEMIBOLD, stream)
            }
            "/begin" if request.method == "POST" => match self.board.open() {
                Ok(session) => {
                    let body = json!({ "session": session }).to_string();
                    respond_json(stream, "200 OK", &body).map(|()| false)
                }
                Err(error) => {
                    let body = refusal(&error.to_string());
                    respond_json(stream, "503 Service Unavailable", &body).map(|()| false)
                }
            },
            "/events" | "/ask" => {
                match self.board.allows(request) {
                    Allowed::Yes => {}
                    Allowed::NewSession => {
                        let body = json!({ "ok": false, "session": false }).to_string();
                        return respond_json(stream, "401 Unauthorized", &body).map(|()| false);
                    }
                    Allowed::No => {
                        thread::sleep(WRONG_PASSWORD_WAIT);
                        return respond_json(stream, "401 Unauthorized", &refusal(""))
                            .map(|()| false);
                    }
                }
                match (request.method.as_str(), request.path.as_str()) {
                    ("GET", "/events") => self.events(stream, request.gzip).map(|()| true),
                    ("POST", "/ask") => self.ask(stream, &request.body, queued).map(|()| false),
                    _ => {
                        respond_json(stream, "405 Method Not Allowed", &refusal("")).map(|()| false)
                    }
                }
            }
            _ => respond(
                stream,
                "404 Not Found",
                "text/plain; charset=utf-8",
                "no-store",
                b"Not here.\n",
            )
            .map(|()| false),
        }
    }

    fn events<W: Write>(&self, stream: &mut W, gzip: bool) -> io::Result<()> {
        let (viewer, frames) = mpsc::sync_channel(VIEWER_QUEUE);
        let mut first = self.board.join(viewer);
        let coding = if gzip {
            "Content-Encoding: gzip\r\n"
        } else {
            ""
        };
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Accel-Buffering: no\r\n{coding}Connection: close\r\n{SECURITY}\r\n"
        );
        if !gzip {
            first.insert_str(0, &head);
            return follow(stream, first, &frames);
        }
        stream.write_all(head.as_bytes())?;
        let mut nowhere = io::sink();
        let mut packed = GzEncoder::new(stream as &mut dyn Write, PACKING);
        let told = follow(&mut packed, first, &frames);
        if told.is_err() {
            *packed.get_mut() = &mut nowhere;
        }
        told
    }

    fn ask<W: Write>(&self, stream: &mut W, body: &[u8], queued: Instant) -> io::Result<()> {
        let ask: PageAsk = match serde_json::from_slice(body) {
            Ok(ask) => ask,
            Err(error) => {
                return respond_json(stream, "400 Bad Request", &refusal(&error.to_string()));
            }
        };
        let wait = match ask.device {
            Some(_) => DEVICE_WAIT,
            None => ANSWER_WAIT,
        };
        let (reply, answered) = mpsc::channel();
        let answer = (self.hand)(Asking {
            ask: WebRequest::Page(ask, queued),
            reply,
        })
        .then(|| answered.recv_timeout(wait).ok())
        .flatten();
        match answer {
            Some(answer) => respond_json(stream, "200 OK", &answer),
            None => respond_json(
                stream,
                "503 Service Unavailable",
                &refusal(&tr("Coldplate's service did not answer.")),
            ),
        }
    }
}

struct Listener(Arc<TcpListener>);

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: the Arc keeps the descriptor alive. On Linux shutdown wakes a blocked accept.
        unsafe { libc::shutdown(self.0.as_raw_fd(), libc::SHUT_RDWR) };
    }
}

struct Serving {
    port: u16,
    server: Arc<Server>,
    listeners: BTreeMap<Ipv4Addr, Listener>,
}

impl Serving {
    fn bind(&mut self, address: Ipv4Addr) -> io::Result<()> {
        if let std::collections::btree_map::Entry::Vacant(slot) = self.listeners.entry(address) {
            let socket = Arc::new(TcpListener::bind((address, self.port))?);
            let listener = Listener(Arc::clone(&socket));
            let server = Arc::clone(&self.server);
            thread::Builder::new()
                .name(THREAD.to_string())
                .spawn(move || server.accept(&socket))?;
            slot.insert(listener);
        }
        Ok(())
    }

    fn refresh(&mut self, own: &[near::Interface], wide: bool) -> Option<String> {
        let mut addresses = vec![Ipv4Addr::LOCALHOST];
        for interface in own {
            let address = interface.address;
            if (wide || interface.ethernet) && (address.is_private() || address.is_link_local()) {
                addresses.push(address);
            }
        }
        self.listeners
            .retain(|address, _| addresses.contains(address));
        let mut problem = None;
        for address in addresses {
            if let Err(error) = self.bind(address) {
                problem.get_or_insert_with(|| format!("{address}: {error}"));
            }
        }
        problem
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.server.stop.store(true, Ordering::Relaxed);
        self.server.board.end();
    }
}

pub struct Web {
    discovery: Option<discovery::Discovery>,
    announce_on: Option<Ipv4Addr>,
    hand: Hand,
    board: Arc<Board>,
    serving: Option<Serving>,
    password: String,
    shown: (Vec<String>, Option<String>),
    near: (Vec<String>, bool),
    next_look: Instant,
    wide: bool,
}

impl Web {
    pub fn for_a_device(&self, asking: Asking) -> Option<Asking> {
        let Asking { ask, reply } = asking;
        match ask {
            WebRequest::Page(ask, queued) if ask.device.is_some() => {
                let id = ask.device.clone().unwrap_or_default();
                self.board
                    .devices(|devices| devices.ask(&id, ask, reply, queued));
                None
            }
            ask => Some(Asking { ask, reply }),
        }
    }

    pub fn next_request(&self, now: Instant) -> Option<coldplate_ipc::Request> {
        self.serving.as_ref()?;
        let mut shown = self.board.lock();
        let viewed = !shown.viewers.is_empty();
        let request = shown.seen.devices.next(now, viewed)?;
        shown.renew(&["devices"]);
        Some(request)
    }

    pub fn answered(&self, events: &[Event], now: Instant) -> Vec<Event> {
        self.board.devices(|devices| devices.answered(events, now))
    }

    pub fn overheard(&self, events: &[Event]) {
        let told = |event: &Event| matches!(event, Event::Done | Event::Failed { .. });
        if self.serving.is_some() && !events.iter().all(told) {
            self.tell(events);
        }
    }

    pub fn answer_request(
        &self,
        session: &mut crate::session::Session,
        request: WebRequest,
        port: Option<&mut dyn crate::session::Port>,
        now: Instant,
    ) -> (Vec<Event>, String) {
        match request {
            WebRequest::Page(ask, queued) => {
                if session.octo_changed_since(queued) {
                    return (Vec::new(), refusal(&crate::session::octo_changed_message()));
                }
                let asked = session.asked(ask, port, now);
                let text = answer(&asked);
                (asked.outcome.broadcast, text)
            }
            WebRequest::Command(pending) => pending.answer(&self.board, session, port, now),
        }
    }

    pub fn new(hand: Hand) -> Self {
        let now = Instant::now();
        Self {
            hand,
            board: Arc::new(Board::default()),
            discovery: None,
            announce_on: None,
            serving: None,
            password: String::new(),
            shown: (Vec::new(), None),
            near: (Vec::new(), false),
            next_look: now,
            wide: false,
        }
    }

    pub fn none() -> Self {
        Self::new(Arc::new(|_| false))
    }

    #[cfg(test)]
    pub(super) fn shows(&self, topic: &str) -> String {
        self.board.lock().seen.topic(topic).to_string()
    }

    pub(super) fn start(&mut self, port: u16, snapshot: &[Event]) {
        let server = Arc::new(Server {
            board: Arc::clone(&self.board),
            hand: Arc::clone(&self.hand),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            peers: Mutex::new(HashMap::new()),
        });
        self.board.begin(snapshot);
        self.serving = Some(Serving {
            port,
            server,
            listeners: BTreeMap::new(),
        });
    }

    pub fn follow(
        &mut self,
        wanted: WebPage,
        password: &str,
        api: &ApiWanted,
        now: Instant,
        snapshot: impl FnOnce() -> Vec<Event>,
    ) -> Followed {
        let page = wanted.on && !password.is_empty();
        let on = page || (api.on && api.key.is_some());
        let wide = page || api.other_networks;
        self.board.set_switches(page, api, now);
        if password != self.password {
            self.password = password.to_string();
            self.board.set_password(password);
        }
        if !on {
            self.serving = None;
            self.shown = (Vec::new(), None);
            self.near = (Vec::new(), false);
        } else {
            if self
                .serving
                .as_ref()
                .is_none_or(|serving| serving.port != wanted.port)
            {
                self.serving = None;
                self.start(wanted.port, &snapshot());
                self.next_look = now;
            }
            if (now >= self.next_look || wide != self.wide)
                && let Some(serving) = &mut self.serving
            {
                self.next_look = now + LOOK;
                self.wide = wide;
                let own = near::interfaces();
                let problem = serving.refresh(&own, wide);
                let public = near::public(&own);
                let bound: Vec<_> = own
                    .into_iter()
                    .filter(|interface| serving.listeners.contains_key(&interface.address))
                    .collect();
                let lan = lan_addresses();
                let addresses = near::own_addresses(&bound, &lan);
                self.announce_on = lan
                    .first()
                    .filter(|address| !public && addresses.contains(address))
                    .and_then(|address| address.parse().ok());
                let page_addresses = lan
                    .into_iter()
                    .filter(|address| {
                        address
                            .parse::<Ipv4Addr>()
                            .is_ok_and(|ip| serving.listeners.contains_key(&ip))
                    })
                    .collect();
                self.shown = (page_addresses, problem);
                self.near = (addresses, public);
            }
        }
        let discovery_problem = discovery::Discovery::follow(
            &mut self.discovery,
            api,
            self.announce_on
                .filter(|_| self.serving.is_some() && !self.near.1),
            wanted.port,
            now,
        )
        .err()
        .map(|error| {
            coldplate_ipc::i18n::trf("Cannot announce Coldplate on this network. {0}", &[&error])
        });
        Followed {
            addresses: self.shown.0.clone(),
            problem: self.shown.1.clone().or(discovery_problem),
            api_addresses: if api.on {
                self.near.0.clone()
            } else {
                Vec::new()
            },
            public: api.on && self.near.1,
            heard: self.board.api_heard(),
        }
    }

    pub fn sleeping(&self) {
        self.board.api_end(true);
    }

    pub fn woke(&self) {
        self.board.api_end(false);
    }

    pub fn bye(&self) {
        self.board.api_end(true);
    }

    pub fn tell(&self, events: &[Event]) {
        if self.serving.is_some() {
            self.board.tell(events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGE: &[u8] = br#"{"do":"fan","fan":8,"key":"power","value":500}"#;

    fn signed(password: &str, session: &str, count: u64, body: &[u8]) -> Request {
        let key = hmac::Key::new(hmac::HMAC_SHA256, password.as_bytes());
        let mut message = format!("{session}\n{count}\nPOST\n/ask\n").into_bytes();
        message.extend_from_slice(CHANGE);
        let signature = hex(hmac::sign(&key, &message).as_ref());
        Request {
            method: "POST".into(),
            path: "/ask".into(),
            authorization: Some(format!("{SIGNED}{session}.{count}.{signature}")),
            body: body.to_vec(),
            ..Request::default()
        }
    }

    fn server(page: bool, called: &Arc<AtomicBool>) -> (Server, String, [u8; 16]) {
        let board = Arc::new(Board::default());
        let password = new_password().unwrap();
        board.set_password(&password);
        let key = new_key().unwrap();
        let api = ApiWanted {
            on: true,
            key: Some(key),
            ..ApiWanted::default()
        };
        board.set_switches(page, &api, Instant::now());
        let called = Arc::clone(called);
        let server = Server {
            board,
            hand: Arc::new(move |_| {
                called.store(true, Ordering::Relaxed);
                false
            }),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            peers: Mutex::new(HashMap::new()),
        };
        (server, password, key)
    }

    fn route(server: &Server, request: &Request) -> String {
        let mut answer = Vec::new();
        let mut link = api::Link::new(IpAddr::V4(Ipv4Addr::LOCALHOST));
        server.route(&mut answer, request, &mut link).unwrap();
        String::from_utf8(answer).unwrap()
    }

    #[test]
    fn switching_the_page_off_ends_its_open_streams_while_home_assistant_keeps_the_listener() {
        let board = Board::default();
        board.set_password(&new_password().unwrap());
        let api = ApiWanted {
            on: true,
            key: Some([7; 16]),
            ..ApiWanted::default()
        };
        board.set_switches(true, &api, Instant::now());
        board.begin(&[]);
        let (viewer, frames) = mpsc::sync_channel(VIEWER_QUEUE);
        board.join(viewer);
        let session = board.open().unwrap();
        board.set_switches(false, &api, Instant::now());
        assert!(matches!(
            frames.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert!(!board.lock().sessions.contains_key(&session));
    }

    #[test]
    fn the_page_brings_its_own_session_and_keeps_its_files_until_they_change() {
        let (server, password, _) = server(true, &Arc::default());
        let get = |path: &str, query: Option<&str>| {
            let request = Request {
                method: "GET".into(),
                path: path.into(),
                query: query.map(str::to_string),
                ..Request::default()
            };
            route(&server, &request)
        };
        let page = get("/", None);
        assert!(page.contains("Cache-Control: no-store\r\n"));
        assert!(page.contains(&format!("/page.js?{}", *VERSION)));
        let start = page.split_once("type=\"application/json\">").unwrap().1;
        let start: Value = serde_json::from_str(start.split_once("</script>").unwrap().0).unwrap();
        let session = start["session"].as_str().unwrap();
        let ask = signed(&password, session, 1, CHANGE);
        assert_eq!(server.board.allows(&ask), Allowed::Yes);
        for path in ["/page.js", "/page.css"] {
            assert!(
                get(path, Some(&VERSION))
                    .contains("Cache-Control: max-age=31536000, immutable\r\n")
            );
            assert!(get(path, Some("another")).contains("Cache-Control: no-cache\r\n"));
        }
    }

    struct Sent(Vec<u8>, Sender<Vec<u8>>);

    impl Write for Sent {
        fn write(&mut self, part: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(part);
            Ok(part.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            let gone = |_| io::Error::from(io::ErrorKind::BrokenPipe);
            self.1.send(std::mem::take(&mut self.0)).map_err(gone)
        }
    }

    #[test]
    fn a_packed_stream_tells_the_same_and_every_frame_leaves_at_once() {
        let stream = |gzip: bool| {
            let (server, password, _) = server(true, &Arc::default());
            let (server, (out, sent)) = (&server, mpsc::channel());
            server.board.begin(&[]);
            let session = server.board.open().unwrap();
            let key = hmac::Key::new(hmac::HMAC_SHA256, password.as_bytes());
            let message = format!("{session}\n1\nGET\n/events\n");
            let signature = hex(hmac::sign(&key, message.as_bytes()).as_ref());
            let request = Request {
                method: "GET".into(),
                path: "/events".into(),
                authorization: Some(format!("{SIGNED}{session}.1.{signature}")),
                gzip,
                ..Request::default()
            };
            thread::scope(move |scope| {
                scope.spawn(move || {
                    let mut link = api::Link::new(IpAddr::V4(Ipv4Addr::LOCALHOST));
                    server.route(&mut Sent(Vec::new(), out), &request, &mut link)
                });
                let next = || sent.recv_timeout(ANSWER_WAIT).unwrap();
                let mut parts = vec![next()];
                for version in ["1.2.3", "1.2.4"] {
                    server.board.tell(&[Event::Hello {
                        protocol: coldplate_ipc::PROTOCOL,
                        version: version.into(),
                        newer_settings: None,
                    }]);
                    parts.push(next());
                }
                server.board.end();
                parts
            })
        };
        let (plain, packed) = (stream(false), stream(true));
        let split = |part: &[u8]| {
            let end = part.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
            let head = String::from_utf8(part[..end].to_vec()).unwrap();
            (head, part[end..].to_vec())
        };
        let (plain_head, plain_first) = split(&plain[0]);
        let (packed_head, packed_first) = split(&packed[0]);
        assert!(!plain_head.contains("Content-Encoding"));
        assert!(plain_head.contains("\r\nX-Accel-Buffering: no\r\n"));
        assert_eq!(
            packed_head.replace("Content-Encoding: gzip\r\n", ""),
            plain_head
        );
        assert_ne!(packed_head, plain_head);
        let mut reader = flate2::write::GzDecoder::new(Vec::new());
        for (plain, packed) in [
            (&plain_first, &packed_first),
            (&plain[1], &packed[1]),
            (&plain[2], &packed[2]),
        ] {
            reader.write_all(packed).unwrap();
            reader.flush().unwrap();
            assert_eq!(&std::mem::take(reader.get_mut()), plain);
        }
    }

    struct Stuck(usize);

    impl Write for Stuck {
        fn write(&mut self, part: &[u8]) -> io::Result<usize> {
            self.0 += 1;
            if self.0 == 1 {
                Ok(part.len())
            } else {
                Err(io::ErrorKind::WouldBlock.into())
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_stuck_viewer_is_given_up_after_one_write_that_fails() {
        let (server, ..) = server(true, &Arc::default());
        server.board.begin(&[]);
        let mut stuck = Stuck(0);
        assert!(server.events(&mut stuck, true).is_err());
        assert_eq!(stuck.0, 2);
    }

    #[test]
    fn only_a_client_that_takes_gzip_is_offered_it() {
        for (offered, taken) in [
            ("Accept-Encoding: gzip, deflate, br, zstd\r\n", true),
            ("accept-encoding: br;q=1.0, GZIP; q=0.5\r\n", true),
            ("Accept-Encoding: gzip;q=0\r\n", false),
            ("Accept-Encoding: gzip; q=0.000, deflate\r\n", false),
            ("Accept-Encoding: gzip;q=much\r\n", false),
            ("Accept-Encoding: identity, x-gzip\r\n", false),
            ("Accept-Encoding:\r\n", false),
            ("", false),
        ] {
            let text = format!("GET /events HTTP/1.1\r\nHost: x\r\n{offered}\r\n");
            let request = read_request(&mut text.as_bytes()).unwrap().unwrap();
            assert_eq!(request.gzip, taken, "{offered}");
        }
    }

    #[test]
    fn a_viewer_who_joins_later_gets_what_changed_while_nobody_watched() {
        let board = Board::default();
        board.begin(&[]);
        let hello = |version: &str| Event::Hello {
            protocol: coldplate_ipc::PROTOCOL,
            version: version.into(),
            newer_settings: None,
        };
        board.tell(&[hello("1.2.3")]);
        let (viewer, frames) = mpsc::sync_channel(VIEWER_QUEUE);
        let first = board.join(viewer);
        assert!(first.contains("\"version\":\"1.2.3\""));
        assert!(first.contains("event: history\n"));
        board.tell(&[hello("1.2.4")]);
        assert!(frames.try_recv().unwrap().contains("\"version\":\"1.2.4\""));
    }

    #[test]
    fn with_the_page_off_a_rightly_signed_ask_answers_404_and_the_hand_is_never_called() {
        let called = Arc::new(AtomicBool::new(false));
        let (server, password, _) = server(false, &called);
        let session = server.board.open().unwrap();
        let answer = route(&server, &signed(&password, &session, 1, CHANGE));
        assert!(answer.starts_with("HTTP/1.1 404 Not Found\r\n"));
        assert!(!called.load(Ordering::Relaxed));
    }

    #[test]
    fn the_home_assistant_key_on_ask_is_refused_and_the_hand_is_never_called() {
        let called = Arc::new(AtomicBool::new(false));
        let (server, _, key) = server(true, &called);
        let session = server.board.open().unwrap();
        let answer = route(&server, &signed(&hex(&key), &session, 1, CHANGE));
        assert!(answer.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        let name = server.board.api_begin().unwrap();
        let number = "00112233445566778899aabbccddeeff";
        let message = format!("coldplate-api-1 request\n{name}\n{number}\n1\nPOST\n/ask\n");
        let mut message = message.into_bytes();
        message.extend_from_slice(CHANGE);
        let signature =
            hex(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &key), &message).as_ref());
        let mut request = signed(&hex(&key), &session, 2, CHANGE);
        request.authorization = Some(format!("Coldplate-API {name} {number} 1 {signature}"));
        let answer = route(&server, &request);
        assert!(answer.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(!called.load(Ordering::Relaxed));
    }

    #[test]
    fn a_change_is_let_through_once_and_only_when_signed_with_the_password() {
        let password = new_password().unwrap();
        let wrong = new_password().unwrap();
        let board = Board::default();
        board.set_password(&password);
        let session = board.open().unwrap();
        let allows = |password: &str, session: &str, count: u64, body: &[u8]| {
            board.allows(&signed(password, session, count, body))
        };

        assert_eq!(allows(&password, &session, 1, CHANGE), Allowed::Yes);
        assert_eq!(allows(&password, &session, 1, CHANGE), Allowed::No);
        assert_eq!(allows(&password, &session, 3, CHANGE), Allowed::Yes);
        assert_eq!(allows(&password, &session, 2, CHANGE), Allowed::Yes);
        assert_eq!(allows(&password, &session, 2, CHANGE), Allowed::No);
        assert_eq!(allows(&password, &session, 0, CHANGE), Allowed::No);
        assert_eq!(allows(&wrong, &session, 4, CHANGE), Allowed::No);
        let other = br#"{"do":"fan","fan":8,"key":"power","value":9900}"#;
        assert_eq!(allows(&password, &session, 4, other), Allowed::No);
        assert_eq!(allows(&password, &session, 4, CHANGE), Allowed::Yes);

        let unknown = "00".repeat(SESSION_BYTES);
        assert_eq!(allows(&password, &unknown, 1, CHANGE), Allowed::NewSession);
        let mut bearer = signed(&password, &session, 5, CHANGE);
        bearer.authorization = Some(format!("Bearer {password}"));
        assert_eq!(board.allows(&bearer), Allowed::No);

        board.set_password(&wrong);
        assert_eq!(allows(&password, &session, 6, CHANGE), Allowed::NewSession);
        let session = board.open().unwrap();
        assert_eq!(allows(&password, &session, 1, CHANGE), Allowed::No);
    }
}
