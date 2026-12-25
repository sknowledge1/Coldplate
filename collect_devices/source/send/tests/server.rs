use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Mutex, MutexGuard};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::super::github::{AGENT, SCOPE, SIGN_IN, VERSION};
use super::super::*;

pub(crate) const TOKEN: &str = "gho_made_up";
pub(crate) const DEVICE: &str = "device_made_up";
pub(crate) const HEAD: &str = "a000000000000000000000000000000000000000";
pub(crate) const BASE: &str = "b000000000000000000000000000000000000000";
pub(crate) const TREE: &str = "c000000000000000000000000000000000000000";
pub(crate) const FORK: &str = "/repos/helper/copy";
pub(crate) const UP: &str = "/repos/sknowledge1/virtual_devices";

#[derive(Default)]
pub(crate) struct Fake(Mutex<Duration>);

impl Time for Arc<Fake> {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }

    fn wait(&self, time: Duration) {
        *self.0.lock().unwrap() += time;
    }
}

thread_local! {
    static STAND_IN: RefCell<Option<(String, Arc<Fake>)>> = const { RefCell::new(None) };
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::send) fn open(address: &str) -> bool {
    OPENED.with_borrow_mut(|opened| opened.push(address.into()));
    true
}

pub(crate) fn opened() -> Vec<String> {
    OPENED.take()
}

pub(crate) fn stand_for_github(address: &str, time: &Arc<Fake>) {
    STAND_IN.set(Some((address.into(), time.clone())));
}

pub(in crate::send) fn stand_in() -> Kit {
    let (address, time) = STAND_IN
        .with_borrow(Clone::clone)
        .expect("no test reaches GitHub itself");
    Kit {
        net: Box::new(Web::at(&address, &address)),
        time: Box::new(time),
        pace: Duration::from_secs(1),
    }
}

pub(crate) struct Seen {
    pub at: Duration,
    pub method: String,
    pub path: String,
    pub signed: bool,
}

pub(crate) struct Fault {
    pub path: &'static str,
    pub status: u16,
    pub headers: &'static str,
    pub body: Value,
    pub lost: bool,
}

pub(crate) struct World {
    pub login: &'static str,
    pub seen: Vec<Seen>,
    pub polls: VecDeque<Value>,
    pub scope: &'static str,
    pub fork_after: usize,
    pub paths: Vec<&'static str>,
    pub files: Vec<(String, Vec<u8>)>,
    pub blobs: BTreeMap<String, Vec<u8>>,
    pub trees: BTreeMap<String, Vec<(String, Vec<u8>)>>,
    pub commits: BTreeMap<String, Value>,
    pub branches: BTreeMap<String, String>,
    pub pulls: Vec<Value>,
    pub faults: Vec<Fault>,
    pub made: u64,
}

pub(crate) struct Pretend {
    pub world: Arc<Mutex<World>>,
}

impl World {
    fn sha(&mut self) -> String {
        self.made += 1;
        format!("{:040x}", self.made)
    }

    fn answer(&mut self, method: &str, path: &str, signed: bool, body: &Value) -> (u16, Value) {
        let missing = (404, json!({"message": "Not Found", "status": "404"}));
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if path == "/login/device/code" {
            assert_eq!(body["client_id"], CLIENT);
            assert_eq!(body["scope"], SCOPE);
            return (
                200,
                json!({
                    "device_code": DEVICE, "user_code": "WDJB-MJHT",
                    "verification_uri": SIGN_IN, "expires_in": 900, "interval": 5,
                }),
            );
        }
        if path == "/login/oauth/access_token" {
            assert_eq!(body["client_id"], CLIENT);
            assert_eq!(body["device_code"], DEVICE);
            assert_eq!(
                body["grant_type"],
                "urn:ietf:params:oauth:grant-type:device_code"
            );
            let granted = json!({
                "access_token": TOKEN, "token_type": "bearer", "scope": self.scope,
                "expires_in": 28800, "refresh_token": "ghr_made_up",
            });
            return (200, self.polls.pop_front().unwrap_or(granted));
        }
        if method == "POST" && !signed {
            return (401, json!({"message": "Requires authentication"}));
        }
        let own = self.login != "helper";
        let fork = path.strip_prefix(if own { UP } else { FORK });
        match (method, path, fork) {
            ("GET", "/user", _) if signed => (200, json!({"login": self.login, "id": 4242})),
            ("GET", UP, _) => (
                200,
                json!({"full_name": "sknowledge1/virtual_devices", "default_branch": "main", "fork": false}),
            ),
            ("GET", _, _) if path.starts_with(&format!("{UP}/git/trees/")) => {
                assert_eq!(query, "recursive=1");
                let at = path.rsplit('/').next().unwrap();
                let paths: Vec<&str> = match self.commits.get(at) {
                    Some(commit) => self.trees[commit["tree"].as_str().unwrap()]
                        .iter()
                        .map(|(path, _)| path.as_str())
                        .collect(),
                    None => {
                        assert_eq!(at, "main");
                        self.paths.clone()
                    }
                };
                let tree: Vec<Value> = paths.iter().map(|p| json!({"path": p})).collect();
                (200, json!({"tree": tree, "truncated": false}))
            }
            ("GET", _, _) if path.starts_with(&format!("{UP}/contents/")) => {
                let name = &path[UP.len() + "/contents/".len()..];
                let file = self.files.iter().find(|file| file.0 == name);
                file.map_or(missing, |(_, data)| {
                    let text = STANDARD.encode(data);
                    let lines: Vec<_> = text.as_bytes().chunks(60).collect();
                    let text = String::from_utf8(lines.join(&b'\n')).unwrap();
                    (200, json!({"encoding": "base64", "content": text}))
                })
            }
            ("GET", "/repos/sknowledge1/virtual_devices/pulls", _) => (200, json!(self.pulls)),
            ("GET", "/repos/sknowledge1/virtual_devices/forks", _) => (
                200,
                json!([{"full_name": "helper/copy", "default_branch": "trunk", "fork": true}]),
            ),
            ("GET", "/repos/sknowledge1/virtual_devices/compare/main...helper:trunk", _) => (
                200,
                json!({"status": "diverged", "merge_base_commit": {"sha": BASE}}),
            ),
            ("GET", "/repos/sknowledge1/virtual_devices/compare/main...sknowledge1:main", _) => (
                200,
                json!({"status": "identical", "merge_base_commit": {"sha": BASE}}),
            ),
            ("POST", "/repos/sknowledge1/virtual_devices/forks", _) => {
                assert_eq!(body, &json!({"default_branch_only": true}));
                (
                    202,
                    json!({"full_name": "helper/copy", "default_branch": "trunk", "fork": true}),
                )
            }
            ("GET", _, Some("/git/ref/heads/trunk")) => {
                if self.fork_after > 0 {
                    self.fork_after -= 1;
                    return (409, json!({"message": "Git Repository is empty."}));
                }
                (200, json!({"object": {"sha": HEAD}}))
            }
            ("GET", _, Some(rest)) if rest.starts_with("/git/ref/heads/") => {
                let name = &rest["/git/ref/heads/".len()..];
                self.branches
                    .get(name)
                    .map_or(missing, |sha| (200, json!({"object": {"sha": sha}})))
            }
            ("GET", _, Some(rest)) if rest == format!("/git/commits/{BASE}") => {
                (200, json!({"sha": BASE, "tree": {"sha": TREE}}))
            }
            ("POST", _, Some("/git/blobs")) => {
                assert_eq!(body["encoding"], "base64");
                let content = STANDARD.decode(body["content"].as_str().unwrap()).unwrap();
                let sha = self.sha();
                self.blobs.insert(sha.clone(), content);
                (201, json!({"sha": sha}))
            }
            ("POST", _, Some("/git/trees")) => {
                assert_eq!(body["base_tree"], TREE);
                let mut files = Vec::new();
                for entry in body["tree"].as_array().unwrap() {
                    assert_eq!(
                        (&entry["mode"], &entry["type"]),
                        (&json!("100644"), &json!("blob"))
                    );
                    let content = match entry["sha"].as_str() {
                        Some(sha) => self.blobs[sha].clone(),
                        None => entry["content"].as_str().unwrap().as_bytes().to_vec(),
                    };
                    files.push((entry["path"].as_str().unwrap().to_owned(), content));
                }
                let sha = self.sha();
                self.trees.insert(sha.clone(), files);
                (201, json!({"sha": sha, "tree": [], "truncated": false}))
            }
            ("POST", _, Some("/git/commits")) => {
                assert!(self.trees.contains_key(body["tree"].as_str().unwrap()));
                let sha = self.sha();
                self.commits.insert(sha.clone(), body.clone());
                (201, json!({"sha": sha}))
            }
            ("POST", _, Some("/git/refs")) => {
                let sha = body["sha"].as_str().unwrap();
                assert!(self.commits.contains_key(sha));
                let name = body["ref"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("refs/heads/")
                    .unwrap();
                let name = encode(name);
                if self.branches.contains_key(&name) {
                    return (422, json!({"message": "Reference already exists"}));
                }
                self.branches.insert(name, sha.into());
                (201, json!({"ref": body["ref"], "object": {"sha": sha}}))
            }
            ("POST", "/repos/sknowledge1/virtual_devices/pulls", _) => {
                let head = body["head"].as_str().unwrap();
                let name = encode(
                    head.strip_prefix(self.login)
                        .unwrap()
                        .strip_prefix(':')
                        .unwrap(),
                );
                assert!(self.branches.contains_key(&name));
                if self.pulls.iter().any(|pull| pull["head"]["label"] == head) {
                    return (
                        422,
                        json!({"message": "Validation Failed", "errors": [{
                            "message": format!("A pull request already exists for {head}."),
                        }]}),
                    );
                }
                let address = format!(
                    "https://github.com/sknowledge1/virtual_devices/pull/{}",
                    20 + self.pulls.len()
                );
                let mut pull = body.clone();
                pull["html_url"] = json!(address);
                pull["head"] = json!({"label": head, "sha": self.branches[&name]});
                self.pulls.push(pull.clone());
                (201, pull)
            }
            _ => missing,
        }
    }

    pub fn asked(&self, path: &str) -> usize {
        self.seen.iter().filter(|seen| seen.path == path).count()
    }

    pub fn written(&self) -> Vec<&Seen> {
        self.seen
            .iter()
            .filter(|seen| seen.method == "POST" && seen.path.starts_with("/repos"))
            .collect()
    }
}

fn form(text: &str) -> Value {
    text.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.to_owned(), json!(value)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn serve(stream: &TcpStream, world: &Mutex<World>, time: &Arc<Fake>) -> Option<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let (method, path) = (words.next()?.to_owned(), words.next()?.to_owned());
    let mut headers = BTreeMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim().split_once(": ") else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.to_owned());
    }
    let mut body = vec![
        0;
        headers
            .get("content-length")
            .map_or(0, |n| n.parse().unwrap())
    ];
    reader.read_exact(&mut body).ok()?;
    let text = String::from_utf8(body).unwrap();

    assert_eq!(headers["user-agent"], AGENT);
    let api = !path.starts_with("/login");
    let kind = headers.get("content-type").map(String::as_str);
    let body = if api {
        assert_eq!(headers["accept"], "application/vnd.github+json");
        assert_eq!(headers["x-github-api-version"], VERSION);
        assert_eq!(kind, (method == "POST").then_some("application/json"));
        serde_json::from_str(&text).unwrap_or_default()
    } else {
        assert_eq!(headers["accept"], "application/json");
        assert_eq!(kind, Some("application/x-www-form-urlencoded"));
        assert!(!headers.contains_key("authorization"));
        form(&text)
    };
    let signed = headers.get("authorization").map(String::as_str);
    assert!(signed.is_none() || signed == Some(&format!("Bearer {TOKEN}")));

    let mut world = world.lock().unwrap();
    world.seen.push(Seen {
        at: time.now(),
        method: method.clone(),
        path: path.split('?').next()?.to_owned(),
        signed: signed.is_some(),
    });
    let fault = world
        .faults
        .iter()
        .position(|fault| path.ends_with(fault.path) && method == "POST")
        .map(|index| world.faults.remove(index));
    let (status, extra, body) = match fault {
        Some(fault) if !fault.lost => (fault.status, fault.headers, fault.body),
        fault => {
            let (status, body) = world.answer(&method, &path, signed.is_some(), &body);
            if fault.is_some() {
                return None;
            }
            (status, "", body)
        }
    };
    let body = body.to_string();
    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}\
         Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .ok()
}

impl Pretend {
    pub fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let time = Arc::new(Fake::default());
        let world = Arc::new(Mutex::new(World {
            login: "helper",
            seen: vec![],
            polls: VecDeque::new(),
            scope: SCOPE,
            fork_after: 0,
            paths: vec![
                "fixtures",
                "fixtures/octo-1020",
                "fixtures/octo-1020/device.json",
            ],
            files: vec![],
            blobs: BTreeMap::new(),
            trees: BTreeMap::new(),
            commits: BTreeMap::new(),
            branches: BTreeMap::new(),
            pulls: vec![],
            faults: vec![],
            made: 0,
        }));
        let (shared, clock) = (world.clone(), time.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                serve(&stream, &shared, &clock);
                let _ = stream.shutdown(Shutdown::Both);
            }
        });
        stand_for_github(&address, &time);
        Self { world }
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    pub fn send(&self, package: &Package) -> Sending {
        Sending::start(package, None, false)
    }

    pub fn uploaded(&self, package: &Package, number: u8) {
        let mut world = self.world();
        let (tree, commit) = (world.sha(), world.sha());
        world.trees.insert(tree.clone(), package.files.clone());
        world.commits.insert(commit.clone(), json!({"tree": tree}));
        world.pulls.push(json!({
            "html_url": format!("https://github.com/sknowledge1/virtual_devices/pull/{number}"),
            "head": {"label": "helper:trunk", "sha": commit},
        }));
    }

    pub fn fail(&self, path: &'static str, status: u16, headers: &'static str, body: Value) {
        self.world().faults.push(Fault {
            path,
            status,
            headers,
            body,
            lost: false,
        });
    }

    pub fn lose(&self, path: &'static str) {
        self.world().faults.push(Fault {
            path,
            status: 0,
            headers: "",
            body: Value::Null,
            lost: true,
        });
    }
}
