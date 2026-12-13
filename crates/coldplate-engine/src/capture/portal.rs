use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::os::fd::OwnedFd;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};
use zbus::export::futures_core::Stream as _;
use zbus::zvariant::{self, ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, Message, MessageStream, message};

use super::TICK;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const MONITOR: u32 = 1;
const HIDDEN_CURSOR: u32 = 1;
const CANCELLED: u32 = 1;
const CLEANUP: Duration = Duration::from_secs(1);

type Results = HashMap<String, OwnedValue>;

enum Halt {
    Stopped,
    Failed(String),
}

impl From<String> for Halt {
    fn from(problem: String) -> Self {
        Self::Failed(problem)
    }
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn drive<F: Future>(future: F, give_up: impl Fn() -> bool) -> Option<F::Output> {
    let mut future = pin!(future);
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return Some(output);
        }
        if give_up() {
            return None;
        }
        thread::park_timeout(TICK);
    }
}

fn wait<F: Future>(stop: &AtomicBool, future: F) -> Result<F::Output, Halt> {
    drive(future, || stop.load(Ordering::Relaxed)).ok_or(Halt::Stopped)
}

fn briefly<F: Future>(future: F) -> Option<F::Output> {
    let until = Instant::now() + CLEANUP;
    drive(future, || Instant::now() >= until)
}

fn unsharable() -> String {
    // i18n: why the screen cannot be captured
    tr("the desktop offers no screen sharing")
}

fn failed(error: &impl std::fmt::Display) -> String {
    // i18n: why the screen cannot be captured; {0} is what the desktop said went wrong
    trf("the desktop could not share the screen: {0}", &[error])
}

pub(super) struct Cast {
    connection: Connection,
    signals: MessageStream,
    session: Option<OwnedObjectPath>,
    requests: u32,
}

impl Cast {
    pub(super) fn open(stop: &AtomicBool) -> Result<Option<(Self, u32, OwnedFd)>, String> {
        match Self::start(stop) {
            Ok(opened) => Ok(Some(opened)),
            Err(Halt::Stopped) => Ok(None),
            Err(Halt::Failed(problem)) => Err(problem),
        }
    }

    fn start(stop: &AtomicBool) -> Result<(Self, u32, OwnedFd), Halt> {
        let connection = wait(stop, Connection::session())?.map_err(|error| {
            // i18n: why the screen cannot be captured; {0} is what the system said went wrong
            trf(
                "the desktop's message bus cannot be reached: {0}",
                &[&error],
            )
        })?;
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .path_namespace(PORTAL_PATH)
            .map_err(|error| failed(&error))?
            .build();
        let signals = wait(
            stop,
            MessageStream::for_match_rule(rule, &connection, Some(64)),
        )?
        .map_err(|error| failed(&error))?;
        let mut cast = Self {
            connection,
            signals,
            session: None,
            requests: 0,
        };
        let version = cast.property(stop, "version")?;
        if cast.property(stop, "AvailableSourceTypes")? & MONITOR == 0 {
            return Err(unsharable().into());
        }
        let cursors = if version >= 2 {
            cast.property(stop, "AvailableCursorModes")?
        } else {
            0
        };

        let token = cast.token();
        let options = HashMap::from([
            ("handle_token", Value::from(token.as_str())),
            ("session_handle_token", Value::from(token.as_str())),
        ]);
        let made = cast.request(stop, "CreateSession", &(options,))?;
        let session = match made.get("session_handle").map(|value| &**value) {
            Some(Value::Str(path)) => OwnedObjectPath::try_from(path.as_str()).ok(),
            Some(Value::ObjectPath(path)) => Some(path.clone().into()),
            _ => None,
        };
        let Some(session) = session else {
            return Err(failed(&"no session").into());
        };
        cast.session = Some(session.clone());

        let token = cast.token();
        let mut options = HashMap::from([
            ("handle_token", Value::from(token.as_str())),
            ("types", Value::from(MONITOR)),
            ("multiple", Value::from(false)),
        ]);
        if cursors & HIDDEN_CURSOR != 0 {
            options.insert("cursor_mode", Value::from(HIDDEN_CURSOR));
        }
        cast.request(stop, "SelectSources", &(&session, options))?;

        let token = cast.token();
        let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
        let started = cast.request(stop, "Start", &(&session, "", options))?;
        let Some(node) = started
            .get("streams")
            .and_then(|streams| first_node(streams))
        else {
            return Err(failed(&"no stream").into());
        };

        let options: HashMap<&str, Value<'_>> = HashMap::new();
        let reply = wait(
            stop,
            cast.connection.call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(SCREEN_CAST),
                "OpenPipeWireRemote",
                &(&session, options),
            ),
        )?
        .map_err(|error| failed(&error))?;
        let remote: zvariant::OwnedFd =
            reply.body().deserialize().map_err(|error| failed(&error))?;
        Ok((cast, node, remote.into()))
    }

    fn token(&mut self) -> String {
        self.requests += 1;
        format!("coldplate_capture{}_{}", std::process::id(), self.requests)
    }

    fn property(&mut self, stop: &AtomicBool, name: &str) -> Result<u32, Halt> {
        let reply = wait(
            stop,
            self.connection.call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(PROPERTIES),
                "Get",
                &(SCREEN_CAST, name),
            ),
        )?
        .map_err(|_| unsharable())?;
        let value: OwnedValue = reply.body().deserialize().map_err(|_| unsharable())?;
        Ok(u32::try_from(value).map_err(|_| unsharable())?)
    }

    fn request<B>(&mut self, stop: &AtomicBool, method: &str, body: &B) -> Result<Results, Halt>
    where
        B: serde::Serialize + zvariant::DynamicType,
    {
        let reply = wait(
            stop,
            self.connection
                .call_method(Some(PORTAL), PORTAL_PATH, Some(SCREEN_CAST), method, body),
        )?
        .map_err(|error| failed(&error))?;
        let handle: OwnedObjectPath = reply.body().deserialize().map_err(|error| failed(&error))?;
        loop {
            let next = match wait(
                stop,
                poll_fn(|context| Pin::new(&mut self.signals).poll_next(context)),
            ) {
                Ok(next) => next,
                Err(halt) => {
                    self.close(&handle, REQUEST);
                    return Err(halt);
                }
            };
            let message = match next {
                Some(Ok(message)) => message,
                Some(Err(_)) => continue,
                None => return Err(super::ended().into()),
            };
            if self.closes(&message) {
                return Err(super::ended().into());
            }
            let header = message.header();
            let answers = header.interface().is_some_and(|name| name == REQUEST)
                && header.member().is_some_and(|name| name == "Response")
                && header.path().is_some_and(|path| *path == *handle);
            if !answers {
                continue;
            }
            let (code, results): (u32, Results) = message
                .body()
                .deserialize()
                .map_err(|error| failed(&error))?;
            return match code {
                0 => Ok(results),
                // i18n: why the screen cannot be captured
                CANCELLED => Err(tr("screen sharing was not allowed").into()),
                _ => Err(failed(&format!("response {code}")).into()),
            };
        }
    }

    fn closes(&self, message: &Message) -> bool {
        let header = message.header();
        header.interface().is_some_and(|name| name == SESSION)
            && header.member().is_some_and(|name| name == "Closed")
            && header
                .path()
                .zip(self.session.as_ref())
                .is_some_and(|(path, session)| *path == **session)
    }

    pub(super) fn ended(&mut self) -> bool {
        let mut context = Context::from_waker(Waker::noop());
        loop {
            match Pin::new(&mut self.signals).poll_next(&mut context) {
                Poll::Ready(Some(Ok(message))) => {
                    if self.closes(&message) {
                        self.session = None;
                        return true;
                    }
                }
                Poll::Ready(Some(Err(_))) => {}
                Poll::Ready(None) => return true,
                Poll::Pending => return false,
            }
        }
    }

    fn close(&self, path: &ObjectPath<'_>, interface: &str) {
        let _ =
            briefly(
                self.connection
                    .call_method(Some(PORTAL), path, Some(interface), "Close", &()),
            );
    }
}

impl Drop for Cast {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            self.close(&session, SESSION);
        }
    }
}

fn first_node(streams: &Value<'_>) -> Option<u32> {
    let Value::Array(streams) = streams else {
        return None;
    };
    streams.inner().iter().find_map(|stream| {
        let Value::Structure(stream) = stream else {
            return None;
        };
        match stream.fields().first() {
            Some(Value::U32(node)) => Some(*node),
            _ => None,
        }
    })
}
