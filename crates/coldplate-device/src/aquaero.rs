use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquaero::{
    self, FanSpeed, OUTPUT_COUNT, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_REPORT_ID, Settings, SettingsError, Status, USB_INTERFACE, USB_PRODUCT_ID,
    USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};

const READ_BACK_DELAY: Duration = crate::hidraw::CONTROL_SPACING;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Settings(SettingsError),
    NotStored { index: usize, sent: u8, read: u8 },
    NoStatus,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            // i18n: error reason; {0} is an output's number, {1} and {2} bytes such as 0x02
            Self::NotStored { index, sent, read } => f.write_str(&trf(
                "the aquaero did not take the change: output{0} was sent {1} but reads back {2}",
                &[
                    &(index + 1),
                    &format!("{sent:#04x}"),
                    &format!("{read:#04x}"),
                ],
            )),
            // i18n: error reason
            Self::NoStatus => f.write_str(&tr("the aquaero sent no status report in time")),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<SettingsError> for Error {
    fn from(error: SettingsError) -> Self {
        Self::Settings(error)
    }
}

pub struct Aquaero {
    hid: Hidraw,
}

impl Aquaero {
    pub fn find() -> io::Result<Vec<PathBuf>> {
        Ok(hidraw::nodes(USB_VENDOR_ID)?
            .into_iter()
            .filter(|found| {
                found.product_id == USB_PRODUCT_ID
                    && interface_number(&found.usb_interface) == Some(USB_INTERFACE)
            })
            .filter_map(|found| found.node)
            .collect())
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
        Ok(aquaero::check_writable(&descriptor)?)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        let report = self.read_status_report(timeout)?;
        Ok(Status::from_report(&report)?)
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::NoStatus);
            }
            match self.hid.read_input_report(left)? {
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => return Ok(report),
                Some(_) => {}
                None => return Err(Error::NoStatus),
            }
        }
    }

    pub fn read_settings_report(&self) -> io::Result<Vec<u8>> {
        self.hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Ok(Settings::from_report(&self.read_settings_report()?)?)
    }

    pub fn write_settings(&mut self, settings: &Settings) -> Result<Settings, Error> {
        self.check_writable()?;
        self.hid.set_feature_report(settings.as_report())?;
        let saved = self.hid.set_feature_report(&SAVE_REPORT);
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_settings()?;
        check_stored(settings, &stored)?;
        saved?;
        Ok(stored)
    }

    pub fn set_speed(
        &mut self,
        index: usize,
        speed: FanSpeed,
        status_timeout: Duration,
    ) -> Result<(), Error> {
        self.check_writable()?;
        self.read_status(status_timeout)?.writable_model()?;
        let report = aquaero::speed_report(index, speed)?;
        self.hid.write_output_report(&report)?;
        Ok(())
    }
}

fn interface_number(usb_interface: &str) -> Option<u8> {
    let (_, configuration) = usb_interface.rsplit_once(':')?;
    configuration.rsplit_once('.')?.1.parse().ok()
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
    use coldplate_proto::aquaero::{Model, OutputMode};

    use super::*;

    #[test]
    fn a_mode_that_reads_back_differently_is_an_error_naming_the_output() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        let stored = Settings::from_report(&report).unwrap();
        let sent = stored
            .with_modes(&[(2, OutputMode::Pwm)], Model::Aquaero6)
            .unwrap();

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

    #[test]
    fn only_usb_interface_2_is_written_to() {
        assert_eq!(interface_number("1-2:1.2"), Some(2));
        assert_eq!(interface_number("3-1.4:1.0"), Some(0));
        assert_eq!(interface_number("3-1.4"), None);
        assert_eq!(interface_number(""), None);
    }
}
