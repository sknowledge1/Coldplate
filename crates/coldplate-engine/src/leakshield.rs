use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found, Hidraw};
use coldplate_device::leakshield::LeakShield;
use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::leakshield::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::Source;
use crate::session::Session;
use coldplate_ipc::leakshield::{Feed, Sources};

mod feed;
pub use feed::Feeder;

const STALE: Duration = Duration::from_secs(10);

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 13] {
    [
        (
            "pressure",
            tr_later("Pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_decimillibar) * 10),
        ),
        (
            "minimum",
            tr_later("Minimum pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_min_decimillibar) * 10),
        ),
        (
            "target",
            tr_later("Target pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_target_decimillibar) * 10),
        ),
        (
            "maximum",
            tr_later("Maximum pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_max_decimillibar) * 10),
        ),
        (
            "pressure-change",
            tr_later("Pressure change"),
            Unit::Rational,
            Some(i64::from(s.pressure_change_decimillibar_per_minute) * 10),
        ),
        (
            "level",
            tr_later("Fill level"),
            Unit::Percent,
            s.fill_centipercent().map(i64::from),
        ),
        (
            "capacity",
            tr_later("Reservoir volume"),
            Unit::Number,
            Some(i64::from(s.reservoir_volume_millilitres) * 100),
        ),
        (
            "filled",
            tr_later("Reservoir filled"),
            Unit::Number,
            Some(i64::from(s.reservoir_filled_millilitres) * 100),
        ),
        (
            "volume-change",
            tr_later("Volume change"),
            Unit::Number,
            Some(i64::from(s.volume_change_millilitres_per_hour) * 100),
        ),
        (
            "rpm",
            tr_later("Pump speed received"),
            Unit::Rpm,
            s.pump_rpm.map(|v| i64::from(v) * 100),
        ),
        (
            "flow",
            tr_later("Flow received"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour.map(|v| i64::from(v) * 10),
        ),
        (
            "temp1",
            tr_later("Electronics temperature 1"),
            Unit::Celsius,
            s.temperatures_centidegrees[0].map(i64::from),
        ),
        (
            "temp2",
            tr_later("Electronics temperature 2"),
            Unit::Celsius,
            s.temperatures_centidegrees[1].map(i64::from),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::leakshield(serial);
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> + use<> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
}

struct Reader {
    found: Found,
    hid: Option<Hidraw>,
    status: Option<Status>,
    last: Instant,
    problem: String,
    listed: bool,
    feeder: Feeder,
}

impl Reader {
    fn new(found: &Found) -> Self {
        Self {
            found: found.clone(),
            hid: None,
            status: None,
            last: Instant::now(),
            problem: tr("Waiting for the first LEAKSHIELD status report."),
            listed: false,
            feeder: Feeder::default(),
        }
    }

    fn open(&mut self) {
        if self.hid.is_some() {
            return;
        }
        let Some(node) = &self.found.node else {
            self.problem = tr("The LEAKSHIELD has no hidraw device file.");
            return;
        };
        match Hidraw::open_read_only_nonblocking(node) {
            Ok(hid) => {
                self.hid = Some(hid);
                self.last = Instant::now();
            }
            Err(error) => {
                self.problem =
                    hidraw::open_refused(node, &error, coldplate_ipc::udev::how_to_install_briefly)
            }
        }
    }

    fn read(&mut self, now: Instant) -> Result<(), String> {
        let Some(hid) = self.hid.as_ref() else {
            return Ok(());
        };
        for _ in 0..64 {
            let report = match hid.read_input_report(Duration::ZERO) {
                Ok(Some(report)) if !report.is_empty() => report,
                Ok(Some(_)) => {
                    self.hid = None;
                    return Err(tr("The LEAKSHIELD disconnected."));
                }
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    self.hid = None;
                    return Err(trf("Cannot read the LEAKSHIELD. {0}", &[&error]));
                }
            };
            if report.first() != Some(&STATUS_REPORT_ID) {
                continue;
            }
            let status = Status::parse(&report).map_err(|e| e.to_string())?;
            LeakShield::confirm(Some(&self.found.serial), &status)?;
            if self
                .status
                .as_ref()
                .is_some_and(|s| s.firmware != status.firmware)
            {
                self.feeder = Feeder::default();
            }
            self.status = Some(status);
            self.last = now;
            self.listed = true;
            self.problem.clear();
        }
        if now.saturating_duration_since(self.last) > STALE {
            return Err(tr("The LEAKSHIELD has stopped sending status reports."));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Watch {
    readers: BTreeMap<String, Reader>,
    problems: BTreeMap<String, String>,
    listed: Vec<String>,
}

impl Watch {
    pub fn look(&mut self, nodes: &[Found], devices: &[Found], on: bool) -> bool {
        let mut old = std::mem::take(&mut self.readers);
        self.problems.clear();
        for device in devices
            .iter()
            .filter(|d| on && d.product_id == USB_PRODUCT_ID)
        {
            let serial = &device.serial;
            let found = match LeakShield::select(nodes, Some(serial)) {
                Ok(found) => found,
                Err(message) => {
                    self.problems.insert(serial.clone(), message);
                    continue;
                }
            };
            let mut reader = old
                .remove(serial)
                .filter(|reader| reader.found == *found)
                .unwrap_or_else(|| Reader::new(found));
            reader.open();
            self.readers.insert(serial.clone(), reader);
        }
        let listed: Vec<_> = self
            .readers
            .iter()
            .filter(|(_, r)| r.listed)
            .map(|(serial, _)| serial.clone())
            .collect();
        if self.listed == listed {
            return false;
        }
        self.listed = listed;
        true
    }

    pub fn problem(&self, serial: &str) -> String {
        self.readers
            .get(serial)
            .map(|r| &r.problem)
            .or_else(|| self.problems.get(serial))
            .cloned()
            .unwrap_or_default()
    }

    pub fn feed(&self, serial: &str) -> Option<Feed> {
        self.readers.get(serial)?.feeder.state()
    }

    pub fn change(
        &mut self,
        session: &Session,
        serial: &str,
        revision: u64,
        sources: Option<Sources>,
    ) -> Result<(), String> {
        let reader = self.readers.get_mut(serial).ok_or_else(feed::changed)?;
        if sources.is_some() {
            reader
                .feeder
                .invalidate(reader.status.as_ref(), reader.last);
        }
        reader.feeder.change(session, revision, sources)
    }

    pub fn feed_sample(
        &mut self,
        session: &Session,
        time: u64,
        quadros: &crate::quadro::Watch,
        host: &[crate::host::HostSensor],
    ) -> bool {
        if self.readers.is_empty() {
            return false;
        }
        let mut inputs = session.leak_inputs(|serial| quadros.target(serial).is_some());
        inputs.retain(|input| {
            !input.id.starts_with("host/hwmon/")
                || host.iter().any(|sensor| {
                    input.id.strip_prefix("host/") == Some(&sensor.id)
                        && sensor.still_on_usb(&input.serial)
                })
        });
        let mut changed = false;
        for reader in self.readers.values_mut() {
            let before = reader.feeder.state();
            if !session.leak_enabled() {
                reader.feeder = Feeder::default();
            } else if let Err(message) = reader.feeder.step(
                session,
                &inputs,
                &reader.found,
                reader.status.as_ref(),
                reader.last,
                time,
            ) {
                reader.feeder.stop(session, message);
            }
            changed |= before != reader.feeder.state();
        }
        changed
    }

    pub fn invalidate(&mut self) {
        for reader in self.readers.values_mut() {
            reader.status = None;
            reader.hid = None;
            reader.feeder = Feeder::default();
            reader.problem = tr("Waiting for the first LEAKSHIELD status report.");
        }
    }

    pub fn check(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for reader in self.readers.values_mut() {
            let previous = reader.problem.clone();
            let revision = reader.feeder.revision();
            if let Err(message) = reader.read(now) {
                reader.status = None;
                reader.problem = message;
            }
            reader
                .feeder
                .invalidate(reader.status.as_ref(), reader.last);
            changed |= previous != reader.problem || revision != reader.feeder.revision();
        }
        changed
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn sample(&self, host: &mut Vec<Option<i64>>) {
        for reader in self
            .listed
            .iter()
            .filter_map(|serial| self.readers.get(serial))
        {
            host.extend(values(
                reader
                    .status
                    .as_ref()
                    .filter(|_| reader.last.elapsed() <= STALE),
            ));
        }
    }
}
