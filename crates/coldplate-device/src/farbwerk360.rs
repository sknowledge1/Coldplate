use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::tr;
use coldplate_proto::farbwerk360::{
    SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN,
    Settings, SettingsError, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::octo::ParseError;
use coldplate_proto::versions::{Look, of_firmware};

use crate::hidraw::{self, Hidraw};

pub const SAVE_DELAY: Duration = crate::octo::SAVE_DELAY;

const READ_BACK_DELAY: Duration = crate::hidraw::CONTROL_SPACING;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    NoStatus,
    Status(ParseError),
    Settings(SettingsError),
    NotStored { differing_bytes: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::NoStatus => f.write_str("the farbwerk 360 sent no status report in time"),
            Self::Status(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::NotStored { differing_bytes } => write!(
                f,
                "the device did not take the settings as sent: {differing_bytes} bytes read \
                 back differently"
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct Farbwerk360 {
    hid: Hidraw,
}

impl Farbwerk360 {
    pub fn selected(serial: Option<&str>) -> Result<hidraw::Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    pub fn select<'a>(
        nodes: &'a [hidraw::Found],
        serial: Option<&str>,
    ) -> Result<&'a hidraw::Found, String> {
        let mut nodes = nodes
            .iter()
            .filter(|f| f.product_id == USB_PRODUCT_ID && serial.is_none_or(|s| f.serial == s));
        let found = nodes
            .next()
            .ok_or_else(|| tr("No matching farbwerk 360 is connected."))?;
        if serial == Some("") || nodes.next().is_some() {
            return Err(if serial.is_none() {
                tr(
                    "Several lighting controllers are connected. Choose one with coldplatectl farbwerk360 --serial NUMBER.",
                )
            } else {
                tr("Coldplate needs a unique USB serial number to tell this farbwerk 360 apart.")
            });
        }
        Ok(found)
    }

    pub fn verified_status(
        &mut self,
        found: &hidraw::Found,
        timeout: Duration,
    ) -> Result<Status, String> {
        let status = self
            .read_status(timeout)
            .map_err(|error| error.to_string())?;
        Self::check_identity(&found.serial, &status)?;
        if found.node.as_deref() != Some(self.path())
            || Self::selected(Some(&found.serial))? != *found
        {
            return Err(tr("The selected farbwerk 360 has changed. Read it again."));
        }
        Ok(status)
    }

    pub fn check_identity(serial: &str, status: &Status) -> Result<(), String> {
        let (first, second) = status.serial;
        if serial != format!("{first:05}-{second:05}")
            || !matches!(of_firmware(status.firmware), Look::Running(_))
        {
            return Err(tr(
                "The farbwerk 360 did not confirm its USB serial number and running firmware.",
            ));
        }
        Ok(())
    }

    pub fn find() -> io::Result<Vec<PathBuf>> {
        hidraw::find(USB_VENDOR_ID, USB_PRODUCT_ID)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn open_read_write(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_direct(path)?,
        })
    }

    pub fn open_for_service(path: impl Into<PathBuf>, write: bool) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_for_service(path, write)?,
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Some(report) = self.hid.read_input_report(left)? else {
                break;
            };
            if report.first() == Some(&STATUS_REPORT_ID) && report.len() >= STATUS_REPORT_MIN_LEN {
                return Ok(report);
            }
        }
        Err(Error::NoStatus)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Status::parse(&self.read_status_report(timeout)?).map_err(Error::Status)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        let report = self
            .hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?;
        Settings::from_report(&report).map_err(Error::Settings)
    }

    pub fn write_settings(&self, settings: &Settings) -> Result<(), Error> {
        self.hid.set_feature_report(settings.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_settings()?;
        check_stored(settings.as_report(), stored.as_report())
    }

    pub fn save(&mut self) -> Result<(), Error> {
        const _: () = assert!(matches!(
            coldplate_proto::farbwerk360::SAVE_KIND,
            coldplate_proto::hid_descriptor::ReportKind::Output
        ));
        Ok(self.hid.write_output_report(&SAVE_REPORT)?)
    }
}

fn check_stored(sent: &[u8], stored: &[u8]) -> Result<(), Error> {
    match sent.iter().zip(stored).filter(|(a, b)| a != b).count() {
        0 => Ok(()),
        differing_bytes => Err(Error::NotStored { differing_bytes }),
    }
}
