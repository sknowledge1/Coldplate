use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_device::aquastream_xt::AquastreamXt;
use coldplate_device::hidraw::Found;
use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::aquastream_xt::{Status, USB_PRODUCT_ID};

use crate::readings::{Source, SpeedInput, serial_id};
use crate::usb_readings::{self, Input, Reader, Report, STALE};

impl Report for Status {
    type Feeder = ();
    type Input = Worker;
    const NAME: &'static str = "aquastream XT";
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        AquastreamXt::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

static ACTIVE_INTERFACES: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct Lease(PathBuf);

impl Lease {
    fn acquire(found: &Found) -> Result<Self, String> {
        let mut active = ACTIVE_INTERFACES
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !active.insert(found.hid.clone()) {
            return Err(tr("Waiting for the previous aquastream XT read to finish."));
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

pub(crate) struct Worker {
    request: SyncSender<()>,
    result: Receiver<Result<Status, String>>,
    pending: Option<Instant>,
    next: Instant,
}

impl Input<Status> for Worker {
    fn open(found: &Found) -> Result<Self, String> {
        let lease = Lease::acquire(found)?;
        let found = found.clone();
        let (request, requests) = mpsc::sync_channel(0);
        let (send, result) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("aquastream-xt".into())
            .spawn(move || {
                let _lease = lease;
                let mut device = None;
                while requests.recv().is_ok() {
                    let pump = match device.take() {
                        Some(pump) => Ok(pump),
                        None => AquastreamXt::open_selected(
                            &found,
                            coldplate_ipc::udev::how_to_install_briefly,
                        ),
                    };
                    let reply = pump.and_then(|pump| {
                        let status = pump.read_status()?;
                        device = Some(pump);
                        Ok(status)
                    });
                    if send.send(reply).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| trf("Cannot read {0}. {1}", &[&Status::NAME, &e]))?;
        Ok(Self {
            request,
            result,
            pending: None,
            next: Instant::now(),
        })
    }

    fn read(reader: &mut Reader<Status>, now: Instant) -> Result<(), String> {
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
        Err(tr("The aquastream XT reader stopped."))
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 9] {
    let whole = |v: u32| i64::from(v) * 100;
    let centivolts = |mv: u32| Some((i64::from(mv) + 5) / 10);
    [
        (
            "coolant",
            tr_later("Coolant temperature"),
            Unit::Celsius,
            s.coolant_centidegrees.map(i64::from),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_centidegrees.map(i64::from),
        ),
        (
            "controller",
            tr_later("Fan controller temperature"),
            Unit::Celsius,
            s.controller_centidegrees.map(i64::from),
        ),
        (
            "pump/speed",
            tr_later("Pump speed"),
            Unit::Rpm,
            s.pump_rpm.map(whole),
        ),
        (
            "pump/voltage",
            tr_later("Pump voltage"),
            Unit::Volt,
            centivolts(s.pump_millivolts),
        ),
        (
            "pump/current",
            tr_later("Estimated pump current"),
            Unit::Milliampere,
            s.pump_milliamps.map(whole),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            s.fan_rpm.map(whole),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            centivolts(s.fan_millivolts),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            Some(whole(u32::from(s.firmware))),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::aquastream_xt(serial);
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
}

pub(crate) type Watch = usb_readings::Watch<Status>;

impl Watch {
    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn sample(&mut self, host: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for serial in &self.listed {
            let reader = self.readers.get_mut(serial);
            let fresh = reader.as_ref().is_some_and(|r| r.fresh);
            let status = reader.and_then(|r| {
                r.fresh = false;
                r.current()
            });
            host.extend(values(status));
            let id = serial_id(serial);
            for (channel, rpm) in [
                ("pump", status.and_then(|s| s.pump_rpm)),
                ("fan", status.and_then(|s| s.fan_rpm)),
            ] {
                speeds.push(SpeedInput::new(
                    format!("host/aquastreamxt/{id}/{channel}/speed"),
                    rpm.filter(|_| fresh),
                ));
            }
        }
    }
}
