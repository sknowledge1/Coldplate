use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_proto::quadro::{
    ParseError, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, Settings,
    SettingsError, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};

pub use crate::octo::SAVE_DELAY;

const READ_BACK_DELAY: Duration = Duration::from_millis(150);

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
            Self::NoStatus => f.write_str("the QUADRO sent no status report in time"),
            Self::Status(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::NotStored { differing_bytes } => write!(
                f,
                "the QUADRO did not take the settings as sent: {differing_bytes} bytes read back \
                 differently"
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

pub struct Quadro {
    hid: Hidraw,
}

impl Quadro {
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
            hid: Hidraw::open_read_write(path)?,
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

    // open-aqua sends the save as a feature report; the OCTO's own software uses an output report.
    pub fn save(&self) -> Result<(), Error> {
        Ok(self.hid.set_feature_report(&SAVE_REPORT)?)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_report_that_reads_back_differently_is_not_stored() {
        assert!(check_stored(&[3, 1, 2], &[3, 1, 2]).is_ok());
        assert!(matches!(
            check_stored(&[3, 1, 2, 4], &[3, 9, 2, 8]),
            Err(Error::NotStored { differing_bytes: 2 })
        ));
    }
}
