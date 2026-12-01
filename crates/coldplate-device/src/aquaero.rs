use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use coldplate_proto::aquaero::{
    self, OUTPUT_COUNT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings, SettingsError,
    USB_PRODUCT_ID, USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};

const READ_BACK_DELAY: Duration = Duration::from_millis(150);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Settings(SettingsError),
    NotStored { index: usize, sent: u8, read: u8 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::NotStored { index, sent, read } => write!(
                f,
                "the aquaero did not take the change: output{} was sent {sent:#04x} \
                 but reads back {read:#04x}",
                index + 1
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

pub struct Aquaero {
    hid: Hidraw,
}

impl Aquaero {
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

    pub fn report_descriptor(&self) -> io::Result<Vec<u8>> {
        let name = self.path().file_name().unwrap_or_default();
        fs::read(
            Path::new("/sys/class/hidraw")
                .join(name)
                .join("device/report_descriptor"),
        )
    }

    pub fn check_writable(&self) -> Result<(), Error> {
        let descriptor = self.report_descriptor().unwrap_or_default();
        aquaero::check_writable(&descriptor).map_err(Error::Settings)
    }

    pub fn read_settings_report(&self) -> io::Result<Vec<u8>> {
        self.hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Settings::from_report(&self.read_settings_report()?).map_err(Error::Settings)
    }

    pub fn write_settings(&self, settings: &Settings) -> Result<Settings, Error> {
        self.check_writable()?;
        self.hid.set_feature_report(settings.as_report())?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_settings()?;
        check_stored(settings, &stored)?;
        Ok(stored)
    }
}

fn check_stored(sent: &Settings, stored: &Settings) -> Result<(), Error> {
    for index in 0..OUTPUT_COUNT {
        let (Some(sent), Some(read)) = (sent.mode_byte(index), stored.mode_byte(index)) else {
            continue;
        };
        if sent != read {
            return Err(Error::NotStored { index, sent, read });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use coldplate_proto::aquaero::OutputMode;

    use super::*;

    #[test]
    fn a_mode_that_reads_back_differently_is_an_error_naming_the_output() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        let stored = Settings::from_report(&report).unwrap();
        let sent = stored.with_modes(&[(2, OutputMode::Pwm)]).unwrap();

        assert!(check_stored(&sent, &sent).is_ok());
        match check_stored(&sent, &stored) {
            Err(Error::NotStored {
                index: 2,
                sent: 0x02,
                read: 0x00,
            }) => {}
            other => panic!("unexpected result: {other:?}"),
        }
    }
}
