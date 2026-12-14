use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::trn;
use coldplate_proto::quadro::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, NamesError, ParseError, SAVE_REPORT,
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, Settings, SettingsError, Status,
    USB_PRODUCT_ID, USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};
use crate::usbfs;

pub use crate::octo::SAVE_DELAY;

const READ_BACK_DELAY: Duration = Duration::from_millis(500);
const PAUSE_AFTER_REFUSAL: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    NoStatus,
    Status(ParseError),
    Settings(SettingsError),
    Names(NamesError),
    NotStored { differing_bytes: usize },
    NamesNotStored { differing_bytes: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::NoStatus => f.write_str("the QUADRO sent no status report in time"),
            Self::Status(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::Names(error) => write!(f, "{error}"),
            Self::NotStored { differing_bytes } => write!(
                f,
                "the QUADRO did not take the settings as sent: {differing_bytes} bytes read back \
                 differently"
            ),
            Self::NamesNotStored { differing_bytes } => f.write_str(&trn(
                "the device did not take the names as sent: {n} byte reads back differently",
                "the device did not take the names as sent: {n} bytes read back differently",
                *differing_bytes,
                &[],
            )),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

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
        Settings::from_report(&report).map_err(Error::Settings)
    }

    pub fn names(&self) -> Result<Names, Error> {
        let report = self
            .0
            .get_feature_report_if_idle(NAMES_REPORT_ID, NAMES_REPORT_LEN)?;
        Names::from_report(&report).map_err(Error::Names)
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
        Err(Error::NoStatus)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Status::parse(&self.read_status_report(timeout)?).map_err(Error::Status)
    }

    pub fn still_connected(&mut self, expected: &Status) -> Result<bool, Error> {
        if !self
            .read_status(Duration::from_secs(3))?
            .same_session(expected)
        {
            return Ok(false);
        }
        for _ in 0..64 {
            let Some(report) = self.hid.read_input_report(Duration::ZERO)? else {
                return Ok(true);
            };
            if report.is_empty()
                || (report.first() == Some(&STATUS_REPORT_ID)
                    && !Status::parse(&report)
                        .map_err(Error::Status)?
                        .same_session(expected))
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
        Settings::from_report(&self.read_settings_report()?).map_err(Error::Settings)
    }

    pub fn write_settings(&self, settings: &Settings) -> Result<(), Error> {
        self.hid.set_feature_report(settings.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_settings()?;
        check_stored(settings.as_report(), stored.as_report())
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
        Names::from_report(&self.read_names_report()?).map_err(Error::Names)
    }

    pub fn write_names(&self, names: &Names) -> Result<(), Error> {
        self.hid.set_feature_report(names.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_names()?;
        match check_stored(names.as_report(), stored.as_report()) {
            Err(Error::NotStored { differing_bytes }) => {
                Err(Error::NamesNotStored { differing_bytes })
            }
            result => result,
        }
    }
}

fn check_stored(sent: &[u8], stored: &[u8]) -> Result<(), Error> {
    let differing_bytes = sent.iter().zip(stored).filter(|(a, b)| a != b).count();
    if differing_bytes == 0 {
        Ok(())
    } else {
        Err(Error::NotStored { differing_bytes })
    }
}
