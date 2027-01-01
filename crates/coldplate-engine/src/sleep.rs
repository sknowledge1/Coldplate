use futures_lite::{Stream, StreamExt, future, stream};
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use coldplate_ipc::Power;
use zbus::OwnedFd;
use zbus::block_on;
use zbus::names::{OwnedUniqueName, UniqueName};
use zbus::{Connection, MessageStream, connection};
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

#[must_use]
pub struct Watch {
    _stop: async_channel::Sender<()>,
}

pub fn watch(send: impl Fn(Sleep) -> bool + Send + 'static) -> Watch {
    let (stop, stopped) = async_channel::bounded(1);
    let started = threads::spawn("coldplate-sleep", move || {
        block_on(future::or(
            async {
                let _ = stopped.recv().await;
            },
            retry(
                async || follow(&send).await,
                async |wait| {
                    async_io::Timer::after(wait).await;
                },
            ),
        ));
    });
    if let Err(error) = started {
        eprintln!("cannot follow the computer going to sleep: {error}");
    }
    Watch { _stop: stop }
}

async fn retry(
    mut follow: impl AsyncFnMut() -> zbus::Result<()>,
    mut wait: impl AsyncFnMut(Duration),
) {
    let mut report = Instant::now();
    while let Err(error) = follow().await {
        let now = Instant::now();
        if now >= report {
            eprintln!("lost sleep notifications: {error}. Trying again in five seconds");
            report = now + Duration::from_secs(300);
        }
        wait(Duration::from_secs(5)).await;
    }
}

pub fn ask(what: Power) -> Result<(), String> {
    let method = match what {
        Power::ShutDown => "PowerOff",
        Power::Restart => "Reboot",
        Power::Suspend => "Suspend",
        Power::Hibernate => "Hibernate",
    };
    let call = async {
        connection::Builder::system()
            .method_timeout(ANSWER_WAIT)
            .build()
            .await?
            .call_method(Some(LOGIN), LOGIN_PATH, Some(MANAGER), method, &(false,))
            .await
    };
    match block_on(call) {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(_, Some(problem), _)) => Err(problem),
        Err(error) => Err(error.to_string()),
    }
}

async fn delay_lock(connection: &Connection) -> Option<OwnedFd> {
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
        .await
        .ok()?;
    reply.body().deserialize::<OwnedFd>().ok()
}

fn signals_from<'a>(
    sender: UniqueName<'a>,
    path: &'a str,
    interface: &'a str,
    member: &'a str,
) -> match_rule::Builder<'a> {
    MatchRule::builder()
        .msg_type(message::Type::Signal)
        .sender(sender)
        .path(path)
        .interface(interface)
        .member(member)
}

async fn follow(send: &dyn Fn(Sleep) -> bool) -> zbus::Result<()> {
    let connection = connection::Builder::system()
        .method_timeout(ANSWER_WAIT)
        .build()
        .await?;
    let rule = signals_from(
        UniqueName::try_from(BUS)?,
        BUS_PATH,
        BUS,
        "NameOwnerChanged",
    )
    .arg(0, LOGIN)
    .build()?;
    let mut owners =
        MessageStream::for_match_rule(rule, &connection, std::num::NonZeroUsize::new(8)).await?;
    let asked = connection
        .call_method(Some(BUS), BUS_PATH, Some(BUS), "GetNameOwner", &LOGIN)
        .await;
    let owner: OwnedUniqueName = match asked {
        Ok(reply) => reply.body().deserialize()?,
        Err(error) => {
            owners.next().await;
            return Err(error);
        }
    };
    let rule = signals_from(owner.into(), LOGIN_PATH, MANAGER, "PrepareForSleep").build()?;
    let mut signals =
        MessageStream::for_match_rule(rule, &connection, std::num::NonZeroUsize::new(8)).await?;
    let changes = stream::poll_fn(|context| {
        if Pin::new(&mut owners).poll_next(context).is_ready() {
            let ended = zbus::Error::Failure("the login service stopped".into());
            return Poll::Ready(Some(Err(ended)));
        }
        Pin::new(&mut signals).poll_next(context)
    })
    .filter_map(|signal| match signal {
        Ok(message) => message.body().deserialize::<bool>().ok().map(Ok),
        Err(error) => Some(Err(error)),
    });
    forward(changes, || delay_lock(&connection), send).await
}

async fn forward(
    mut changes: impl Stream<Item = zbus::Result<bool>> + Unpin,
    delay: impl AsyncFn() -> Option<OwnedFd>,
    mut send: impl FnMut(Sleep) -> bool,
) -> zbus::Result<()> {
    let mut lock = delay().await;
    let mut asleep = false;
    let error = loop {
        let going = match changes.next().await {
            Some(Ok(going)) => going,
            Some(Err(error)) => break error,
            None => break zbus::Error::Failure("sleep notification stream ended".into()),
        };
        let told = if going {
            Sleep::Going(lock.take())
        } else {
            if lock.is_none() {
                lock = delay().await;
            }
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
                .build()
                .unwrap();
            let heard = |sender: UniqueName<'_>| {
                let signal = zbus::Message::signal(path, interface, member)
                    .sender(sender)
                    .destination(":1.20")
                    .build(&true);
                rule.matches(&signal.unwrap()).unwrap()
            };
            assert!(heard(sender));
            assert!(!heard(UniqueName::try_from(":1.66").unwrap()));
        }
    }

    // A laptop owner closes the lid again after resuming. Each device worker
    // must still hold the delay inhibitor while saving its settings.
    #[test]
    fn each_sleep_keeps_its_lock_until_the_device_is_ready() {
        use std::cell::RefCell;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        let peers = RefCell::new(Vec::new());
        let mut locks = Vec::new();
        let result = block_on(forward(
            stream::iter([Ok(true), Ok(false), Ok(true)]),
            async || {
                let (lock, peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true).unwrap();
                peers.borrow_mut().push(peer);
                Some(OwnedFd::from(std::os::fd::OwnedFd::from(lock)))
            },
            |event| {
                match event {
                    Sleep::Going(lock) => locks.push(lock.unwrap()),
                    Sleep::Woke => assert_eq!(peers.borrow().len(), 2),
                }
                locks.len() < 2
            },
        ));
        assert!(result.is_ok());
        assert_eq!(locks.len(), 2);
        for (mut peer, lock) in peers.into_inner().into_iter().zip(locks) {
            assert_eq!(
                peer.read(&mut [0]).unwrap_err().kind(),
                ErrorKind::WouldBlock
            );
            drop(lock);
            assert_eq!(peer.read(&mut [0]).unwrap(), 0);
        }
    }

    #[test]
    fn lost_wake_resumes_the_service_before_retrying() {
        for end in [None, Some(Err(zbus::Error::Failure("disconnected".into())))] {
            let mut events = Vec::new();
            let changes = [Ok(true)].into_iter().chain(end);
            let result = block_on(forward(
                stream::iter(changes),
                async || None,
                |event| {
                    events.push(event);
                    true
                },
            ));
            assert!(result.is_err());
            assert!(matches!(events[..], [Sleep::Going(None), Sleep::Woke]));
        }
    }

    #[test]
    fn reconnects_after_a_pause_and_stops_when_the_receiver_closes() {
        let mut attempts = 0;
        let mut waits = Vec::new();
        let mut events = Vec::new();
        block_on(retry(
            async || {
                attempts += 1;
                let changes = match attempts {
                    1 => return Err(zbus::Error::Failure("unavailable".into())),
                    2 => vec![Ok(true), Ok(false)],
                    3 => vec![Ok(true)],
                    _ => panic!("retried after shutdown"),
                };
                forward(
                    stream::iter(changes),
                    async || None,
                    |event| {
                        events.push(event);
                        attempts < 3
                    },
                )
                .await
            },
            async |wait| waits.push(wait),
        ));
        assert_eq!(waits, [Duration::from_secs(5); 2]);
        assert!(matches!(
            events[..],
            [Sleep::Going(_), Sleep::Woke, Sleep::Going(_)]
        ));
    }

    #[test]
    fn receiver_can_close_while_waiting_for_wake() {
        let result = block_on(forward(
            stream::iter([Ok(true)]),
            async || None,
            |event| matches!(event, Sleep::Going(_)),
        ));
        assert!(result.is_ok());
    }
}
