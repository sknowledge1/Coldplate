use std::collections::BTreeSet;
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

pub(crate) struct Worker<R> {
    request: SyncSender<()>,
    result: Receiver<Result<R, String>>,
    pending: Option<Instant>,
    next: Instant,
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
                while requests.recv().is_ok() {
                    let opened = match device.take() {
                        Some(handle) => Ok(handle),
                        None => Device::<R>::open_selected(
                            &found,
                            coldplate_ipc::udev::how_to_install_briefly,
                        ),
                    };
                    let reply = opened.and_then(|handle| {
                        let status = handle.read_status()?;
                        device = Some(handle);
                        Ok(status)
                    });
                    if send.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| trf("Cannot read {0}. {1}", &[&R::NAME, &e]))?;
        Ok(Self {
            request,
            result,
            pending: None,
            next: Instant::now(),
        })
    }

    fn read(reader: &mut Reader<R>, now: Instant) -> Result<(), String> {
        let Some(worker) = reader.input.as_mut() else {
            return Ok(());
        };
        if let Some(start) = worker.pending {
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
            match worker.request.try_send(()) {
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
