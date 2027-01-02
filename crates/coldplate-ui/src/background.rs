use async_channel::Sender;
use futures_lite::{StreamExt, future};
use std::collections::HashMap;
use std::thread;

use zbus::block_on;
use zbus::{Connection, MessageStream};
use zbus::{MatchRule, message};
use zbus::{OwnedVariant, Variant};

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
    _stop: Sender<()>,
}

impl Portal {
    pub fn start(answered: impl Fn(bool, Answer) + Send + 'static) -> Self {
        let (asks, inbox) = async_channel::unbounded::<(bool, String)>();
        let (stop, stopped) = async_channel::bounded(1);
        let started = thread::Builder::new()
            .name("background".into())
            .spawn(move || {
                // A permission dialog can outlive the window. Dropping the
                // portal cancels the pending request and releases its bus.
                let requests = async {
                    let mut connection = None;
                    let mut count = 0;
                    while let Ok((autostart, reason)) = inbox.recv().await {
                        count += 1;
                        let answer = match request(&mut connection, autostart, &reason, count).await
                        {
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
                };
                block_on(future::or(
                    async {
                        let _ = stopped.recv().await;
                    },
                    requests,
                ));
            });
        if let Err(error) = started {
            eprintln!("coldplate: cannot ask the background portal: {error}");
        }
        Self { asks, _stop: stop }
    }

    pub fn ask(&self, autostart: bool, reason: String) {
        let _ = self.asks.try_send((autostart, reason));
    }
}

async fn request(
    connection: &mut Option<Connection>,
    autostart: bool,
    reason: &str,
    count: usize,
) -> zbus::Result<(u32, HashMap<String, OwnedVariant>)> {
    let connection = match connection {
        Some(connection) => connection,
        None => connection.insert(Connection::session().await?),
    };
    let token = format!("coldplate{}_{count}", std::process::id());
    let sender = connection
        .unique_name()
        .map(|name| name.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let path = format!("{PORTAL_PATH}/request/{sender}/{token}");
    let rule = MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(REQUEST)
        .member("Response")
        .path(path.as_str())
        .build()?;
    let mut answers =
        MessageStream::for_match_rule(rule, connection, std::num::NonZeroUsize::new(4)).await?;
    let options: HashMap<&str, Variant> = HashMap::from([
        ("handle_token", Variant::from(token.as_str())),
        ("reason", Variant::from(reason)),
        ("autostart", Variant::from(autostart)),
        ("commandline", Variant::from(vec!["coldplate", "--login"])),
        ("dbus-activatable", Variant::from(false)),
    ]);
    connection
        .call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(BACKGROUND),
            "RequestBackground",
            &("", options),
        )
        .await?;
    match answers.next().await {
        Some(answer) => answer?.body().deserialize(),
        None => Err(zbus::Error::Failure("no answer".into())),
    }
}
