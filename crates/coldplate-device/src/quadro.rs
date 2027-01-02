use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_proto::quadro::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_REPORT_ID, Settings, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};

use crate::error::{Error, Written, check_stored};
use crate::hidraw::{self, Hidraw};
use crate::usbfs;

pub use crate::octo::SAVE_DELAY;

const READ_BACK_DELAY: Duration = Duration::from_millis(500);
const PAUSE_AFTER_REFUSAL: Duration = Duration::from_secs(1);

pub struct Quadro {
    hid: Hidraw,
}

pub struct Monitor(Hidraw);

pub struct Feed(usbfs::Interface);

impl Feed {
    pub fn claim(found: &hidraw::Found) -> io::Result<Self> {
        let gone = || io::Error::from(io::ErrorKind::NotConnected);
        let node = found.node.as_ref().ok_or_else(gone)?;
        let path = usbfs::node_of_hidraw(node)?;
        let interface = usbfs::Interface::claim(&path, 0)?;
        let nodes = hidraw::nodes(USB_VENDOR_ID)?;
        let mut matches = nodes
            .iter()
            .filter(|d| d.product_id == USB_PRODUCT_ID && d.serial == found.serial);
        if found.serial.is_empty()
            || matches.next() != Some(found)
            || matches.next().is_some()
            || usbfs::node_of_hidraw(node)? != path
        {
            return Err(gone());
        }
        Ok(Self(interface))
    }

    pub fn send(&self, values: &coldplate_proto::quadro::SoftwareValues) -> io::Result<()> {
        let packet = coldplate_proto::quadro::software_sensor_packet(values);
        self.0.bulk_out(0x02, &packet, Duration::from_millis(100))
    }

    pub fn send_overrides(&self, overrides: &coldplate_proto::quadro::Overrides) -> io::Result<()> {
        let packet = coldplate_proto::quadro::override_packet(overrides);
        self.0.bulk_out(0x02, &packet, Duration::from_millis(100))
    }
}

impl Monitor {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let hid =
            Hidraw::open_read_only_nonblocking(path)?.with_pause_after_refusal(PAUSE_AFTER_REFUSAL);
        hid.reserve()?;
        Ok(Self(hid))
    }

    pub fn next_report(&self) -> io::Result<Option<Vec<u8>>> {
        self.0.read_input_report(Duration::ZERO)
    }

    pub fn settings(&self) -> Result<Settings, Error> {
        let report = self
            .0
            .get_feature_report_if_idle(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?;
        Ok(Settings::from_report(&report)?)
    }

    pub fn names(&self) -> Result<Names, Error> {
        let report = self
            .0
            .get_feature_report_if_idle(NAMES_REPORT_ID, NAMES_REPORT_LEN)?;
        Ok(Names::from_report(&report)?)
    }
}

impl Quadro {
    pub fn find() -> io::Result<Vec<PathBuf>> {
        hidraw::find(USB_VENDOR_ID, USB_PRODUCT_ID)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?.with_pause_after_refusal(PAUSE_AFTER_REFUSAL),
        })
    }

    pub fn open_read_write(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_direct(path)?.with_pause_after_refusal(PAUSE_AFTER_REFUSAL),
        })
    }

    pub fn open_for_service(path: impl Into<PathBuf>, write: bool) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_for_service(path, write)?
                .with_pause_after_refusal(PAUSE_AFTER_REFUSAL),
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.hid.read_input_report(left)? {
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => return Ok(report),
                Some(_) => {}
                None => break,
            }
        }
        Err(Error::NoStatus("QUADRO"))
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Ok(Status::parse(&self.read_status_report(timeout)?)?)
    }

    pub fn still_connected(&mut self, expected: &Status) -> Result<bool, Error> {
        self.still(|status| status.same_session(expected))
    }

    pub fn still(&mut self, expected: impl Fn(&Status) -> bool) -> Result<bool, Error> {
        if !expected(&self.read_status(Duration::from_secs(3))?) {
            return Ok(false);
        }
        for _ in 0..64 {
            let Some(report) = self.hid.read_input_report(Duration::ZERO)? else {
                return Ok(true);
            };
            if report.is_empty()
                || (report.first() == Some(&STATUS_REPORT_ID)
                    && !expected(&Status::parse(&report)?))
            {
                return Ok(false);
            }
        }
        Ok(false)
    }

    pub fn read_settings_report(&self) -> io::Result<Vec<u8>> {
        self.hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Ok(Settings::from_report(&self.read_settings_report()?)?)
    }

    pub fn write_settings(&self, settings: &Settings) -> Result<(), Error> {
        self.hid.set_feature_report(settings.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_settings()?;
        check_stored(Written::Settings, settings.as_report(), stored.as_report())?;
        Ok(())
    }

    pub fn save(&self) -> Result<(), Error> {
        const _: () = assert!(matches!(
            coldplate_proto::quadro::SAVE_KIND,
            coldplate_proto::hid_descriptor::ReportKind::Feature
        ));
        Ok(self.hid.set_feature_report(&SAVE_REPORT)?)
    }

    pub fn read_names_report(&self) -> io::Result<Vec<u8>> {
        self.hid
            .get_feature_report(NAMES_REPORT_ID, NAMES_REPORT_LEN)
    }

    pub fn read_names(&self) -> Result<Names, Error> {
        Ok(Names::from_report(&self.read_names_report()?)?)
    }

    pub fn write_names(&self, names: &Names) -> Result<(), Error> {
        self.hid.set_feature_report(names.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_names()?;
        check_stored(Written::Names, names.as_report(), stored.as_report())?;
        Ok(())
    }
}
