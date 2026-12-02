use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_proto::highflow::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, ParseError, SAVE_REPORT, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_REPORT_ID, Settings, SettingsError, Status, USB_PRODUCT_ID,
    USB_VENDOR_ID, VOLUME_RESET_REPORT,
};
use coldplate_proto::octo::NamesError;

use crate::hidraw::{self, Hidraw};

pub const SAVE_DELAY: Duration = Duration::from_millis(3800);

const READ_BACK_DELAY: Duration = Duration::from_millis(500);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    NoStatus,
    Status(ParseError),
    Settings(SettingsError),
    Names(NamesError),
    NotStored {
        report: Written,
        differing_bytes: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    Settings,
    Names,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::NoStatus => f.write_str("the high flow NEXT sent no status report in time"),
            Self::Status(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::Names(error) => write!(f, "{error}"),
            Self::NotStored {
                report,
                differing_bytes,
            } => write!(
                f,
                "the device did not take the {} as sent: {differing_bytes} bytes read back \
                 differently",
                match report {
                    Written::Settings => "settings",
                    Written::Names => "names",
                }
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

pub struct HighFlow {
    hid: Hidraw,
}

impl HighFlow {
    pub fn find() -> io::Result<Vec<PathBuf>> {
        hidraw::find(USB_VENDOR_ID, USB_PRODUCT_ID)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn open_read_write(path: impl Into<PathBuf>) -> io::Result<Self> {
        let hid = Hidraw::open_read_write(path)?;
        hid.hold()?;
        Ok(Self { hid })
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
        check_stored(Written::Settings, settings.as_report(), stored.as_report())
    }

    pub fn read_names(&self) -> Result<Names, Error> {
        let report = self
            .hid
            .get_feature_report(NAMES_REPORT_ID, NAMES_REPORT_LEN)?;
        Names::from_report(&report).map_err(Error::Names)
    }

    pub fn write_names(&self, names: &Names) -> Result<(), Error> {
        self.hid.set_feature_report(names.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_names()?;
        check_stored(Written::Names, names.as_report(), stored.as_report())
    }

    pub fn save(&mut self) -> Result<(), Error> {
        Ok(self.hid.write_output_report(&SAVE_REPORT)?)
    }

    pub fn reset_volume(&mut self) -> Result<(), Error> {
        Ok(self.hid.write_output_report(&VOLUME_RESET_REPORT)?)
    }
}

fn check_stored(report: Written, sent: &[u8], stored: &[u8]) -> Result<(), Error> {
    let differing_bytes = sent.iter().zip(stored).filter(|(a, b)| a != b).count();
    if differing_bytes == 0 {
        Ok(())
    } else {
        Err(Error::NotStored {
            report,
            differing_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_that_reads_back_differently_is_an_error_naming_how_much() {
        assert!(check_stored(Written::Names, &[1, 2, 3], &[1, 2, 3]).is_ok());
        match check_stored(Written::Settings, &[1, 2, 3, 4], &[1, 9, 3, 8]) {
            Err(Error::NotStored {
                report: Written::Settings,
                differing_bytes: 2,
            }) => {}
            other => panic!("unexpected result: {other:?}"),
        }
    }
}
