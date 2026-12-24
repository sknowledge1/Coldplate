use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::Found;
use coldplate_device::leakshield::{LeakShield, LeakShieldFeed};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::leakshield::{Feed, INTERVAL, Input, Sent, Sources, Values};
use coldplate_proto::leakshield::{Status, feed_packet};

use crate::net::random_number;
use crate::session::Session;

const FRESH: Duration = Duration::from_secs(3);

pub(super) fn changed() -> String {
    tr("The LEAKSHIELD or its sources changed. Review the readings again.")
}

fn failed(error: std::io::Error) -> String {
    trf(
        "Cannot send to the LEAKSHIELD. Check USB access and close other programs using its interface. {0}",
        &[&error],
    )
}

struct Transfer {
    sender: LeakShieldFeed,
    finished: Instant,
    sent: Sent,
}

#[derive(Default)]
pub struct Feeder {
    state: Option<Feed>,
    sender: Option<LeakShieldFeed>,
    sending: Option<JoinHandle<Result<Transfer, String>>>,
    connection: Arc<()>,
    last: Option<Instant>,
    sample: Option<u64>,
}

impl Feeder {
    pub(super) fn revision(&self) -> Option<u64> {
        self.state.as_ref().map(|s| s.revision)
    }

    pub(super) fn sending(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.active.is_some())
    }

    pub fn state(&self) -> Option<Feed> {
        self.state.clone()
    }

    pub fn change(
        &mut self,
        session: &Session,
        revision: u64,
        sources: Option<Sources>,
    ) -> Result<(), String> {
        let state = self
            .state
            .as_mut()
            .filter(|s| s.revision == revision)
            .ok_or_else(changed)?;
        if sources.is_some() == state.active.is_some() {
            return Err(changed());
        }
        if let Some(sources) = &sources {
            if !session.leak_enabled() {
                return Err(changed());
            }
            session.leak_values(sources, &state.inputs)?;
        }
        state.revision = random_number();
        state.problem.clear();
        state.active = sources;
        state.sent = None;
        self.release();
        Ok(())
    }

    fn release(&mut self) {
        self.connection = Arc::default();
        self.sender = None;
        self.sending = None;
        self.last = None;
    }

    pub(super) fn stop(&mut self, session: &Session, message: String) {
        self.release();
        if let Some(state) = &mut self.state {
            state.revision = random_number();
            state.active = None;
            state.problem = trf("Feed stopped. {0}", &[&message]);
            session.note(&state.problem);
        }
    }

    pub(super) fn invalidate(&mut self, status: Option<&Status>, last: Instant) {
        if let Some(state) = &self.state
            && (last.elapsed() > FRESH || status.is_none_or(|s| s.firmware != state.firmware))
        {
            *self = Self::default();
        }
    }

    fn next(
        &mut self,
        session: &Session,
        inputs: &[Input],
        status: &Status,
        time: u64,
        fresh: bool,
    ) -> Result<Option<Values>, String> {
        let previous = self.sample.replace(time);
        if previous.is_some_and(|last| time < last || time - last > crate::session::SLEEP_GAP) {
            self.release();
            self.state = None;
        }
        let state = self.state.get_or_insert_with(|| Feed {
            revision: random_number(),
            firmware: status.firmware,
            inputs: inputs.to_vec(),
            active: None,
            sent: None,
            problem: String::new(),
        });
        if state.inputs != inputs {
            let lost = state.active.as_ref().is_some_and(|sources| {
                [&sources.pump, &sources.flow]
                    .into_iter()
                    .flatten()
                    .any(|id| {
                        !state
                            .inputs
                            .iter()
                            .any(|old| &old.id == id && inputs.contains(old))
                    })
            });
            state.inputs = inputs.to_vec();
            if lost {
                return Err(changed());
            }
            if state.active.is_none() {
                state.revision = random_number();
            }
        }
        let Some(sources) = &state.active else {
            return Ok(None);
        };
        let values = session.leak_values(sources, inputs)?;
        if self.sending.is_some() {
            return Ok(None);
        }
        if let Some(sent) = &mut state.sent {
            let age = time.saturating_sub(sent.time);
            if fresh {
                sent.confirmed = sent.values.matches(status);
            }
            if !sent.confirmed && age >= 3 {
                return Err(tr("The LEAKSHIELD did not report the readings sent."));
            }
            if age < INTERVAL {
                return Ok(None);
            }
        }
        Ok(Some(values))
    }

    fn send(&mut self, found: &Found, values: Values, time: u64) -> Result<(), String> {
        let packet = feed_packet(values.rpm, values.flow).map_err(|e| e.to_string())?;
        let found = found.clone();
        let sender = self.sender.take();
        let connection = Arc::downgrade(&self.connection);
        let start = Instant::now();
        self.sending = Some(
            crate::threads::spawn("leakshield-feed", move || {
                let sender = match sender {
                    Some(sender) => sender,
                    None => LeakShieldFeed::open(found.node.as_deref().ok_or_else(changed)?)
                        .map_err(failed)?,
                };
                if LeakShield::selected(Some(&found.serial))? != found
                    || start.elapsed() > Duration::from_secs(1)
                    || connection.upgrade().is_none()
                {
                    return Err(changed());
                }
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the service's one way to feed a LEAKSHIELD"
                )]
                sender.send(&packet).map_err(failed)?;
                Ok(Transfer {
                    sender,
                    finished: Instant::now(),
                    sent: Sent {
                        time,
                        values,
                        confirmed: false,
                    },
                })
            })
            .map_err(failed)?,
        );
        Ok(())
    }

    pub(super) fn step(
        &mut self,
        session: &Session,
        inputs: &[Input],
        found: &Found,
        status: Option<&Status>,
        last: Instant,
        time: u64,
    ) -> Result<(), String> {
        let Some(status) = status.filter(|s| s.firmware >= 1000 && last.elapsed() <= FRESH) else {
            *self = Self::default();
            return Ok(());
        };
        if self.sending.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = self.sending.take()
        {
            let transfer = job.join().map_err(|_| changed())??;
            self.sender = Some(transfer.sender);
            self.last = Some(transfer.finished);
            self.state.as_mut().ok_or_else(changed)?.sent = Some(transfer.sent);
        }
        let fresh = self.last.is_some_and(|at| last > at);
        if let Some(values) = self.next(session, inputs, status, time, fresh)? {
            self.send(found, values, time)?;
        }
        Ok(())
    }

    pub fn demo(&mut self, session: &Session, status: &mut Status, time: u64) -> bool {
        let previous = self.state();
        if session.leak_enabled() {
            let inputs = session.leak_inputs(|_, _| true);
            match self.next(session, &inputs, status, time, true) {
                Ok(Some(values)) => {
                    status.pump_rpm = values.rpm.or(status.pump_rpm);
                    status.flow_decilitres_per_hour =
                        values.flow.or(status.flow_decilitres_per_hour);
                    if let Some(state) = &mut self.state {
                        state.sent = Some(Sent {
                            time,
                            values,
                            confirmed: false,
                        });
                    }
                }
                Ok(None) => {}
                Err(message) => self.stop(session, message),
            }
        } else {
            *self = Self::default();
        }
        previous != self.state
    }
}
