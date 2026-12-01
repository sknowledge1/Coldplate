use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::thread;

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MatchRule, message};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const BACKGROUND: &str = "org.freedesktop.portal.Background";
const REQUEST: &str = "org.freedesktop.portal.Request";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Set(bool),
    Refused,
    Failed(String),
}

pub struct Portal {
    asks: Sender<(bool, String)>,
}

impl Portal {
    pub fn start(answered: impl Fn(bool, Answer) + Send + 'static) -> Self {
        let (asks, inbox) = mpsc::channel::<(bool, String)>();
        let started = thread::Builder::new()
            .name("background".into())
            .spawn(move || {
                let mut connection = None;
                for (count, (autostart, reason)) in inbox.into_iter().enumerate() {
                    let answer = match request(&mut connection, autostart, &reason, count) {
                        Ok((0, results)) => Answer::Set(
                            results
                                .get("autostart")
                                .and_then(|value| bool::try_from(value).ok())
                                .unwrap_or(false),
                        ),
                        Ok(_) => Answer::Refused,
                        Err(error) => {
                            connection = None;
                            Answer::Failed(error.to_string())
                        }
                    };
                    answered(autostart, answer);
                }
            });
        if let Err(error) = started {
            eprintln!("coldplate: cannot ask the background portal: {error}");
        }
        Self { asks }
    }

    pub fn ask(&self, autostart: bool, reason: String) {
        let _ = self.asks.send((autostart, reason));
    }
}

fn request(
    connection: &mut Option<Connection>,
    autostart: bool,
    reason: &str,
    count: usize,
) -> zbus::Result<(u32, HashMap<String, OwnedValue>)> {
    let connection = match connection {
        Some(connection) => connection,
        None => connection.insert(Connection::session()?),
    };
    let token = format!("coldplate{}_{count}", std::process::id());
    let sender = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(REQUEST)?
        .member("Response")?
        .path(path.as_str())?
        .build();
    let answers = MessageIterator::for_match_rule(rule, connection, Some(4))?;
    let options: HashMap<&str, Value> = HashMap::from([
        ("handle_token", Value::from(token.as_str())),
        ("reason", Value::from(reason)),
        ("autostart", Value::from(autostart)),
        ("commandline", Value::from(vec!["coldplate", "--login"])),
        ("dbus-activatable", Value::from(false)),
    ]);
    connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(BACKGROUND),
        "RequestBackground",
        &("", options),
    )?;
    match answers.into_iter().next() {
        Some(answer) => answer?.body().deserialize(),
        None => Err(zbus::Error::Failure("no answer".into())),
    }
}
