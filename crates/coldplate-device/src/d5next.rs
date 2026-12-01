use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use coldplate_proto::d5next::{
    ReportError, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings, Status, USB_PRODUCT_ID,
    USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    NoStatus,
    Report(ReportError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::NoStatus => f.write_str("the D5 NEXT sent no status report in time"),
            Self::Report(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct D5Next {
    hid: Hidraw,
}

impl D5Next {
    pub fn find() -> io::Result<Vec<PathBuf>> {
        hidraw::find(USB_VENDOR_ID, USB_PRODUCT_ID)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        self.hid.read_input_report(timeout)?.ok_or(Error::NoStatus)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Status::parse(&self.read_status_report(timeout)?).map_err(Error::Report)
    }

    pub fn read_settings_report(&self) -> Result<Vec<u8>, Error> {
        Ok(self
            .hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Settings::from_report(&self.read_settings_report()?).map_err(Error::Report)
    }
}
