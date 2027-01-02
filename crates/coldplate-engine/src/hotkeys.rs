use futures_lite::StreamExt as _;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Deed, Hotkey, hex};
use zbus::block_on;
use zbus::{Connection, MessageStream};
use zbus::{MatchRule, message};
use zbus::{ObjectPath, OwnedVariant, Variant};

use crate::threads;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
const REQUEST: &str = "org.freedesktop.portal.Request";
const APP_ID: &str = "io.github.sknowledge1.Coldplate";
const PATIENCE: Duration = Duration::from_secs(5);
const FIRST_RETRY: Duration = Duration::from_secs(10);
const LONGEST_RETRY: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Bound(bool),
    Pressed(String),
    Note(String),
}

type Results = HashMap<String, OwnedVariant>;

enum Message {
    Stop,
    Disconnected,
    Want {
        hotkeys: Vec<Hotkey>,
        ask: bool,
    },
    Response {
        path: String,
        code: u32,
        results: Results,
    },
    Activated {
        id: String,
    },
}

pub fn ids(hotkeys: &[Hotkey]) -> Vec<String> {
    let mut seen: HashMap<u8, u32> = HashMap::new();
    hotkeys
        .iter()
        .enumerate()
        .map(|(position, hotkey)| {
            if !hotkey.id.is_empty() {
                return hotkey.id.clone();
            }
            let loads = hotkey.actions.iter().find_map(|deed| match deed {
                Deed::GlobalProfile { profile } => Some(*profile),
                _ => None,
            });
            let Some(profile) = loads else {
                return format!("hotkey-{}", position + 1);
            };
            let count = seen.entry(profile).or_insert(0);
            *count += 1;
            if *count == 1 {
                format!("profile-{profile}")
            } else {
                format!("profile-{profile}-{count}")
            }
        })
        .collect()
}

pub(crate) fn answering(hotkeys: &[Hotkey], text: &str) -> Option<usize> {
    ids(hotkeys)
        .iter()
        .position(|id| id == text)
        .or_else(|| hotkeys.iter().position(|hotkey| hotkey.name == text))
}

fn new_id(taken: &mut HashSet<String>) -> String {
    loop {
        let id = format!("hotkey-{:016x}", crate::net::random_number());
        if taken.insert(id.clone()) {
            return id;
        }
    }
}

pub fn pin_ids(hotkeys: &mut [Hotkey]) {
    let known = ids(hotkeys);
    let mut taken: HashSet<_> = known.iter().cloned().collect();
    let mut seen = HashSet::new();
    for (index, (hotkey, id)) in hotkeys.iter_mut().zip(known).enumerate() {
        if seen.insert(id.clone()) {
            hotkey.id = id;
            continue;
        }
        let key = format!("{index}:{id}:{}:{}", hotkey.keys, hotkey.name);
        let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, key.as_bytes());
        let repaired = format!("recovered-{}", hex::encode(&hash.as_ref()[..8]));
        hotkey.id = if taken.insert(repaired.clone()) {
            repaired
        } else {
            new_id(&mut taken)
        };
    }
}

pub fn renew_ids(hotkeys: &mut [Hotkey], before: &[Hotkey]) {
    let mut saved: HashMap<_, _> = before.iter().map(|hotkey| (&hotkey.id, hotkey)).collect();
    let mut taken = before
        .iter()
        .chain(hotkeys.iter())
        .map(|hotkey| hotkey.id.clone())
        .collect();
    for hotkey in hotkeys {
        let unchanged = saved
            .remove(&hotkey.id)
            .is_some_and(|old| !old.id.is_empty() && old.parts() == hotkey.parts());
        if !unchanged {
            hotkey.id = new_id(&mut taken);
        }
    }
}

pub fn trigger(keys: &str) -> String {
    let parts: Vec<&str> = keys
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let Some((key, modifiers)) = parts.split_last() else {
        return String::new();
    };
    let mut written: Vec<String> = modifiers
        .iter()
        .map(|modifier| match modifier.to_uppercase().as_str() {
            "CTRL" | "CONTROL" | "STRG" => "CTRL".to_string(),
            "SUPER" | "META" | "WIN" | "LOGO" => "LOGO".to_string(),
            other => other.to_string(),
        })
        .collect();
    let mut letters = key.chars();
    written.push(match (letters.next(), letters.next()) {
        (Some(letter), None) if letter.is_alphabetic() => letter.to_lowercase().to_string(),
        _ if key.len() <= 3 && key.to_uppercase().starts_with('F') => key.to_uppercase(),
        _ => match key.to_uppercase().as_str() {
            "SPACE" => "space",
            "TAB" => "Tab",
            "ENTER" | "RETURN" => "Return",
            "ESC" | "ESCAPE" => "Escape",
            "BACKSPACE" => "BackSpace",
            "INSERT" => "Insert",
            "DELETE" => "Delete",
            "HOME" => "Home",
            "END" => "End",
            "PAGEUP" => "Page_Up",
            "PAGEDOWN" => "Page_Down",
            "LEFT" => "Left",
            "RIGHT" => "Right",
            "UP" => "Up",
            "DOWN" => "Down",
            "PAUSE" => "Pause",
            "PRINT" => "Print",
            "KP_MULTIPLY" => "KP_Multiply",
            "KP_ADD" => "KP_Add",
            "KP_SEPARATOR" => "KP_Separator",
            "KP_SUBTRACT" => "KP_Subtract",
            "KP_DECIMAL" => "KP_Decimal",
            "KP_DIVIDE" => "KP_Divide",
            _ => key,
        }
        .to_string(),
    });
    written.join("+")
}

fn request_path(unique_name: &str, token: &str) -> String {
    format!(
        "/org/freedesktop/portal/desktop/request/{}/{token}",
        unique_name.trim_start_matches(':').replace('.', "_")
    )
}

fn shortcuts_in(results: &Results) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let Some(Variant::Array(shortcuts)) = results.get("shortcuts").map(|value| &**value) else {
        return found;
    };
    for shortcut in shortcuts.inner() {
        let Variant::Structure(shortcut) = shortcut else {
            continue;
        };
        let [Variant::Str(id), Variant::Dict(details)] = shortcut.fields() else {
            continue;
        };
        let keys = details
            .iter()
            .find_map(|(key, value)| {
                let Variant::Str(key) = key else {
                    return None;
                };
                if key.as_str() != "trigger_description" {
                    return None;
                }
                match value {
                    Variant::Variant(inner) => match &**inner {
                        Variant::Str(text) => Some(text.to_string()),
                        _ => None,
                    },
                    Variant::Str(text) => Some(text.to_string()),
                    _ => None,
                }
            })
            .unwrap_or_default();
        found.insert(id.to_string(), keys);
    }
    found
}

pub struct Keys {
    sender: Sender<Message>,
}

impl Drop for Keys {
    fn drop(&mut self) {
        let _ = self.sender.send(Message::Stop);
    }
}

impl Keys {
    pub fn start(report: impl Fn(Report) + Send + 'static) -> Self {
        let (sender, inbox) = mpsc::channel();
        let own = sender.clone();
        let started = threads::start("coldplate-hotkeys", report, move |report| {
            Worker {
                inbox,
                own,
                later: VecDeque::new(),
                report: Box::new(report),
                connection: None,
                session: None,
                wanted: Vec::new(),
                binding: None,
                requests: 0,
                again: None,
                wait: FIRST_RETRY,
                told: None,
            }
            .run();
        });
        if let Err((report, error)) = started {
            eprintln!("cannot follow hotkeys: {error}");
            // i18n: a line of the event log; {0} says what went wrong
            report(Report::Note(trf(
                "The desktop cannot be asked for hotkeys: {0}",
                &[&threads::problem(&error)],
            )));
        }
        Self { sender }
    }

    pub fn want(&self, hotkeys: Vec<Hotkey>, ask: bool) {
        let _ = self.sender.send(Message::Want { hotkeys, ask });
    }
}

struct Worker {
    inbox: Receiver<Message>,
    own: Sender<Message>,
    later: VecDeque<Message>,
    report: Box<dyn Fn(Report) + Send>,
    connection: Option<Connection>,
    session: Option<String>,
    wanted: Vec<(String, String)>,
    binding: Option<String>,
    requests: u32,
    again: Option<(Instant, Vec<Hotkey>)>,
    wait: Duration,
    told: Option<String>,
}

impl Worker {
    fn run(mut self) {
        let mut current = Vec::new();
        loop {
            let message = match self.later.pop_front() {
                Some(message) => message,
                None => match self.next() {
                    Some(message) => message,
                    None => return,
                },
            };
            match message {
                Message::Stop => {
                    if let Some(connection) = self.connection.take() {
                        let _ = block_on(connection.close());
                    }
                    return;
                }
                Message::Disconnected => {
                    self.connection = None;
                    self.session = None;
                    self.binding = None;
                    (self.report)(Report::Bound(false));
                    if !current.is_empty() {
                        self.again = Some((Instant::now() + FIRST_RETRY, current.clone()));
                    }
                }
                Message::Want { hotkeys, ask } => {
                    current.clone_from(&hotkeys);
                    self.wait = FIRST_RETRY;
                    self.told = None;
                    self.ask(hotkeys, ask);
                }
                Message::Response {
                    path,
                    code,
                    results,
                } => {
                    if self.binding.as_deref() == Some(path.as_str()) {
                        self.binding = None;
                        self.bind_answered(code, &results);
                    }
                }
                Message::Activated { id } => {
                    if self.wanted.iter().any(|(known, _)| *known == id) {
                        (self.report)(Report::Pressed(id));
                    }
                }
            }
        }
    }

    fn next(&mut self) -> Option<Message> {
        loop {
            let Some((due, _)) = &self.again else {
                return self.inbox.recv().ok();
            };
            let left = due.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left) {
                Ok(message) => return Some(message),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some((_, hotkeys)) = self.again.take() {
                        self.ask(hotkeys, false);
                    }
                    if !self.later.is_empty() {
                        return self.later.pop_front();
                    }
                }
            }
        }
    }

    fn ask(&mut self, hotkeys: Vec<Hotkey>, ask: bool) {
        self.again = None;
        let Err(problem) = self.want(&hotkeys, ask) else {
            self.wait = FIRST_RETRY;
            self.told = None;
            return;
        };
        self.forget_session();
        if self.told.as_ref() != Some(&problem) {
            // i18n: a line of the event log; {0} says what went wrong
            (self.report)(Report::Note(trf(
                "The desktop cannot be asked for hotkeys: {0}",
                &[&problem],
            )));
            self.told = Some(problem);
        }
        (self.report)(Report::Bound(false));
        self.again = Some((Instant::now() + self.wait, hotkeys));
        self.wait = (self.wait * 2).min(LONGEST_RETRY);
    }

    fn forget_session(&mut self) {
        self.binding = None;
        let Some(session) = self.session.take() else {
            return;
        };
        if let (Some(connection), Ok(path)) =
            (&self.connection, ObjectPath::try_from(session.as_str()))
        {
            let _ = block_on(connection.call_method(
                Some(PORTAL),
                path,
                Some("org.freedesktop.portal.Session"),
                "Close",
                &(),
            ));
        }
    }

    fn connect(&mut self) -> Result<Connection, String> {
        if let Some(connection) = &self.connection {
            return Ok(connection.clone());
        }
        let connection = block_on(
            zbus::connection::Builder::session()
                .method_timeout(PATIENCE)
                .build(),
        )
        .map_err(|error| error.to_string())?;
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .path_namespace(PORTAL_PATH)
            .build()
            .map_err(|error| error.to_string())?;
        let mut signals = block_on(MessageStream::for_match_rule(
            rule,
            &connection,
            std::num::NonZeroUsize::new(64),
        ))
        .map_err(|error| error.to_string())?;
        let own = self.own.clone();
        threads::spawn("coldplate-portal", move || {
            while let Some(Ok(signal)) = block_on(signals.next()) {
                let header = signal.header();
                let (Some(interface), Some(member)) = (header.interface(), header.member()) else {
                    continue;
                };
                let message = match (interface.as_str(), member.as_str()) {
                    (REQUEST, "Response") => signal
                        .body()
                        .deserialize::<(u32, Results)>()
                        .ok()
                        .zip(header.path())
                        .map(|((code, results), path)| Message::Response {
                            path: path.to_string(),
                            code,
                            results,
                        }),
                    (SHORTCUTS, "Activated") => signal
                        .body()
                        .deserialize::<(ObjectPath<'_>, String, u64, Results)>()
                        .ok()
                        .map(|(_, id, _, _)| Message::Activated { id }),
                    _ => None,
                };
                if let Some(message) = message
                    && own.send(message).is_err()
                {
                    return;
                }
            }
            let _ = own.send(Message::Disconnected);
        })
        .map_err(|error| threads::problem(&error))?;
        let nothing: HashMap<&str, Variant<'_>> = HashMap::new();
        let _ = block_on(connection.call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some("org.freedesktop.host.portal.Registry"),
            "Register",
            &(APP_ID, nothing),
        ));
        self.connection = Some(connection.clone());
        Ok(connection)
    }

    fn token(&mut self) -> String {
        self.requests += 1;
        format!("coldplate{}", self.requests)
    }

    fn answer_at(connection: &Connection, token: &str) -> String {
        let name = connection
            .unique_name()
            .map_or_else(String::new, ToString::to_string);
        request_path(&name, token)
    }

    fn answer(&mut self, path: &str) -> Result<(u32, Results), String> {
        let until = Instant::now() + PATIENCE;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left) {
                Ok(Message::Response {
                    path: answered,
                    code,
                    results,
                }) if answered == path => return Ok((code, results)),
                Ok(end @ (Message::Stop | Message::Disconnected)) => {
                    self.later.push_back(end);
                    return Err(tr("the desktop did not answer"));
                }
                Ok(other) => self.later.push_back(other),
                Err(RecvTimeoutError::Timeout) => {
                    // i18n: after "The desktop cannot be asked for hotkeys:"
                    return Err(tr("the desktop did not answer"));
                }
                Err(RecvTimeoutError::Disconnected) => {
                    // i18n: after "The desktop cannot be asked for hotkeys:"
                    return Err(tr("the service is stopping"));
                }
            }
        }
    }

    fn session(&mut self, connection: &Connection) -> Result<String, String> {
        if let Some(session) = &self.session {
            return Ok(session.clone());
        }
        let token = self.token();
        let options: HashMap<&str, Variant<'_>> = HashMap::from([
            ("handle_token", Variant::from(token.as_str())),
            ("session_handle_token", Variant::from("coldplate")),
        ]);
        let path = Self::answer_at(connection, &token);
        block_on(connection.call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(SHORTCUTS),
            "CreateSession",
            &(options,),
        ))
        .map_err(|error| error.to_string())?;
        let (code, results) = self.answer(&path)?;
        if code != 0 {
            // i18n: after "The desktop cannot be asked for hotkeys:"
            return Err(tr("the desktop refused to keep hotkeys for Coldplate"));
        }
        let session = match results.get("session_handle").map(|value| &**value) {
            Some(Variant::Str(session)) => session.to_string(),
            Some(Variant::ObjectPath(session)) => session.to_string(),
            _ => {
                // i18n: after "The desktop cannot be asked for hotkeys:"
                return Err(tr("the desktop did not say where it keeps the hotkeys"));
            }
        };
        self.session = Some(session.clone());
        Ok(session)
    }

    fn want(&mut self, hotkeys: &[Hotkey], ask: bool) -> Result<(), String> {
        self.wanted = ids(hotkeys)
            .into_iter()
            .zip(hotkeys)
            .map(|(id, hotkey)| (id, hotkey.name.trim().to_string()))
            .collect();
        if hotkeys.is_empty() {
            (self.report)(Report::Bound(false));
            return Ok(());
        }
        let connection = self.connect()?;
        let session = self.session(&connection)?;
        let session_path =
            ObjectPath::try_from(session.as_str()).map_err(|error| error.to_string())?;

        if !ask {
            let token = self.token();
            let options: HashMap<&str, Variant<'_>> =
                HashMap::from([("handle_token", Variant::from(token.as_str()))]);
            let path = Self::answer_at(&connection, &token);
            block_on(connection.call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(SHORTCUTS),
                "ListShortcuts",
                &(&session_path, options),
            ))
            .map_err(|error| error.to_string())?;
            let (code, results) = self.answer(&path)?;
            let known = if code == 0 {
                shortcuts_in(&results)
            } else {
                HashMap::new()
            };
            let all_taken = self
                .wanted
                .iter()
                .all(|(id, _)| known.get(id).is_some_and(|keys| !keys.is_empty()));
            (self.report)(Report::Bound(all_taken));
            return Ok(());
        }

        let described: Vec<(String, String, String)> = self
            .wanted
            .iter()
            .zip(hotkeys)
            .map(|((id, name), hotkey)| {
                let description = if name.is_empty() {
                    id.clone()
                } else {
                    name.clone()
                };
                (id.clone(), description, trigger(&hotkey.keys))
            })
            .collect();
        let shortcuts: Vec<(&str, HashMap<&str, Variant<'_>>)> = described
            .iter()
            .map(|(id, description, keys)| {
                let mut details =
                    HashMap::from([("description", Variant::from(description.as_str()))]);
                if !keys.is_empty() {
                    details.insert("preferred_trigger", Variant::from(keys.as_str()));
                }
                (id.as_str(), details)
            })
            .collect();
        let token = self.token();
        let options: HashMap<&str, Variant<'_>> =
            HashMap::from([("handle_token", Variant::from(token.as_str()))]);
        let path = Self::answer_at(&connection, &token);
        block_on(connection.call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(SHORTCUTS),
            "BindShortcuts",
            &(&session_path, shortcuts, "", options),
        ))
        .map_err(|error| error.to_string())?;
        self.binding = Some(path);
        (self.report)(Report::Bound(false));
        Ok(())
    }

    fn bind_answered(&mut self, code: u32, results: &Results) {
        if code != 0 {
            // i18n: a line of the event log
            (self.report)(Report::Note(tr(
                "The desktop did not take the hotkeys: the request was turned down",
            )));
            (self.report)(Report::Bound(false));
            return;
        }
        let taken = shortcuts_in(results);
        let mut keys: Vec<String> = self
            .wanted
            .iter()
            .filter_map(|(id, name)| {
                let keys = taken.get(id).filter(|keys| !keys.is_empty())?;
                // i18n: {0} is a combination of keys, {1} the name of the hotkey it is for
                Some(trf("{0} for {1}", &[keys, &format!("{name:?}")]))
            })
            .collect();
        keys.sort();
        let all_taken = !self.wanted.is_empty() && keys.len() == self.wanted.len();
        if !keys.is_empty() {
            // i18n: a line of the event log; {0} lists the keys and what each is for
            (self.report)(Report::Note(trf(
                "The desktop took the hotkeys: {0}",
                &[&keys.join(", ")],
            )));
        }
        (self.report)(Report::Bound(all_taken));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // On login the desktop returns the shortcuts it kept for this user.
    #[test]
    fn saved_shortcut_survives_a_portal_reply() {
        let details = HashMap::from([("trigger_description", Variant::from("Super+F1"))]);
        let results = HashMap::from([("shortcuts", Variant::from(vec![("key", details)]))]);
        let reply = zbus::Message::signal(PORTAL_PATH, REQUEST, "Response")
            .build(&(0u32, results))
            .unwrap();
        let (_, results): (u32, Results) = reply.body().deserialize().unwrap();
        assert_eq!(shortcuts_in(&results)["key"], "Super+F1");
    }

    #[test]
    fn the_keys_of_the_number_pad_get_the_names_the_desktop_knows() {
        for (stored, asked) in [
            ("KP_MULTIPLY", "KP_Multiply"),
            ("KP_ADD", "KP_Add"),
            ("KP_SEPARATOR", "KP_Separator"),
            ("KP_SUBTRACT", "KP_Subtract"),
            ("KP_DECIMAL", "KP_Decimal"),
            ("KP_DIVIDE", "KP_Divide"),
            ("KP_7", "KP_7"),
        ] {
            assert_eq!(trigger(&format!("SUPER+{stored}")), format!("LOGO+{asked}"));
        }
    }
}
