use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::feature_status::{Device, FeatureStatus};
use coldplate_device::hidraw::Found;
use coldplate_ipc::i18n::trf;

use crate::usb_readings::{Input, Reader, Report, STALE};

static ACTIVE_INTERFACES: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct Lease(PathBuf);

impl Lease {
    fn acquire(found: &Found, name: &str) -> Result<Self, String> {
        let mut active = ACTIVE_INTERFACES
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !active.insert(found.hid.clone()) {
            return Err(trf(
                "Waiting for the previous {0} read to finish.",
                &[&name],
            ));
        }
        Ok(Self(found.hid.clone()))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE_INTERFACES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

pub(crate) type SettingsReply = SyncSender<Result<Vec<u8>, String>>;

enum Job {
    Status,
    Settings(SettingsReply),
}

pub(crate) struct Worker<R> {
    request: SyncSender<Job>,
    result: Receiver<Result<R, String>>,
    pending: Option<Instant>,
    next: Instant,
    settings: VecDeque<SettingsReply>,
}

impl<R> Worker<R> {
    pub fn queue_settings(&mut self, reply: SettingsReply) {
        self.settings.push_back(reply);
    }
}

impl<R: Report<Input = Worker<R>> + FeatureStatus + Send + 'static> Input<R> for Worker<R> {
    fn open(found: &Found) -> Result<Self, String> {
        let lease = Lease::acquire(found, R::NAME)?;
        let found = found.clone();
        let (request, requests) = mpsc::sync_channel(0);
        let (send, result) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name(R::NAME.into())
            .spawn(move || {
                let _lease = lease;
                let mut device = None;
                while let Ok(job) = requests.recv() {
                    let opened = match device.take() {
                        Some(handle) => Ok(handle),
                        None => Device::<R>::open_selected(
                            &found,
                            coldplate_ipc::udev::how_to_install_briefly,
                        ),
                    };
                    let checked = opened.and_then(|handle| Ok((handle.read_status()?, handle)));
                    let checked = match checked {
                        Ok((status, handle)) => Ok((status, &*device.insert(handle))),
                        Err(error) => Err(error),
                    };
                    match job {
                        Job::Status => {
                            if send.send(checked.map(|(status, _)| status)).is_err() {
                                break;
                            }
                        }
                        Job::Settings(reply) => {
                            let _ =
                                reply.send(checked.and_then(|(_, handle)| handle.read_settings()));
                        }
                    }
                }
            })
            .map_err(|e| trf("Cannot read {0}. {1}", &[&R::NAME, &e]))?;
        Ok(Self {
            request,
            result,
            pending: None,
            next: Instant::now(),
            settings: VecDeque::new(),
        })
    }

    fn read(reader: &mut Reader<R>, now: Instant) -> Result<(), String> {
        let Some(worker) = reader.input.as_mut() else {
            return Ok(());
        };
        if worker.pending.is_none()
            && let Some(reply) = worker.settings.pop_front()
        {
            match worker.request.try_send(Job::Settings(reply)) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Full(job)) => {
                    if let Job::Settings(reply) = job {
                        worker.settings.push_front(reply);
                    }
                    return Ok(());
                }
                Err(TrySendError::Disconnected(_)) => {}
            }
        } else if let Some(start) = worker.pending {
            match worker.result.try_recv() {
                Ok(reply) => {
                    worker.pending = None;
                    if now.saturating_duration_since(start) <= STALE {
                        reader.last = start;
                        reader.accept(reply?, start);
                    }
                    return Ok(());
                }
                Err(TryRecvError::Empty) => return Ok(()),
                Err(TryRecvError::Disconnected) => {}
            }
        } else if now < worker.next {
            return Ok(());
        } else {
            match worker.request.try_send(Job::Status) {
                Ok(()) => {
                    worker.pending = Some(now);
                    worker.next = now + Duration::from_secs(1);
                    return Ok(());
                }
                Err(TrySendError::Full(_)) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
        reader.input = None;
        Err(trf("The {0} reader stopped.", &[&R::NAME]))
    }
}
