use std::time::Duration;

use coldplate_ipc::Power;
use zbus::blocking::{Connection, MessageIterator, connection};
use zbus::zvariant::OwnedFd;
use zbus::{MatchRule, message};

use crate::threads;

const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

const ANSWER_WAIT: Duration = Duration::from_secs(25);

pub enum Sleep {
    Going(Option<OwnedFd>),
    Woke,
}

pub fn watch(send: impl Fn(Sleep) -> bool + Send + 'static) {
    let started = threads::spawn("coldplate-sleep", move || {
        if let Err(error) = follow(&send) {
            eprintln!("cannot follow the computer going to sleep: {error}");
        }
    });
    if let Err(error) = started {
        eprintln!("cannot follow the computer going to sleep: {error}");
    }
}

pub fn ask(what: Power) -> Result<(), String> {
    let method = match what {
        Power::ShutDown => "PowerOff",
        Power::Restart => "Reboot",
        Power::Suspend => "Suspend",
        Power::Hibernate => "Hibernate",
    };
    let call = || {
        connection::Builder::system()?
            .method_timeout(ANSWER_WAIT)
            .build()?
            .call_method(Some(LOGIN), LOGIN_PATH, Some(MANAGER), method, &(false,))
    };
    match call() {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(_, Some(problem), _)) => Err(problem),
        Err(error) => Err(error.to_string()),
    }
}

fn delay_lock(connection: &Connection) -> Option<OwnedFd> {
    let reply = connection
        .call_method(
            Some(LOGIN),
            LOGIN_PATH,
            Some(MANAGER),
            "Inhibit",
            &(
                "sleep",
                "Coldplate",
                "Tells the device to keep its settings",
                "delay",
            ),
        )
        .ok()?;
    reply.body().deserialize::<OwnedFd>().ok()
}

fn follow(send: &dyn Fn(Sleep) -> bool) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(LOGIN)?
        .path(LOGIN_PATH)?
        .interface(MANAGER)?
        .member("PrepareForSleep")?
        .build();
    let signals = MessageIterator::for_match_rule(rule, &connection, Some(8))?;
    let mut lock = delay_lock(&connection);
    for signal in signals.flatten() {
        let Ok(going) = signal.body().deserialize::<bool>() else {
            continue;
        };
        let told = if going {
            Sleep::Going(lock.take())
        } else {
            lock = lock.or_else(|| delay_lock(&connection));
            Sleep::Woke
        };
        if !send(told) {
            break;
        }
    }
    Ok(())
}
