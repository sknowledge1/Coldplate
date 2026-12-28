use std::future::poll_fn;
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use coldplate_ipc::Power;
use zbus::blocking::{Connection, MessageIterator, connection};
use zbus::export::futures_core::Stream as _;
use zbus::names::{OwnedUniqueName, UniqueName};
use zbus::zvariant::OwnedFd;
use zbus::{MatchRule, match_rule, message};

use crate::threads;

const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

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

fn signals_from<'a>(
    sender: UniqueName<'a>,
    path: &'a str,
    interface: &'a str,
    member: &'a str,
) -> zbus::Result<match_rule::Builder<'a>> {
    MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(sender)?
        .path(path)?
        .interface(interface)?
        .member(member)
}

fn follow(send: &dyn Fn(Sleep) -> bool) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let rule = signals_from(
        UniqueName::try_from(BUS)?,
        BUS_PATH,
        BUS,
        "NameOwnerChanged",
    )?
    .arg(0, LOGIN)?
    .build();
    let mut owners = MessageIterator::for_match_rule(rule, &connection, Some(8))?;
    let asked = connection.call_method(Some(BUS), BUS_PATH, Some(BUS), "GetNameOwner", &LOGIN);
    let owner: OwnedUniqueName = match asked {
        Ok(reply) => reply.body().deserialize()?,
        Err(error) => {
            owners.next();
            return Err(error);
        }
    };
    let rule = signals_from(owner.into(), LOGIN_PATH, MANAGER, "PrepareForSleep")?.build();
    let signals = MessageIterator::for_match_rule(rule, &connection, Some(8))?;
    let (mut owners, mut signals) = (owners.into_inner(), signals.into_inner());
    let next = || {
        zbus::block_on(poll_fn(|context| {
            if Pin::new(&mut owners).poll_next(context).is_ready() {
                let ended = zbus::Error::Failure("the login service stopped".into());
                return Poll::Ready(Some(Err(ended)));
            }
            Pin::new(&mut signals).poll_next(context)
        }))
    };
    let changes = std::iter::from_fn(next).filter_map(|signal| match signal {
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
    fn only_the_named_sender_is_heard() {
        for (sender, path, interface, member) in [
            (":1.5", LOGIN_PATH, MANAGER, "PrepareForSleep"),
            (BUS, BUS_PATH, BUS, "NameOwnerChanged"),
        ] {
            let sender = UniqueName::try_from(sender).unwrap();
            let rule = signals_from(sender.clone(), path, interface, member)
                .unwrap()
                .build();
            let heard = |sender: UniqueName<'_>| {
                let signal = zbus::Message::signal(path, interface, member)
                    .and_then(|signal| signal.sender(sender))
                    .and_then(|signal| signal.destination(":1.20"))
                    .and_then(|signal| signal.build(&true));
                rule.matches(&signal.unwrap()).unwrap()
            };
            assert!(heard(sender));
            assert!(!heard(UniqueName::try_from(":1.66").unwrap()));
        }
    }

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
