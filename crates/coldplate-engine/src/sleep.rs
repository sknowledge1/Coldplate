use std::time::{Duration, Instant};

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
        retry(|| follow(&send), std::thread::sleep);
    });
    if let Err(error) = started {
        eprintln!("cannot follow the computer going to sleep: {error}");
    }
}

fn retry(mut follow: impl FnMut() -> zbus::Result<()>, mut wait: impl FnMut(Duration)) {
    let mut report = Instant::now();
    while let Err(error) = follow() {
        let now = Instant::now();
        if now >= report {
            eprintln!("lost sleep notifications: {error}. Trying again in five seconds");
            report = now + Duration::from_secs(300);
        }
        wait(Duration::from_secs(5));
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
    let changes = signals.filter_map(|signal| match signal {
        Ok(message) => message.body().deserialize::<bool>().ok().map(Ok),
        Err(error) => Some(Err(error)),
    });
    forward(changes, || delay_lock(&connection), send)
}

fn forward(
    mut changes: impl Iterator<Item = zbus::Result<bool>>,
    delay: impl Fn() -> Option<OwnedFd>,
    mut send: impl FnMut(Sleep) -> bool,
) -> zbus::Result<()> {
    let mut lock = delay();
    let mut asleep = false;
    let error = loop {
        let going = match changes.next() {
            Some(Ok(going)) => going,
            Some(Err(error)) => break error,
            None => break zbus::Error::Failure("sleep notification stream ended".into()),
        };
        let told = if going {
            Sleep::Going(lock.take())
        } else {
            lock = lock.or_else(&delay);
            Sleep::Woke
        };
        if !send(told) {
            return Ok(());
        }
        asleep = going;
    };
    if asleep && !send(Sleep::Woke) {
        return Ok(());
    }
    Err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_wake_resumes_the_service_before_retrying() {
        for end in [None, Some(Err(zbus::Error::Failure("disconnected".into())))] {
            let mut events = Vec::new();
            let changes = [Ok(true)].into_iter().chain(end);
            let result = forward(
                changes,
                || None,
                |event| {
                    events.push(event);
                    true
                },
            );
            assert!(result.is_err());
            assert!(matches!(events[..], [Sleep::Going(None), Sleep::Woke]));
        }
    }

    #[test]
    fn reconnects_after_a_pause_and_stops_when_the_receiver_closes() {
        let mut attempts = 0;
        let mut waits = Vec::new();
        let mut events = Vec::new();
        retry(
            || {
                attempts += 1;
                let changes = match attempts {
                    1 => return Err(zbus::Error::Failure("unavailable".into())),
                    2 => vec![Ok(true), Ok(false)],
                    3 => vec![Ok(true)],
                    _ => panic!("retried after shutdown"),
                };
                forward(
                    changes.into_iter(),
                    || None,
                    |event| {
                        events.push(event);
                        attempts < 3
                    },
                )
            },
            |wait| waits.push(wait),
        );
        assert_eq!(waits, [Duration::from_secs(5); 2]);
        assert!(matches!(
            events[..],
            [Sleep::Going(_), Sleep::Woke, Sleep::Going(_)]
        ));
    }

    #[test]
    fn receiver_can_close_while_waiting_for_wake() {
        let result = forward(
            [Ok(true)].into_iter(),
            || None,
            |event| matches!(event, Sleep::Going(_)),
        );
        assert!(result.is_ok());
    }
}
