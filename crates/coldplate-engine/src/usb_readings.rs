use std::collections::BTreeMap;
use std::io;
use std::time::{Duration, Instant};

use coldplate_device::hidraw::{self, Found, Hidraw};
use coldplate_ipc::i18n::trf;

const STALE: Duration = Duration::from_secs(10);

pub(crate) trait Report: Sized {
    type Feeder: Default;
    const PRODUCT: u16;
    const NAME: &'static str;
    const ID: u8;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String>;
    fn decode(report: &[u8], serial: &str) -> Result<Self, String>;
    fn firmware(&self) -> u16;
}

pub(crate) struct Reader<R: Report> {
    pub found: Found,
    hid: Option<Hidraw>,
    pub status: Option<R>,
    pub last: Instant,
    pub fresh: bool,
    problem: String,
    listed: bool,
    pub feeder: R::Feeder,
}

impl<R: Report> Reader<R> {
    pub fn current(&self) -> Option<&R> {
        self.status
            .as_ref()
            .filter(|_| self.last.elapsed() <= STALE)
    }

    fn new(found: &Found) -> Self {
        Self {
            found: found.clone(),
            hid: None,
            status: None,
            last: Instant::now(),
            problem: trf("Waiting for the first status report from {0}.", &[&R::NAME]),
            listed: false,
            fresh: false,
            feeder: R::Feeder::default(),
        }
    }

    fn open(&mut self) {
        if self.hid.is_some() {
            return;
        }
        let Some(node) = &self.found.node else {
            self.problem = trf("{0} has no hidraw device file.", &[&R::NAME]);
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
                    return Err(trf("{0} disconnected.", &[&R::NAME]));
                }
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => {
                    self.hid = None;
                    return Err(trf("Cannot read {0}. {1}", &[&R::NAME, &error]));
                }
            };
            if report.first() != Some(&R::ID) {
                continue;
            }
            let status = R::decode(&report, &self.found.serial)?;
            if self
                .status
                .as_ref()
                .is_some_and(|s| s.firmware() != status.firmware())
            {
                self.feeder = R::Feeder::default();
            }
            self.status = Some(status);
            self.last = now;
            self.listed = true;
            self.fresh = true;
            self.problem.clear();
        }
        if now.saturating_duration_since(self.last) > STALE {
            return Err(trf("{0} has stopped sending status reports.", &[&R::NAME]));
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
                reader.problem = message;
            }
            changed |= previous != reader.problem
                || firmware != reader.status.as_ref().map(Report::firmware);
        }
        changed
    }
}
