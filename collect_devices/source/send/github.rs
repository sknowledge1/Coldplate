use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Value, json};
use ureq::RequestBuilder;
use ureq::config::RedirectAuthHeaders;
use ureq::http::{HeaderMap, HeaderValue, header};
use ureq::tls::{RootCerts, TlsConfig};
use zeroize::Zeroizing;

use super::{Doing, Problem, branch};
use crate::folder;
use crate::record::{Package, Time};

pub(super) const PROJECT: &str = "sknowledge1/virtual_devices";
pub(super) const SIGN_IN: &str = "https://github.com/login/device";
pub(super) const CLIENT: &str = "Ov23li5QGweVRWtEisM4";
pub(super) const SCOPE: &str = "public_repo";
pub(super) const VERSION: &str = "2026-03-10";
pub(super) const AGENT: &str = "coldplate-collect";
const FORK_WAIT: Duration = Duration::from_secs(300);
const INLINE: usize = 100_000;
const TRIES: u32 = 3;

pub(super) struct Token(Zeroizing<String>);

impl fmt::Debug for Token {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Token")
    }
}

impl<'de> Deserialize<'de> for Token {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(Self(Zeroizing::new(String::deserialize(from)?)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Host {
    Web,
    Api,
}

pub(super) struct Call<'a> {
    pub host: Host,
    pub path: String,
    pub token: Option<&'a Token>,
    pub body: Option<Zeroizing<String>>,
    pub repeat: bool,
}

impl<'a> Call<'a> {
    fn get(path: String, token: Option<&'a Token>) -> Self {
        Self {
            host: Host::Api,
            path,
            token,
            body: None,
            repeat: true,
        }
    }

    fn post(path: String, token: &'a Token, body: &Value) -> Self {
        Self {
            body: Some(Zeroizing::new(body.to_string())),
            ..Self::get(path, Some(token))
        }
    }

    fn sign_in(path: &str, body: String, repeat: bool) -> Self {
        Self {
            host: Host::Web,
            path: path.into(),
            token: None,
            body: Some(Zeroizing::new(body)),
            repeat,
        }
    }

    fn creates(&self) -> bool {
        self.host == Host::Api && self.body.is_some()
    }
}

#[derive(Default)]
pub(super) struct Reply {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub left: Option<u64>,
    pub reset: Option<u64>,
    pub body: Zeroizing<Vec<u8>>,
}

impl Reply {
    fn read<T: DeserializeOwned>(&self) -> Result<T, Problem> {
        serde_json::from_slice(&self.body).map_err(|_| self.problem())
    }

    fn problem(&self) -> Problem {
        #[derive(Default, Deserialize)]
        struct Answer {
            #[serde(default)]
            message: String,
            #[serde(default)]
            errors: Vec<Value>,
        }
        if self.status == 401 {
            return Problem::SignedOut;
        }
        let answer: Answer = serde_json::from_slice(&self.body).unwrap_or_default();
        let mut message = answer.message;
        for error in &answer.errors {
            if let Some(text) = error["message"].as_str().or(error.as_str()) {
                message.push_str(", ");
                message.push_str(text);
            }
        }
        Problem::Answer(self.status, message.chars().take(300).collect())
    }

    fn wanted(self, statuses: &[u16]) -> Result<Self, Problem> {
        if statuses.contains(&self.status) {
            Ok(self)
        } else {
            Err(self.problem())
        }
    }

    fn limited(&self) -> bool {
        matches!(self.status, 403 | 429)
            && (self.status == 429
                || self.retry_after.is_some()
                || self.left == Some(0)
                || matches!(self.problem(), Problem::Answer(_, text)
                    if text.to_ascii_lowercase().contains("rate limit")))
    }

    fn pause(&self, tries: u32) -> u64 {
        if let Some(seconds) = self.retry_after {
            return seconds;
        }
        match (self.left, self.reset) {
            (Some(0), Some(reset)) => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default();
                reset.saturating_sub(now.as_secs()).max(1)
            }
            _ => 60 << tries,
        }
    }
}

pub(super) trait Net {
    fn send(&self, call: &Call) -> Result<Reply, Problem>;
}

pub(super) struct Web {
    agent: ureq::Agent,
    web: String,
    api: String,
}

impl Web {
    pub fn new() -> Self {
        Self::at("https://github.com", "https://api.github.com")
    }

    pub fn at(web: &str, api: &str) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .https_only(web.starts_with("https:"))
                .http_status_as_error(false)
                .redirect_auth_headers(RedirectAuthHeaders::SameHost)
                .timeout_global(Some(Duration::from_secs(300)))
                .timeout_connect(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(60)))
                .user_agent(AGENT)
                .tls_config(
                    TlsConfig::builder()
                        .root_certs(RootCerts::PlatformVerifier)
                        .build(),
                )
                .build()
                .into(),
            web: web.into(),
            api: api.into(),
        }
    }
}

fn dress<B>(mut request: RequestBuilder<B>, call: &Call) -> Result<RequestBuilder<B>, Problem> {
    request = match call.host {
        Host::Web => request.header(header::ACCEPT, "application/json"),
        Host::Api => request
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", VERSION),
    };
    if let Some(token) = call.token {
        let text = Zeroizing::new(format!("Bearer {}", *token.0));
        let mut value = HeaderValue::from_str(&text).map_err(|_| Problem::SignedOut)?;
        value.set_sensitive(true);
        request = request.header(header::AUTHORIZATION, value);
    }
    Ok(request)
}

impl Net for Web {
    fn send(&self, call: &Call) -> Result<Reply, Problem> {
        let (base, content) = match call.host {
            Host::Web => (&self.web, "application/x-www-form-urlencoded"),
            Host::Api => (&self.api, "application/json"),
        };
        let address = format!("{base}{}", call.path);
        let response = match &call.body {
            None => dress(self.agent.get(address), call)?.call(),
            Some(body) => dress(self.agent.post(address), call)?
                .header(header::CONTENT_TYPE, content)
                .send(body.as_str()),
        }
        .map_err(|error| lost(&error))?;
        let number =
            |headers: &HeaderMap, name: &str| headers.get(name)?.to_str().ok()?.parse().ok();
        let headers = response.headers();
        let mut reply = Reply {
            status: response.status().as_u16(),
            retry_after: number(headers, "retry-after"),
            left: number(headers, "x-ratelimit-remaining"),
            reset: number(headers, "x-ratelimit-reset"),
            ..Reply::default()
        };
        reply.body = Zeroizing::new(
            response
                .into_body()
                .into_with_config()
                .limit(50 << 20)
                .read_to_vec()
                .map_err(|error| lost(&error))?,
        );
        Ok(reply)
    }
}

fn lost(error: &ureq::Error) -> Problem {
    match error {
        ureq::Error::ConnectProxyFailed(_) | ureq::Error::InvalidProxyUrl => Problem::Proxy,
        ureq::Error::Rustls(_) | ureq::Error::Tls(_) | ureq::Error::Pem(_) => Problem::Certificate,
        ureq::Error::Io(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            Problem::Certificate
        }
        _ => Problem::Offline,
    }
}

pub(super) struct Code {
    pub user: String,
    pub address: String,
    pub minutes: u64,
    device: Token,
    every: u64,
    until: Duration,
}

#[derive(Deserialize)]
pub(super) struct Account {
    pub login: String,
    id: u64,
}

#[derive(Clone, Deserialize)]
pub(super) struct Project {
    #[serde(rename = "full_name")]
    pub name: String,
    #[serde(rename = "default_branch")]
    pub branch: String,
    #[serde(default)]
    fork: bool,
    source: Option<Box<Self>>,
}

impl Project {
    pub fn expected(name: String) -> Self {
        Self {
            name,
            branch: "main".into(),
            fork: false,
            source: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Taken {
    pub fixtures: BTreeSet<String>,
    pub setups: BTreeSet<String>,
    paths: BTreeSet<String>,
    next: u32,
}

impl Taken {
    fn new(paths: BTreeSet<String>) -> Self {
        let within = |folder, end| {
            paths
                .iter()
                .filter_map(|path| path.strip_prefix(folder)?.strip_suffix(end))
                .filter(|name| !name.contains('/'))
                .map(Into::into)
                .collect()
        };
        Self {
            fixtures: within("fixtures/", ""),
            setups: within("setups/", ".json"),
            paths,
            next: 2,
        }
    }

    pub fn unknown(package: &Package) -> Self {
        let paths = package.files.iter();
        let folders = paths.filter_map(|(path, _)| Some(path.rsplit_once('/')?.0.to_owned()));
        let plain = |folder: &String| folder != "setups" && !folder::has_date(folder);
        Self {
            next: folder::by_date(&folder::today()),
            ..Self::new(folders.filter(plain).collect())
        }
    }

    pub fn paths(self) -> Vec<String> {
        self.paths.into_iter().collect()
    }

    pub fn check(&self, package: &Package) -> Result<(), Problem> {
        for (path, _) in &package.files {
            if !allowed(path) {
                return Err(Problem::Path(path.clone()));
            }
            let (folder, name) = path.rsplit_once('/').unwrap_or_default();
            let later = matches!(name, "reactions.jsonl" | "pages.jsonl");
            let joins = folder == "setups" || later;
            let there = self.paths.contains(folder);
            if self.paths.contains(path) || (!joins && there) {
                return Err(Problem::Taken(path.clone()));
            }
            let device = format!("{folder}/device.json");
            if later && !there && !package.files.iter().any(|(path, _)| *path == device) {
                return Err(Problem::Path(path.clone()));
            }
        }
        Ok(())
    }

    fn setup(&self, text: &str) -> String {
        let setup: Value = serde_json::from_str(text).unwrap_or_default();
        let devices = setup["devices"].as_array().into_iter().flatten();
        let folders: Vec<_> = devices.filter_map(|one| one["folder"].as_str()).collect();
        let together = folders.join("+");
        let (mut name, mut number) = (together.clone(), 1);
        while self.setups.contains(&name) {
            number += 1;
            name = format!("{together}-{number}");
        }
        format!("setups/{name}.json")
    }

    pub fn renumber(&self, package: &Package) -> Package {
        let folders: BTreeSet<String> = package
            .files
            .iter()
            .filter_map(|(path, _)| {
                let folder = path.strip_prefix("fixtures/")?;
                Some(folder.strip_suffix("/device.json")?.into())
            })
            .collect();
        let mut used = &self.fixtures | &folders;
        let mut names = BTreeMap::new();
        for old in &folders & &self.fixtures {
            let first = Vec::from_iter(old.split('-').take(2)).join("-");
            let mut unit = self.next;
            while !used.insert(format!("{first}-{unit}")) {
                unit += 1;
            }
            names.insert(old, format!("{first}-{unit}"));
        }
        let part = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
        let swap = |text: &str| -> String {
            text.split_inclusive(|letter| !part(letter))
                .flat_map(|piece| {
                    let word = piece.trim_end_matches(|letter| !part(letter));
                    let end = &piece[word.len()..];
                    [names.get(word).map_or(word, String::as_str), end]
                })
                .collect()
        };
        let unit = |folder: &str| format!("\"unit\": {}", folder.split('-').nth(2).unwrap_or("1"));
        let mut body = swap(&package.body);
        let files = package.files.iter().map(|(path, content)| {
            let text = String::from_utf8_lossy(content);
            if path.starts_with("setups/") {
                let text = swap(&text);
                let new = self.setup(&text);
                body = body.replace(&swap(path), &new);
                return (new, text.into());
            }
            let renamed = path
                .strip_suffix("/device.json")
                .and_then(|folder| names.get_key_value(folder.strip_prefix("fixtures/")?));
            let content = match renamed {
                Some((old, new)) => text.replace(&unit(old), &unit(new)).into(),
                None => content.clone(),
            };
            (swap(path), content)
        });
        let files = files.collect();
        Package {
            title: package.title.clone(),
            body,
            branch: package.branch.clone(),
            files,
            names: package
                .names
                .iter()
                .map(|(folder, name)| (swap(folder), name.clone()))
                .collect(),
            changes: package.changes.clone(),
            blanks: package.blanks,
        }
    }
}

fn allowed(path: &str) -> bool {
    let plain = |part: &&str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
    };
    let parts: Vec<&str> = path.split('/').collect();
    parts.iter().all(plain)
        && match parts[..] {
            ["fixtures", _, _] => true,
            ["setups", name] => name.ends_with(".json"),
            _ => false,
        }
}

pub(super) fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn text_of(content: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(content).ok()?;
    let plain = |letter: char| letter == '\n' || letter == '\t' || !letter.is_control();
    (content.len() <= INLINE && text.chars().all(plain) && !text.starts_with('\u{feff}'))
        .then_some(text)
}

#[derive(Deserialize)]
struct Object {
    sha: String,
}

#[derive(Deserialize)]
struct Reference {
    object: Object,
}

#[derive(Deserialize)]
struct Page {
    html_url: String,
}

#[derive(Deserialize)]
struct Head {
    label: String,
    sha: String,
}

#[derive(Deserialize)]
struct Request {
    html_url: String,
    head: Head,
}

pub(super) struct Github<'a> {
    net: &'a dyn Net,
    time: &'a dyn Time,
    pace: Duration,
    stop: &'a AtomicBool,
    tell: &'a dyn Fn(Doing),
    last: Cell<Option<Duration>>,
}

impl<'a> Github<'a> {
    pub fn new(
        net: &'a dyn Net,
        time: &'a dyn Time,
        pace: Duration,
        stop: &'a AtomicBool,
        tell: &'a dyn Fn(Doing),
    ) -> Self {
        Self {
            net,
            time,
            pace,
            stop,
            tell,
            last: Cell::new(None),
        }
    }

    fn wait(&self, time: Duration) -> Result<(), Problem> {
        let end = self.time.now() + time;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(Problem::Stopped);
            }
            let left = end.saturating_sub(self.time.now());
            if left.is_zero() {
                return Ok(());
            }
            self.time.wait(left.min(Duration::from_millis(200)));
        }
    }

    fn call(&self, call: &Call) -> Result<Reply, Problem> {
        let mut tries = 0;
        loop {
            let next = self.last.get().filter(|_| call.creates());
            self.wait(next.map_or(Duration::ZERO, |last| {
                (last + self.pace).saturating_sub(self.time.now())
            }))?;
            let answer = self.net.send(call);
            if call.creates() {
                self.last.set(Some(self.time.now()));
            }
            let last = tries + 1 == TRIES;
            let seconds = match answer {
                Ok(reply) if reply.limited() => {
                    let seconds = reply.pause(tries);
                    if last || seconds > 300 {
                        return Err(Problem::Limited(seconds.div_ceil(60)));
                    }
                    (self.tell)(Doing::Break(seconds));
                    seconds
                }
                Ok(reply) if reply.status < 500 => return Ok(reply),
                Ok(_) if last || !call.repeat => return Err(Problem::Down),
                Err(problem) if last || !call.repeat || problem != Problem::Offline => {
                    return Err(problem);
                }
                Ok(_) | Err(_) => 2 << (2 * tries),
            };
            self.wait(Duration::from_secs(seconds))?;
            tries += 1;
        }
    }

    pub fn code(&self) -> Result<Code, Problem> {
        #[derive(Deserialize)]
        struct Answer {
            device_code: Token,
            user_code: String,
            verification_uri: String,
            expires_in: u64,
            interval: u64,
        }
        let body = format!("client_id={CLIENT}&scope={SCOPE}");
        let asked = self.time.now();
        let reply = self.call(&Call::sign_in("/login/device/code", body, true))?;
        if reply.status == 404 {
            return Err(Problem::Old);
        }
        let reply = reply.wanted(&[200])?;
        let answer: Answer = reply.read().map_err(|_| Problem::Old)?;
        Ok(Code {
            user: answer.user_code,
            address: if answer.verification_uri.starts_with("https://github.com/") {
                answer.verification_uri
            } else {
                SIGN_IN.into()
            },
            minutes: answer.expires_in / 60,
            device: answer.device_code,
            every: answer.interval.max(1),
            until: asked + Duration::from_secs(answer.expires_in),
        })
    }

    pub fn token(&self, code: &Code) -> Result<Token, Problem> {
        #[derive(Deserialize)]
        struct Answer {
            access_token: Option<Token>,
            #[serde(default)]
            scope: String,
            #[serde(default)]
            error: String,
            interval: Option<u64>,
        }
        let mut every = code.every;
        loop {
            self.wait(Duration::from_secs(every))?;
            if self.time.now() >= code.until {
                return Err(Problem::Expired);
            }
            let body = format!(
                "client_id={CLIENT}&device_code={}\
                 &grant_type=urn:ietf:params:oauth:grant-type:device_code",
                *code.device.0
            );
            let reply = match self.call(&Call::sign_in("/login/oauth/access_token", body, false)) {
                Err(Problem::Offline | Problem::Down) => {
                    every = (every + 5).min(30);
                    continue;
                }
                reply => reply?,
            };
            let answer: Answer = reply.read()?;
            if let Some(token) = answer.access_token {
                let write = answer
                    .scope
                    .split([',', ' '])
                    .any(|scope| scope == SCOPE || scope == "repo");
                return if write {
                    Ok(token)
                } else {
                    Err(Problem::Narrow)
                };
            }
            match answer.error.as_str() {
                "authorization_pending" => {}
                "slow_down" => every = answer.interval.unwrap_or(0).max(every + 5),
                "expired_token" | "incorrect_device_code" => return Err(Problem::Expired),
                "access_denied" => return Err(Problem::Declined),
                "unverified_user_email" => return Err(Problem::Unverified),
                "device_flow_disabled" | "incorrect_client_credentials" => {
                    return Err(Problem::Old);
                }
                other => return Err(Problem::Answer(reply.status, other.into())),
            }
        }
    }

    fn read<T: DeserializeOwned>(&self, path: String, token: Option<&Token>) -> Result<T, Problem> {
        self.call(&Call::get(path, token))?.wanted(&[200])?.read()
    }

    fn write<T: DeserializeOwned>(
        &self,
        path: String,
        token: &Token,
        body: &Value,
    ) -> Result<T, Problem> {
        self.call(&Call::post(path, token, body))?
            .wanted(&[200, 201, 202])?
            .read()
    }

    pub fn account(&self, token: &Token) -> Result<Account, Problem> {
        self.read("/user".into(), Some(token))
    }

    pub fn project(&self, token: Option<&Token>) -> Result<Project, Problem> {
        self.read(format!("/repos/{PROJECT}"), token)
    }

    fn paths(
        &self,
        project: &Project,
        at: &str,
        token: Option<&Token>,
    ) -> Result<BTreeSet<String>, Problem> {
        #[derive(Deserialize)]
        struct Entry {
            path: String,
        }
        #[derive(Deserialize)]
        struct Tree {
            tree: Vec<Entry>,
        }
        let path = format!(
            "/repos/{}/git/trees/{}?recursive=1",
            project.name,
            encode(at)
        );
        let tree: Tree = self.read(path, token)?;
        Ok(tree.tree.into_iter().map(|entry| entry.path).collect())
    }

    pub fn taken(&self, project: &Project, token: Option<&Token>) -> Result<Taken, Problem> {
        self.paths(project, &project.branch, token).map(Taken::new)
    }

    pub fn file(&self, path: &str) -> Result<Vec<u8>, Problem> {
        #[derive(Deserialize)]
        struct File {
            content: String,
        }
        let file: File = self.read(format!("/repos/{PROJECT}/contents/{}", encode(path)), None)?;
        STANDARD
            .decode(file.content.replace('\n', ""))
            .map_err(|_| Problem::Answer(200, path.into()))
    }

    fn request(
        &self,
        project: &Project,
        token: Option<&Token>,
        head: &str,
    ) -> Result<Option<Request>, Problem> {
        let path = format!(
            "/repos/{}/pulls?state=all&head={}",
            project.name,
            encode(head)
        );
        let requests: Vec<Request> = self.read(path, token)?;
        Ok(requests
            .into_iter()
            .find(|request| request.head.label.eq_ignore_ascii_case(head)))
    }

    pub fn request_of(
        &self,
        project: &Project,
        token: &Token,
        head: &str,
    ) -> Result<Option<String>, Problem> {
        let request = self.request(project, Some(token), head)?;
        Ok(request.map(|request| request.html_url))
    }

    pub fn request_with(
        &self,
        project: &Project,
        token: Option<&Token>,
        head: &str,
        package: &Package,
    ) -> Result<Option<String>, Problem> {
        let Some(request) = self.request(project, token, head)? else {
            return Ok(None);
        };
        let there = self.paths(project, &request.head.sha, token)?;
        let whole = package.files.iter().all(|(path, _)| there.contains(path));
        Ok(whole.then_some(request.html_url))
    }

    pub fn fork_of(&self, project: &Project, login: &str) -> Result<Project, Problem> {
        let name = project.name.rsplit('/').next().unwrap_or_default();
        match self.read::<Project>(format!("/repos/{login}/{name}"), None) {
            Ok(found)
                if found
                    .source
                    .as_ref()
                    .is_some_and(|source| source.name.eq_ignore_ascii_case(&project.name)) =>
            {
                return Ok(found);
            }
            Ok(_) | Err(Problem::Answer(404, _)) => {}
            Err(problem) => return Err(problem),
        }
        let forks: Vec<Project> =
            self.read(format!("/repos/{}/forks?per_page=100", project.name), None)?;
        forks
            .into_iter()
            .find(|fork| {
                fork.name
                    .split('/')
                    .next()
                    .is_some_and(|owner| owner.eq_ignore_ascii_case(login))
            })
            .ok_or(Problem::NoFork)
    }

    fn fork(
        &self,
        project: &Project,
        token: &Token,
        account: &Account,
    ) -> Result<Project, Problem> {
        (self.tell)(Doing::Copy);
        let own = |name: &str| {
            name.split('/')
                .next()
                .is_some_and(|owner| owner.eq_ignore_ascii_case(&account.login))
        };
        if own(&project.name) {
            return Ok(project.clone());
        }
        let path = format!("/repos/{}/forks", project.name);
        let fork: Project = self
            .write(path, token, &json!({"default_branch_only": true}))
            .map_err(|problem| match problem {
                Problem::Answer(403 | 404 | 422, message) => Problem::Account(message),
                other => other,
            })?;
        if fork.fork && own(&fork.name) {
            Ok(fork)
        } else {
            Err(Problem::Account(fork.name))
        }
    }

    fn head(&self, name: &str, branch: &str, token: &Token) -> Result<Option<String>, Problem> {
        let path = format!("/repos/{name}/git/ref/heads/{}", encode(branch));
        let reply = self.call(&Call::get(path, Some(token)))?;
        if matches!(reply.status, 404 | 409) {
            return Ok(None);
        }
        Ok(Some(reply.wanted(&[200])?.read::<Reference>()?.object.sha))
    }

    fn start(
        &self,
        project: &Project,
        fork: &Project,
        token: &Token,
        account: &Account,
    ) -> Result<String, Problem> {
        #[derive(Deserialize)]
        struct Compared {
            merge_base_commit: Object,
        }
        let end = self.time.now() + FORK_WAIT;
        let head = loop {
            if let Some(head) = self.head(&fork.name, &fork.branch, token)? {
                break head;
            }
            if self.time.now() >= end {
                return Err(Problem::Slow);
            }
            self.wait(Duration::from_secs(5))?;
        };
        let path = format!(
            "/repos/{}/compare/{}...{}:{}?per_page=1",
            project.name,
            encode(&project.branch),
            account.login,
            encode(&fork.branch)
        );
        match self.read::<Compared>(path, Some(token)) {
            Ok(compared) => Ok(compared.merge_base_commit.sha),
            Err(Problem::Answer(404, _)) => Ok(head),
            Err(problem) => Err(problem),
        }
    }

    pub fn send(
        &self,
        project: &Project,
        token: &Token,
        account: &Account,
        package: &Package,
    ) -> Result<String, Problem> {
        let branch = branch(package);
        let head = format!("{}:{branch}", account.login);
        let fork = self.fork(project, token, account)?;
        let start = self.start(project, &fork, token, account)?;
        if self.head(&fork.name, &branch, token)?.is_none() {
            self.push(&fork.name, &branch, &start, token, account, package)?;
        }
        (self.tell)(Doing::Request);
        let created = self
            .call(&Call {
                repeat: false,
                ..Call::post(
                    format!("/repos/{}/pulls", project.name),
                    token,
                    &json!({
                        "title": package.title,
                        "body": package.body,
                        "head": head,
                        "base": project.branch,
                        "maintainer_can_modify": true,
                    }),
                )
            })
            .and_then(|reply| reply.wanted(&[201])?.read::<Page>());
        match created {
            Ok(page) => Ok(page.html_url),
            Err(problem @ (Problem::Offline | Problem::Down | Problem::Answer(422, _))) => {
                self.request_of(project, token, &head)?.ok_or(problem)
            }
            Err(problem) => Err(problem),
        }
    }

    fn push(
        &self,
        fork: &str,
        branch: &str,
        start: &str,
        token: &Token,
        account: &Account,
        package: &Package,
    ) -> Result<(), Problem> {
        #[derive(Deserialize)]
        struct Commit {
            tree: Object,
        }
        let git = |what: &str| format!("/repos/{fork}/git/{what}");
        let base: Commit = self.read(git(&format!("commits/{start}")), Some(token))?;
        let mut blobs: BTreeMap<&[u8], String> = BTreeMap::new();
        let binary: BTreeSet<&[u8]> = package
            .files
            .iter()
            .map(|(_, content)| content.as_slice())
            .filter(|content| text_of(content).is_none())
            .collect();
        let of = binary.len();
        for (done, content) in binary.into_iter().enumerate() {
            (self.tell)(Doing::Files { done, of });
            let body = json!({"content": STANDARD.encode(content), "encoding": "base64"});
            let blob: Object = self.write(git("blobs"), token, &body)?;
            blobs.insert(content, blob.sha);
        }
        (self.tell)(Doing::Files { done: of, of });
        let entries: Vec<Value> = package
            .files
            .iter()
            .map(|(path, content)| {
                let mut entry = json!({"path": path, "mode": "100644", "type": "blob"});
                match blobs.get(content.as_slice()) {
                    Some(sha) => entry["sha"] = json!(sha),
                    None => entry["content"] = json!(text_of(content)),
                }
                entry
            })
            .collect();
        let tree: Object = self.write(
            git("trees"),
            token,
            &json!({"base_tree": base.tree.sha, "tree": entries}),
        )?;
        let person = json!({
            "name": account.login,
            "email": format!("{}+{}@users.noreply.github.com", account.id, account.login),
        });
        let commit: Object = self.write(
            git("commits"),
            token,
            &json!({
                "message": package.title,
                "tree": tree.sha,
                "parents": [start],
                "author": person,
                "committer": person,
            }),
        )?;
        let made = self.write::<Reference>(
            git("refs"),
            token,
            &json!({"ref": format!("refs/heads/{branch}"), "sha": commit.sha}),
        );
        match made {
            Err(problem @ Problem::Answer(422, _)) => {
                self.head(fork, branch, token)?.map(|_| ()).ok_or(problem)
            }
            made => made.map(|_| ()),
        }
    }
}
