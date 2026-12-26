use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found, Hidraw};
use coldplate_ipc::i18n::trf;

pub(crate) const STALE: Duration = Duration::from_secs(10);
pub(crate) const REPORTS_AT_ONCE: usize = 64;
const FEED_AGE: Duration = Duration::from_secs(3);

pub(crate) trait Report: Sized {
    type Feeder: Default;
    type Input: Input<Self>;
    const STALE: Duration = STALE;
    const PRODUCT: u16;
    const NAME: &'static str;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String>;
    fn firmware(&self) -> u16;
}

pub(crate) trait InputReport: Report<Input = Hidraw> {
    const ID: u8;
    fn decode(report: &[u8], serial: &str) -> Result<Self, String>;
}

pub(crate) trait Input<R: Report>: Sized {
    fn open(found: &Found) -> Result<Self, String>;
    fn read(reader: &mut Reader<R>, now: Instant) -> Result<(), String>;
}

pub(crate) struct Reader<R: Report> {
    pub found: Found,
    pub input: Option<R::Input>,
    pub status: Option<R>,
    pub last: Instant,
    pub fresh: bool,
    feed_gap: bool,
    problem: String,
    listed: bool,
    pub feeder: R::Feeder,
}

impl<R: Report> Reader<R> {
    pub fn current(&self) -> Option<&R> {
        self.status
            .as_ref()
            .filter(|_| self.last.elapsed() <= R::STALE)
    }

    fn new(found: &Found) -> Self {
        Self {
            found: found.clone(),
            input: None,
            status: None,
            last: Instant::now(),
            problem: trf("Waiting for the first status report from {0}.", &[&R::NAME]),
            listed: false,
            fresh: false,
            feed_gap: true,
            feeder: R::Feeder::default(),
        }
    }

    fn open(&mut self) {
        if self.input.is_some() {
            return;
        }
        match R::Input::open(&self.found) {
            Ok(input) => {
                self.input = Some(input);
                self.last = Instant::now();
            }
            Err(error) => self.problem = error,
        }
    }

    pub fn accept(&mut self, status: R, now: Instant) {
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.firmware() != status.firmware())
        {
            self.feeder = R::Feeder::default();
            self.feed_gap = true;
        }
        self.status = Some(status);
        self.last = now;
        self.listed = true;
        self.fresh = true;
        self.problem.clear();
    }

    fn read(&mut self, now: Instant) -> Result<(), String> {
        if self.input.is_none() {
            return Ok(());
        }
        if self.status.is_some() && now.saturating_duration_since(self.last) > FEED_AGE {
            self.feed_gap = true;
        }
        R::Input::read(self, now)?;
        if now.saturating_duration_since(self.last) > R::STALE {
            return Err(trf("{0} has stopped sending status reports.", &[&R::NAME]));
        }
        Ok(())
    }
}

pub(crate) fn open_read_only(found: &Found, name: &str) -> Result<Hidraw, String> {
    let node = found
        .node
        .as_deref()
        .ok_or_else(|| trf("{0} has no hidraw device file.", &[&name]))?;
    Hidraw::open_read_only_nonblocking(node)
        .and_then(|hid| hid.reserve().map(|()| hid))
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

pub(crate) fn next_report(
    input: &mut Option<Hidraw>,
    name: &str,
) -> Result<Option<Vec<u8>>, String> {
    let Some(hid) = input else {
        return Ok(None);
    };
    match hid.read_input_report(Duration::ZERO) {
        Ok(Some(report)) if !report.is_empty() => Ok(Some(report)),
        Ok(Some(_)) => {
            *input = None;
            Err(trf("{0} disconnected.", &[&name]))
        }
        Ok(None) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => {
            *input = None;
            Err(trf("Cannot read {0}. {1}", &[&name, &error]))
        }
    }
}

impl<R: InputReport> Input<R> for Hidraw {
    fn open(found: &Found) -> Result<Self, String> {
        open_read_only(found, R::NAME)
    }

    fn read(reader: &mut Reader<R>, now: Instant) -> Result<(), String> {
        for _ in 0..REPORTS_AT_ONCE {
            let Some(report) = next_report(&mut reader.input, R::NAME)? else {
                break;
            };
            if report.first() != Some(&R::ID) {
                continue;
            }
            let status = R::decode(&report, &reader.found.serial)?;
            reader.accept(status, now);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Watch<R: Report> {
    pub readers: BTreeMap<String, Reader<R>>,
    problems: BTreeMap<String, String>,
    pub listed: Vec<String>,
}

impl<R: Report> Watch<R> {
    pub fn look(&mut self, nodes: &[Found], devices: &[Found], on: bool) -> bool {
        let mut old = std::mem::take(&mut self.readers);
        self.problems.clear();
        for device in devices.iter().filter(|d| on && d.product_id == R::PRODUCT) {
            let serial = &device.serial;
            let found = match R::select(nodes, serial) {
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

    pub fn fresh_for_feed(&self, product: u16, serial: &str) -> bool {
        product == R::PRODUCT
            && self.readers.get(serial).is_some_and(|r| {
                !r.feed_gap
                    && r.last.elapsed() <= FEED_AGE
                    && r.status
                        .as_ref()
                        .is_some_and(|s| s.firmware() >= coldplate_proto::versions::FIRST_RUNNING)
            })
    }

    pub fn feed_sampled(&mut self) {
        for reader in self.readers.values_mut() {
            reader.feed_gap = false;
        }
    }

    pub fn problem(&self, serial: &str) -> String {
        self.readers
            .get(serial)
            .map(|r| &r.problem)
            .or_else(|| self.problems.get(serial))
            .cloned()
            .unwrap_or_default()
    }

    pub fn invalidate(&mut self) {
        for reader in self.readers.values_mut() {
            let listed = reader.listed;
            *reader = Reader::new(&reader.found);
            reader.listed = listed;
        }
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for reader in self.readers.values_mut() {
            let previous = reader.problem.clone();
            let firmware = reader.status.as_ref().map(Report::firmware);
            if let Err(message) = reader.read(now) {
                reader.status = None;
                reader.feed_gap = true;
                reader.problem = message;
            }
            changed |= previous != reader.problem
                || firmware != reader.status.as_ref().map(Report::firmware);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::PathBuf;

    use coldplate_device::hidraw::{HeldByColdplate, held_by};
    use coldplate_device::highflow::HighFlow;

    use super::*;

    fn stand_in(name: &str) -> (PathBuf, Found) {
        let path = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        File::create(&path).unwrap();
        let found = Found {
            product_id: coldplate_proto::highflow::USB_PRODUCT_ID,
            name: String::new(),
            serial: "00001-00002".to_owned(),
            driver: String::new(),
            node: Some(path.clone()),
            hid: PathBuf::new(),
            usb_interface: String::new(),
        };
        (path, found)
    }

    #[test]
    fn a_monitored_meter_refuses_direct_writes_until_monitoring_stops() {
        let _no_program_starts = crate::PROGRAM_STARTS.read().unwrap();
        let (path, found) = stand_in("monitored-meter");
        let nodes = [found];
        let mut watch = Watch::<coldplate_proto::highflow::Status>::default();
        watch.look(&nodes, &nodes, true);
        assert!(watch.readers.values().all(|reader| reader.input.is_some()));
        let refused = HighFlow::open_read_write(&path).err().unwrap();
        assert_eq!(held_by(&refused), Some(HeldByColdplate::Service));
        watch.look(&nodes, &nodes, false);
        drop(HighFlow::open_read_write(&path).unwrap());
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_meter_held_by_a_direct_writer_is_not_monitored() {
        let _no_program_starts = crate::PROGRAM_STARTS.read().unwrap();
        let (path, found) = stand_in("meter-held-directly");
        let nodes = [found];
        let held = HighFlow::open_read_write(&path).unwrap();
        let mut watch = Watch::<coldplate_proto::highflow::Status>::default();
        watch.look(&nodes, &nodes, true);
        assert!(watch.readers.values().all(|reader| reader.input.is_none()));
        drop(held);
        watch.look(&nodes, &nodes, true);
        assert!(watch.readers.values().all(|reader| reader.input.is_some()));
        fs::remove_file(&path).unwrap();
    }
}
