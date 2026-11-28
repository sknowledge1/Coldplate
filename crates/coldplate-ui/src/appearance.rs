use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedValue, Value};
use zbus::{MatchRule, message};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
const PATIENCE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preference {
    #[default]
    None,
    Dark,
    Light,
}

impl Preference {
    pub fn from_scheme(scheme: u32) -> Self {
        match scheme {
            1 => Self::Dark,
            2 => Self::Light,
            _ => Self::None,
        }
    }

    fn of(value: &Value<'_>) -> Self {
        match value {
            Value::U32(scheme) => Self::from_scheme(*scheme),
            Value::Value(inner) => Self::of(inner),
            _ => Self::None,
        }
    }
}

pub fn follow(changed: impl Fn(Preference) + Send + 'static) -> Option<Preference> {
    let (first, now) = mpsc::channel();
    let started = thread::Builder::new()
        .name("appearance".into())
        .spawn(move || {
            if let Err(error) = watch(&first, &changed) {
                eprintln!("coldplate: the desktop's light or dark preference is unknown: {error}");
                let _ = first.send(Preference::None);
            }
        });
    started.ok()?;
    now.recv_timeout(PATIENCE).ok()
}

fn watch(first: &mpsc::Sender<Preference>, changed: &dyn Fn(Preference)) -> zbus::Result<()> {
    let connection = Connection::session()?;
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(SETTINGS)?
        .member("SettingChanged")?
        .path(PORTAL_PATH)?
        .build();
    let signals = MessageIterator::for_match_rule(rule, &connection, Some(16))?;
    let now = read(&connection).unwrap_or_default();
    let _ = first.send(now);
    changed(now);
    for signal in signals.flatten() {
        let Ok((namespace, key, value)) =
            signal.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if namespace == NAMESPACE && key == KEY {
            changed(Preference::of(&value));
        }
    }
    Ok(())
}

fn read(connection: &Connection) -> zbus::Result<Preference> {
    let asked = connection.call_method(
        Some(PORTAL),
        PORTAL_PATH,
        Some(SETTINGS),
        "ReadOne",
        &(NAMESPACE, KEY),
    );
    let reply = match asked {
        Ok(reply) => reply,
        Err(_) => connection.call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(SETTINGS),
            "Read",
            &(NAMESPACE, KEY),
        )?,
    };
    let value: OwnedValue = reply.body().deserialize()?;
    Ok(Preference::of(&value))
}
