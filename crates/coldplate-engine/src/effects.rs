use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read as _;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::tr;
use coldplate_ipc::{AccountKind, Action, Category, MailAccount, MqttAccount, Power};

pub use crate::mail::Mail;
pub use crate::mqtt::Message;
use crate::play::Clock;
use crate::sleep;
use crate::sounds;
use crate::threads;
use crate::{mail, mqtt};

const MOST_TESTS: usize = 32;

static TESTING: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    For(u32),
    Stays,
}

impl Shown {
    pub fn of(seconds: u32) -> Self {
        if seconds == 0 {
            Self::Stays
        } else {
            Self::For(seconds)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note<'a> {
    pub source: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub category: Category,
    pub marked: bool,
    pub shown: Shown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Unit(String),
    Journal(String),
    Command { action: String, command: String },
    Sound(String),
    Notification { source: String, title: String },
    Programs,
    Power(String, Power, String),
}

impl Failure {
    fn told_once(&self) -> Option<Self> {
        match self {
            Self::Notification { source, .. } => Some(Self::Notification {
                source: source.clone(),
                title: String::new(),
            }),
            Self::Command { .. } | Self::Sound(_) => Some(self.clone()),
            Self::Unit(_) | Self::Journal(_) | Self::Programs | Self::Power(..) => None,
        }
    }
}

const TOLD_AGAIN: Duration = Duration::from_secs(3600);

#[derive(Default)]
struct Failures {
    new: Vec<Failure>,
    told: Vec<(Failure, Instant)>,
}

impl Failures {
    fn ended(&mut self, failure: Failure, well: bool, now: Instant) {
        let Some(once) = failure.told_once() else {
            if !well {
                self.new.push(failure);
            }
            return;
        };
        let told = self.told.iter().position(|(known, _)| *known == once);
        match (well, told) {
            (true, Some(at)) => {
                self.told.swap_remove(at);
            }
            (true, None) => {}
            (false, Some(at)) if now.duration_since(self.told[at].1) < TOLD_AGAIN => {}
            (false, Some(at)) => {
                self.told[at].1 = now;
                self.new.push(failure);
            }
            (false, None) => {
                self.told.push((once, now));
                self.new.push(failure);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Errand {
    Action(AccountKind, String),
    Test(AccountKind, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub errand: Errand,
    pub result: Result<(), String>,
}

pub trait Doer {
    fn sound(&mut self, sound: &str);
    fn notify(&mut self, note: &Note);
    fn journal(&mut self, source: &str, text: &str, category: Category);
    fn start_unit(&mut self, unit: &str);
    fn command(&mut self, command: &str);
    fn command_of(&mut self, command: &str, _written: &str, _action: &str) {
        self.command(command);
    }
    fn power(&mut self, what: Power, action: &str);
    fn mail(&mut self, account: &MailAccount, mail: &Mail, errand: Errand);
    fn mqtt(&mut self, account: &MqttAccount, message: &Message, errand: Errand);
    fn delivered(&mut self) -> Vec<Delivery> {
        Vec::new()
    }
    fn processes(&mut self) -> HashSet<String>;
    fn clock(&self) -> Clock;
    fn failures(&mut self) -> Vec<Failure> {
        Vec::new()
    }
    fn tell_failures_again(&mut self, _action: &Action, _name: &str) {}
}

fn start_then(
    program: &str,
    arguments: &[&str],
    ended: impl FnOnce(bool) + Send + 'static,
) -> bool {
    let (give, child) = mpsc::sync_channel::<Child>(1);
    let waiting = threads::spawn("coldplate-wait", move || {
        if let Ok(mut child) = child.recv() {
            ended(child.wait().is_ok_and(|status| status.success()));
        }
    });
    if let Err(error) = waiting {
        eprintln!("cannot start {program}: {error}");
        return false;
    }
    let started = crate::notify::not_inherited(&mut Command::new(program))
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match started {
        Ok(child) => give.send(child).is_ok(),
        Err(_) => false,
    }
}

fn deliver(
    delivered: &Arc<Mutex<Vec<Delivery>>>,
    errand: Errand,
    send: impl FnOnce() -> Result<(), String> + Send + 'static,
) {
    let push = |delivered: &Mutex<Vec<Delivery>>, errand, result| {
        delivered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Delivery { errand, result });
    };
    let testing = if matches!(errand, Errand::Test(..)) {
        if TESTING.fetch_add(1, Ordering::Relaxed) >= MOST_TESTS {
            TESTING.fetch_sub(1, Ordering::Relaxed);
            eprintln!("cannot test an account: too many tests are running already");
            // i18n: why an account test was not run
            let problem = tr("too many account tests are running already");
            push(delivered, errand, Err(problem));
            return;
        }
        Some(Testing)
    } else {
        None
    };
    let sink = Arc::clone(delivered);
    let sending = threads::start("coldplate-delivery", errand, move |errand| {
        let _testing = testing;
        let result = send();
        push(&sink, errand, result);
    });
    if let Err((errand, error)) = sending {
        eprintln!("cannot send a message: {error}");
        push(delivered, errand, Err(threads::problem(&error)));
    }
}

struct Testing;

impl Drop for Testing {
    fn drop(&mut self) {
        TESTING.fetch_sub(1, Ordering::Relaxed);
    }
}

fn play_file(file: &Path, ended: impl FnOnce(bool) + Clone + Send + 'static) {
    let file = file.to_string_lossy();
    let started = ["pw-play", "paplay", "aplay"]
        .into_iter()
        .any(|player| start_then(player, &[&file], ended.clone()));
    if !started {
        ended(false);
    }
}

const JOURNAL_SOCKET: &str = "/run/systemd/journal/socket";

const JOURNAL_NAME: &str = "coldplate";

fn journal_entry(source: &str, text: &str, category: Category) -> Vec<u8> {
    let mut entry = Vec::new();
    let priority = category.priority().to_string();
    for (name, value) in [
        ("PRIORITY", priority.as_str()),
        ("SYSLOG_IDENTIFIER", JOURNAL_NAME),
        ("COLDPLATE_ACTION", source),
        ("MESSAGE", text),
    ] {
        entry.extend_from_slice(name.as_bytes());
        if value.contains('\n') {
            entry.push(b'\n');
            entry.extend_from_slice(&(value.len() as u64).to_le_bytes());
        } else {
            entry.push(b'=');
        }
        entry.extend_from_slice(value.as_bytes());
        entry.push(b'\n');
    }
    entry
}

fn logger_command(source: &str, text: &str, category: Category) -> Vec<String> {
    [
        "logger",
        "-t",
        JOURNAL_NAME,
        "-p",
        logger_level(category),
        "--",
        &format!("{source}: {text}"),
    ]
    .map(String::from)
    .to_vec()
}

fn logger_level(category: Category) -> &'static str {
    match category {
        Category::Information => "user.info",
        Category::Success => "user.notice",
        Category::Warning => "user.warning",
        Category::Error => "user.err",
    }
}

fn unit_command(unit: &str) -> [&str; 6] {
    ["systemctl", "--user", "start", "--no-block", "--", unit]
}

fn marker_svg(category: Category) -> String {
    const DISC: &str = "M12 1.5 a10.5 10.5 0 1 0 0 21 a10.5 10.5 0 1 0 0 -21 Z";
    let (ground, shape, sign, ink) = match category {
        Category::Information => (
            "#2b78d0",
            DISC,
            "M10.6 5.8 h2.8 v2.8 h-2.8 Z M10.6 10.4 h2.8 v7.8 h-2.8 Z",
            "#ffffff",
        ),
        Category::Success => (
            "#2a9a4c",
            DISC,
            "M6.4 12.4 l1.8 -1.8 l2.5 2.5 l5.1 -5.1 l1.8 1.8 l-6.9 6.9 Z",
            "#ffffff",
        ),
        Category::Warning => (
            "#e2a21a",
            "M12 1.8 L23 21.6 H1 Z",
            "M10.8 8.4 h2.4 v6.8 h-2.4 Z M10.8 16.6 h2.4 v2.4 h-2.4 Z",
            "#1d1d1d",
        ),
        Category::Error => (
            "#d0393b",
            DISC,
            "M7.3 9.1 l1.8 -1.8 l2.9 2.9 l2.9 -2.9 l1.8 1.8 l-2.9 2.9 l2.9 2.9 l-1.8 1.8 \
             l-2.9 -2.9 l-2.9 2.9 l-1.8 -1.8 l2.9 -2.9 Z",
            "#ffffff",
        ),
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"48\" height=\"48\" viewBox=\"0 0 24 24\">\
         <path fill=\"{ground}\" d=\"{shape}\"/><path fill=\"{ink}\" d=\"{sign}\"/></svg>\n"
    )
}

fn file_address(file: &Path) -> String {
    let mut address = String::from("file://");
    for byte in file.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(byte) {
            address.push(char::from(*byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

#[derive(Debug, Default)]
struct Due(Vec<(Instant, u32)>);

impl Due {
    fn set(&mut self, id: u32, at: Option<Instant>) {
        self.0.retain(|(_, other)| *other != id);
        if let Some(at) = at {
            self.0.push((at, id));
        }
    }

    fn take(&mut self, now: Instant) -> Vec<u32> {
        let (up, rest): (Vec<_>, Vec<_>) = self.0.iter().partition(|(at, _)| *at <= now);
        self.0 = rest;
        up.into_iter().map(|(_, id)| id).collect()
    }

    fn take_all(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.0)
            .into_iter()
            .map(|(_, id)| id)
            .collect()
    }

    fn next(&self) -> Option<Instant> {
        self.0.iter().map(|(at, _)| *at).min()
    }
}

#[derive(Default)]
struct OnScreen {
    due: Mutex<Due>,
    changed: Condvar,
    last: Mutex<HashMap<String, u32>>,
    markup: OnceLock<bool>,
}

fn notification_call(method: &str) -> Vec<String> {
    [
        "call",
        "--session",
        "--dest",
        "org.freedesktop.Notifications",
        "--object-path",
        "/org/freedesktop/Notifications",
        "--method",
        &format!("org.freedesktop.Notifications.{method}"),
    ]
    .map(String::from)
    .to_vec()
}

const DESKTOP_ENTRY: &str = "io.github.sknowledge1.Coldplate";

fn reads_markup() -> bool {
    Command::new("gdbus")
        .args(notification_call("GetCapabilities"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).contains("'body-markup'"))
}

fn plain_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn close_notification(id: u32) {
    let _ = Command::new("gdbus")
        .args(notification_call("CloseNotification"))
        .arg(id.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

impl OnScreen {
    fn take_away(&self) {
        let mut due = self.due.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            let now = Instant::now();
            let up = due.take(now);
            if !up.is_empty() {
                drop(due);
                up.into_iter().for_each(close_notification);
                due = self.due.lock().unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            due = match due.next() {
                Some(at) => {
                    self.changed
                        .wait_timeout(due, at - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .changed
                    .wait(due)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}

fn notification_id(answer: &str) -> Option<u32> {
    let digits = answer.split("uint32 ").nth(1)?;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    digits[..end].parse().ok()
}

const HOST_LIST_AGE: Duration = Duration::from_secs(3);

const LIST_WAIT: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct System {
    reaches_out: Option<bool>,
    programs: Option<(Instant, HashSet<String>)>,
    listing: Option<mpsc::Receiver<Option<HashSet<String>>>>,
    told_programs: bool,
    on_screen: Arc<OnScreen>,
    taking_away: bool,
    failed: Arc<Mutex<Failures>>,
    delivered: Arc<Mutex<Vec<Delivery>>>,
}

impl Drop for System {
    fn drop(&mut self) {
        let left = self
            .on_screen
            .due
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_all();
        left.into_iter().for_each(close_notification);
    }
}

const COMMAND_LINE_READ: u64 = 4096;

const KERNEL_NAME_CUT: usize = 15;

const HOST_NAMES: &str = "LC_ALL=C; set --; for p in /proc/[0-9]*; do \
     IFS= read -r c < \"$p/comm\" 2>/dev/null || continue; \
     printf '==> %s <==\\n%s\\n' \"$p/comm\" \"$c\"; \
     [ ${#c} -eq 15 ] && set -- \"$@\" \"$p/cmdline\"; \
     done; [ $# -eq 0 ] || head -v -c 4096 \"$@\" 2>/dev/null";

fn full_name(cut: &[u8], command_line: &[u8]) -> Option<String> {
    command_line
        .split(|&byte| byte == 0)
        .take(2)
        .filter_map(|argument| {
            argument
                .rsplit(|&byte| byte == b'/' || byte == b'\\')
                .next()
        })
        .find(|name| name.len() > cut.len() && name.starts_with(cut))
        .map(|name| String::from_utf8_lossy(name).into_owned())
}

fn host_names(listing: &[u8]) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut cut = HashMap::new();
    let Some(listing) = listing.strip_prefix(b"==> ") else {
        return names;
    };
    let mut rest = listing;
    while !rest.is_empty() {
        let end = rest
            .windows(5)
            .position(|window| window == b"\n==> ")
            .unwrap_or(rest.len());
        let (file, next) = rest.split_at(end);
        rest = next.get(5..).unwrap_or_default();
        let Some(split) = file.windows(5).position(|window| window == b" <==\n") else {
            continue;
        };
        let (path, content) = (&file[..split], &file[split + 5..]);
        let Some(slash) = path.iter().rposition(|&byte| byte == b'/') else {
            continue;
        };
        let process = &path[..slash];
        match &path[slash + 1..] {
            b"comm" => {
                let name = content.strip_suffix(b"\n").unwrap_or(content);
                if !name.is_empty() {
                    names.insert(String::from_utf8_lossy(name.trim_ascii_end()).into_owned());
                    cut.insert(process, name);
                }
            }
            b"cmdline" => {
                names.extend(cut.get(process).and_then(|name| full_name(name, content)));
            }
            _ => {}
        }
    }
    names
}

pub fn own_names() -> Option<HashSet<String>> {
    let entries = fs::read_dir("/proc").ok()?;
    let mut names = HashSet::new();
    for entry in entries.flatten().filter(|entry| {
        entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()))
    }) {
        let process = entry.path();
        let Ok(name) = fs::read(process.join("comm")) else {
            continue;
        };
        let name = name.strip_suffix(b"\n").unwrap_or(&name);
        names.insert(String::from_utf8_lossy(name.trim_ascii_end()).into_owned());
        if name.len() != KERNEL_NAME_CUT {
            continue;
        }
        let mut command_line = Vec::new();
        if fs::File::open(process.join("cmdline"))
            .and_then(|file| file.take(COMMAND_LINE_READ).read_to_end(&mut command_line))
            .is_ok()
        {
            names.extend(full_name(name, &command_line));
        }
    }
    Some(names)
}

fn outside_names() -> Option<HashSet<String>> {
    Command::new("flatpak-spawn")
        .args(["--host", "sh", "-c", HOST_NAMES])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|output| host_names(&output.stdout))
        .filter(|names| !names.is_empty())
}

impl System {
    fn reaches_out(&mut self) -> bool {
        *self.reaches_out.get_or_insert_with(|| {
            std::env::var_os("FLATPAK_ID").is_some()
                && !coldplate_ipc::sandbox::host_closed()
                && Command::new("flatpak-spawn")
                    .args(["--host", "true"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
        })
    }

    fn cache(part: &str) -> Option<PathBuf> {
        let folders = coldplate_ipc::folders::Folders::current()?;
        Some(folders.root.join("cache").join(part))
    }

    fn sound_file(name: &str) -> Option<PathBuf> {
        let name = sounds::current(name);
        let data = sounds::wav(name)?;
        let folder = Self::cache("sounds")?;
        let file = folder.join(format!("{name}.wav"));
        if fs::read(&file).ok().as_deref() != Some(data.as_slice()) {
            fs::create_dir_all(&folder).ok()?;
            fs::write(&file, data).ok()?;
        }
        Some(file)
    }

    fn marker_file(category: Category) -> Option<PathBuf> {
        let folder = Self::cache("icons")?;
        let name = format!("{category:?}").to_lowercase();
        let file = folder.join(format!("{name}.svg"));
        let svg = marker_svg(category);
        if fs::read_to_string(&file).ok().as_deref() != Some(svg.as_str()) {
            fs::create_dir_all(&folder).ok()?;
            fs::write(&file, svg).ok()?;
        }
        Some(file)
    }

    fn start_outside_then(
        &mut self,
        arguments: &[&str],
        ended: impl FnOnce(bool) + Send + 'static,
    ) -> bool {
        let Some((program, rest)) = arguments.split_first() else {
            return false;
        };
        if self.reaches_out() {
            let mut all = vec!["--host"];
            all.extend_from_slice(arguments);
            start_then("flatpak-spawn", &all, ended)
        } else {
            start_then(program, rest, ended)
        }
    }

    fn noter(&self, failure: Failure) -> impl FnOnce(bool) + Clone + Send + 'static {
        let failed = Arc::clone(&self.failed);
        move |well| {
            failed.lock().unwrap_or_else(PoisonError::into_inner).ended(
                failure,
                well,
                Instant::now(),
            );
        }
    }
}

impl Doer for System {
    fn sound(&mut self, sound: &str) {
        let name = sounds::current(sound);
        if name.is_empty() {
            return;
        }
        let file = if sounds::NAMES.contains(&name) {
            Self::sound_file(name)
        } else {
            Some(PathBuf::from(sound)).filter(|file| file.is_file())
        };
        let ended = self.noter(Failure::Sound(sound.to_string()));
        let Some(file) = file else {
            ended(false);
            return;
        };
        if let Some(event) = sounds::event(name) {
            let (tone, noted) = (file.clone(), ended.clone());
            let started = start_then("canberra-gtk-play", &["-i", event], move |played| {
                if played {
                    noted(true);
                } else {
                    play_file(&tone, noted);
                }
            });
            if started {
                return;
            }
        }
        play_file(&file, ended);
    }

    fn notify(&mut self, note: &Note) {
        let quoted =
            |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
        let (icon, urgency) = if note.marked {
            (
                Self::marker_file(note.category)
                    .map_or_else(String::new, |file| file_address(&file)),
                2,
            )
        } else {
            (
                "io.github.sknowledge1.Coldplate".to_string(),
                note.category.urgency(),
            )
        };
        let seconds = match note.shown {
            Shown::For(seconds) => Some(seconds),
            Shown::Stays => None,
        };
        let timeout = seconds.map_or(0, |seconds| i64::from(seconds) * 1000);
        let replaces = self
            .on_screen
            .last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(note.source)
            .copied()
            .unwrap_or(0);
        let title = note.title.to_string();
        let text = note.text.to_string();
        let fallback = [
            "--app-name=Coldplate".to_string(),
            format!(
                "--urgency={}",
                ["low", "normal", "critical"][usize::from(urgency)]
            ),
            format!("--icon={icon}"),
            format!("--expire-time={timeout}"),
            format!("--hint=string:desktop-entry:{DESKTOP_ENTRY}"),
            title.clone(),
            text.clone(),
        ];
        if seconds.is_some() && !self.taking_away {
            let on_screen = Arc::clone(&self.on_screen);
            self.taking_away = threads::spawn("coldplate-notifications", move || {
                on_screen.take_away();
            })
            .is_ok();
        }
        let on_screen = Arc::clone(&self.on_screen);
        let source = note.source.to_string();
        let ended = self.noter(Failure::Notification {
            source: source.clone(),
            title: title.clone(),
        });
        let shown = threads::start("coldplate-notification", ended, move |ended| {
            let body = if *on_screen.markup.get_or_init(reads_markup) {
                plain_markup(&text)
            } else {
                text
            };
            let mut notify = notification_call("Notify");
            notify.extend([
                "Coldplate".to_string(),
                replaces.to_string(),
                quoted(&icon),
                quoted(&title),
                quoted(&body),
                "[]".to_string(),
                format!(
                    "{{\"urgency\": <byte {urgency}>, \"desktop-entry\": <\"{DESKTOP_ENTRY}\">}}"
                ),
                timeout.to_string(),
            ]);
            let answer = Command::new("gdbus")
                .args(&notify)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output();
            match answer {
                Ok(answer) if answer.status.success() => {
                    if let Some(id) = notification_id(&String::from_utf8_lossy(&answer.stdout)) {
                        let at = seconds.map(|seconds| {
                            Instant::now() + Duration::from_secs(u64::from(seconds))
                        });
                        on_screen
                            .due
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .set(id, at);
                        on_screen.changed.notify_one();
                        on_screen
                            .last
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .insert(source, id);
                    }
                    ended(true);
                }
                _ => {
                    let sent = Command::new("notify-send")
                        .args(&fallback)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|status| status.success());
                    if !sent {
                        eprintln!("cannot show a notification: gdbus and notify-send failed");
                    }
                    ended(sent);
                }
            }
        });
        if let Err((ended, error)) = shown {
            eprintln!("cannot show a notification: {error}");
            ended(false);
        }
    }

    fn journal(&mut self, source: &str, text: &str, category: Category) {
        let sent = Path::new(JOURNAL_SOCKET).exists()
            && UnixDatagram::unbound()
                .and_then(|socket| {
                    socket.send_to(&journal_entry(source, text, category), JOURNAL_SOCKET)
                })
                .is_ok();
        if sent {
            return;
        }
        let command = logger_command(source, text, category);
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        let noted = self.noter(Failure::Journal(text.to_string()));
        if !self.start_outside_then(&words, noted) {
            self.noter(Failure::Journal(text.to_string()))(false);
        }
    }

    fn start_unit(&mut self, unit: &str) {
        if coldplate_ipc::sandbox::host_closed() {
            self.noter(Failure::Unit(unit.to_string()))(false);
            return;
        }
        let noted = self.noter(Failure::Unit(unit.to_string()));
        if !self.start_outside_then(&unit_command(unit), noted) {
            self.noter(Failure::Unit(unit.to_string()))(false);
        }
    }

    fn failures(&mut self) -> Vec<Failure> {
        let mut failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut failed.new)
    }

    fn tell_failures_again(&mut self, by_hand: &Action, name: &str) {
        self.failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .told
            .retain(|(failure, _)| match (failure, by_hand) {
                (Failure::Command { action, command }, Action::RunCommand { command: written }) => {
                    action != name || command != written
                }
                (
                    Failure::Notification { source, .. },
                    Action::Popup { .. } | Action::Notification { .. },
                ) => source != name,
                (
                    Failure::Sound(played),
                    Action::Sound { sound }
                    | Action::Popup { sound, .. }
                    | Action::Notification { sound, .. },
                ) => played != sound,
                _ => true,
            });
    }

    fn command(&mut self, command: &str) {
        self.command_of(command, command, "");
    }

    fn command_of(&mut self, command: &str, written: &str, action: &str) {
        let noted = self.noter(Failure::Command {
            action: action.to_string(),
            command: written.to_string(),
        });
        if !self.start_outside_then(&["sh", "-c", command], noted.clone()) {
            noted(false);
        }
    }

    fn power(&mut self, what: Power, action: &str) {
        let failed = Arc::clone(&self.failed);
        let action = action.to_string();
        let refused = move |problem: String| {
            failed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .new
                .push(Failure::Power(action, what, problem));
        };
        let asked = threads::start("coldplate-power", refused, move |refused| {
            if let Err(problem) = sleep::ask(what) {
                refused(problem);
            }
        });
        if let Err((refused, error)) = asked {
            refused(threads::problem(&error));
        }
    }

    fn mail(&mut self, account: &MailAccount, mail: &Mail, errand: Errand) {
        let (account, mail) = (account.clone(), mail.clone());
        deliver(&self.delivered, errand, move || mail::send(&account, &mail));
    }

    fn mqtt(&mut self, account: &MqttAccount, message: &Message, errand: Errand) {
        let (account, message) = (account.clone(), message.clone());
        deliver(&self.delivered, errand, move || {
            mqtt::publish(&account, &message)
        });
    }

    fn delivered(&mut self) -> Vec<Delivery> {
        std::mem::take(
            &mut *self
                .delivered
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    fn processes(&mut self) -> HashSet<String> {
        let outside = self.reaches_out();
        if !outside && coldplate_ipc::sandbox::host_closed() && !self.told_programs {
            self.told_programs = true;
            self.noter(Failure::Programs)(false);
        }
        let due = self
            .programs
            .as_ref()
            .is_none_or(|(asked, _)| asked.elapsed() >= HOST_LIST_AGE);
        let asking = due && self.listing.is_none();
        if asking {
            let (send, receive) = mpsc::channel();
            let started = threads::spawn("coldplate-programs", move || {
                let names = if outside {
                    outside_names()
                } else {
                    own_names()
                };
                send.send(names).ok();
            });
            if started.is_ok() {
                self.listing = Some(receive);
            }
        }
        if let Some(receive) = &self.listing {
            let wait = if asking { LIST_WAIT } else { Duration::ZERO };
            match receive.recv_timeout(wait) {
                Ok(names) => {
                    self.listing = None;
                    let names = names
                        .or_else(|| self.programs.take().map(|(_, names)| names))
                        .unwrap_or_default();
                    self.programs = Some((Instant::now(), names));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => self.listing = None,
            }
        }
        self.programs
            .as_ref()
            .map(|(_, names)| names.clone())
            .unwrap_or_default()
    }

    fn clock(&self) -> Clock {
        use chrono::{Datelike as _, Timelike as _};
        let now = chrono::Local::now();
        Clock {
            seconds: now.num_seconds_from_midnight(),
            weekday: now.weekday().num_days_from_monday() as u8,
        }
    }
}
