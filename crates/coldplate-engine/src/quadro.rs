use std::collections::BTreeMap;
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found};
use coldplate_device::quadro::Monitor;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, HostSensorInfo, hex};
use coldplate_proto::quadro::{Fan, STATUS_REPORT_ID, Status, TemperatureSensor, USB_PRODUCT_ID};
use coldplate_proto::versions::{self, Look};

use crate::readings::{FanPart, Slot, Source};

const STALE: Duration = Duration::from_secs(10);

fn slots() -> impl Iterator<Item = Slot> {
    (0..TemperatureSensor::COUNT)
        .map(Slot::Temperature)
        .chain([Slot::Flow(0), Slot::Supply])
        .chain((0..Fan::COUNT).flat_map(|fan| FanPart::ALL.map(|part| Slot::Fan(fan, part))))
        .chain([Slot::Firmware, Slot::Profile])
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::quadro(serial);
    slots().map(move |slot| source.info(slot))
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    slots().map(move |slot| {
        let status = status?;
        match slot {
            Slot::Temperature(index) => Some(i64::from(status.temperatures[index]?.0)),
            Slot::Flow(_) => Some(i64::from(status.flow_decilitres_per_hour) * 10),
            Slot::Supply => Some(i64::from(status.supply_centivolts)),
            Slot::Firmware => Some(i64::from(status.firmware) * 100),
            Slot::Profile => Some(i64::from(status.profile?) * 100),
            Slot::Fan(index, part) => {
                let fan = status.fans[index];
                Some(part.hundredths(
                    fan.rpm,
                    fan.power_centipercent,
                    fan.voltage_centivolts,
                    fan.current_milliamps,
                    fan.power_centiwatts,
                ))
            }
            Slot::Amplifier(_) => None,
        }
    })
}

pub fn off() -> String {
    tr("To read this device, switch on QUADRO over USB on the Service page.")
}

struct Reader {
    found: Found,
    hid: Option<Arc<Monitor>>,
    last: Instant,
    status: Option<Status>,
    problem: String,
    listed: bool,
}

impl Reader {
    fn new(found: &Found) -> Self {
        Self {
            found: found.clone(),
            hid: None,
            last: Instant::now(),
            status: None,
            problem: tr("Waiting for the first QUADRO status report."),
            listed: false,
        }
    }

    fn open(&mut self) {
        if self.hid.is_some() {
            return;
        }
        let Some(node) = &self.found.node else {
            self.problem = tr("The QUADRO has no hidraw device file.");
            return;
        };
        match Monitor::open(node) {
            Ok(hid) => {
                self.hid = Some(Arc::new(hid));
                self.last = Instant::now();
            }
            Err(error) => {
                self.problem =
                    hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install_briefly)
            }
        }
    }

    fn read(&mut self, now: Instant) -> Result<(), String> {
        let Some(hid) = &self.hid else {
            return Ok(());
        };
        for _ in 0..64 {
            let report = match hid.next_report() {
                Ok(Some(report)) if report.is_empty() => {
                    self.hid = None;
                    return Err(tr("The QUADRO disconnected."));
                }
                Ok(Some(report)) => report,
                Ok(None) => break,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    self.hid = None;
                    // i18n: {0} is the system's error message
                    return Err(trf("Cannot read the QUADRO: {0}", &[&error]));
                }
            };
            if report.first() != Some(&STATUS_REPORT_ID) {
                continue;
            }
            let status = Status::parse(&report).map_err(|error| error.to_string())?;
            if !matches!(versions::of_firmware(status.firmware), Look::Running(_)) {
                return Err(tr(
                    "The QUADRO has yet to report a running firmware version.",
                ));
            }
            let (first, second) = status.serial;
            if self.found.serial != format!("{first:05}-{second:05}") {
                return Err(tr(
                    "The serial numbers in the QUADRO status report and on USB differ.",
                ));
            }
            self.last = now;
            self.status = Some(status);
            self.listed = true;
            self.problem.clear();
        }
        if now.saturating_duration_since(self.last) > STALE {
            return Err(tr("The QUADRO has stopped sending status reports."));
        }
        Ok(())
    }
}

struct Read {
    device: Weak<Monitor>,
    profile: Option<u8>,
    worker: JoinHandle<Result<String, String>>,
    clients: BTreeMap<u64, u32>,
}

impl Read {
    fn matches(&self, hid: &Arc<Monitor>, status: &Status) -> bool {
        self.device.ptr_eq(&Arc::downgrade(hid)) && self.profile == status.profile
    }
}

#[derive(Default)]
pub(crate) struct Watch {
    readers: BTreeMap<String, Reader>,
    listed: Vec<String>,
    reads: BTreeMap<String, Read>,
}

impl Watch {
    pub fn look(&mut self, nodes: &[Found], on: bool) -> bool {
        let mut previous = std::mem::take(&mut self.readers);
        for found in nodes
            .iter()
            .filter(|found| on && found.product_id == USB_PRODUCT_ID)
        {
            let serial = &found.serial;
            if serial.is_empty()
                || nodes.iter().any(|other| {
                    other.product_id == USB_PRODUCT_ID
                        && other.serial == *serial
                        && other.hid != found.hid
                })
            {
                continue;
            }
            let mut reader = previous
                .remove(serial)
                .filter(|reader| reader.found.hid == found.hid && reader.found.node == found.node)
                .unwrap_or_else(|| Reader::new(found));
            reader.open();
            self.readers.insert(serial.clone(), reader);
        }
        let listed: Vec<_> = self
            .readers
            .iter()
            .filter(|(_, reader)| reader.listed)
            .map(|(serial, _)| serial.clone())
            .collect();
        if self.listed == listed {
            return false;
        }
        self.listed = listed;
        true
    }

    pub fn woke(&mut self) {
        for reader in self.readers.values_mut() {
            *reader = Reader::new(&reader.found);
        }
    }

    pub fn check(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for (serial, reader) in &mut self.readers {
            let before = reader.problem.clone();
            if let Err(problem) = reader.read(now) {
                reader.status = None;
                reader.problem = problem;
            }
            if let Some(read) = self.reads.get_mut(serial)
                && reader
                    .status
                    .as_ref()
                    .is_none_or(|s| s.profile != read.profile)
            {
                read.device = Weak::new();
            }
            changed |= before != reader.problem;
        }
        changed
    }

    pub fn problem(&self, serial: &str, on: bool) -> String {
        if !on {
            return off();
        }
        self.readers.get(serial).map_or_else(
            || tr("Coldplate needs a unique USB serial number to tell this QUADRO apart."),
            |reader| reader.problem.clone(),
        )
    }

    fn live(&self, serial: &str) -> Option<(&Arc<Monitor>, &Status)> {
        let reader = self.readers.get(serial)?;
        if reader.last.elapsed() > STALE {
            return None;
        }
        Some((reader.hid.as_ref()?, reader.status.as_ref()?))
    }

    pub fn read_settings(&mut self, serial: &str, client: u64, query: u32) -> Result<(), String> {
        let Some((hid, status)) = self.live(serial) else {
            return Err(tr("Wait for live readings from this QUADRO and try again."));
        };
        if let Some(read) = self.reads.get(serial) {
            if !read.matches(hid, status) {
                return Err(tr("The QUADRO changed during the read. Try again."));
            }
        } else {
            let device = Arc::downgrade(hid);
            let profile = status.profile;
            let hid = Arc::clone(hid);
            let worker = crate::threads::spawn("QUADRO settings", move || {
                hid.settings()
                    .map(|settings| hex::encode(settings.as_report()))
                    .map_err(|error| {
                        // i18n: {0} is the system or report error
                        trf("Cannot read the QUADRO settings: {0}", &[&error])
                    })
            })
            .map_err(|error| crate::threads::problem(&error))?;
            self.reads.insert(
                serial.into(),
                Read {
                    device,
                    profile,
                    worker,
                    clients: BTreeMap::new(),
                },
            );
        }
        if let Some(read) = self.reads.get_mut(serial) {
            read.clients.insert(client, query);
        }
        Ok(())
    }

    pub fn left(&mut self, client: u64) {
        for read in self.reads.values_mut() {
            read.clients.remove(&client);
        }
    }

    pub fn settings_answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        let ready: Vec<_> = self
            .reads
            .extract_if(.., |_, read| read.worker.is_finished())
            .collect();
        for (serial, read) in ready {
            let report = if self
                .live(&serial)
                .is_some_and(|(hid, status)| read.matches(hid, status))
            {
                read.worker
                    .join()
                    .unwrap_or_else(|_| Err(tr("Reading the QUADRO settings failed.")))
            } else {
                Err(tr("The QUADRO changed during the read. Try again."))
            };
            for (client, query) in read.clients {
                answers.push((
                    client,
                    Event::QuadroSettings {
                        serial: serial.clone(),
                        query,
                        report: report.clone(),
                    },
                ));
            }
        }
        answers
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn values(&self) -> impl Iterator<Item = Option<i64>> + '_ {
        self.listed.iter().flat_map(|serial| {
            let reader = &self.readers[serial];
            values(
                reader
                    .status
                    .as_ref()
                    .filter(|_| reader.last.elapsed() <= STALE),
            )
        })
    }
}
