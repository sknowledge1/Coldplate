use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquaero::{
    self, ControlReport, FanSpeed, OUTPUT_COUNT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_REPORT_ID, Settings, SettingsError, Status, Transport, USB_INTERFACE, USB_PRODUCT_ID,
    USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};

const READ_BACK_DELAY: Duration = crate::hidraw::CONTROL_SPACING;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    Sent,
    Refused,
    Skipped,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Settings(SettingsError),
    NotStored {
        index: usize,
        sent: u8,
        read: u8,
        save: Save,
    },
    NotReadBack {
        reason: Box<Error>,
        save: Save,
    },
    NotSaved {
        reason: io::Error,
    },
    NoStatus,
    NotSent(Box<Error>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::NotStored {
                index,
                sent,
                read,
                save,
            } => {
                // i18n: error reason; {0} is an output's number, {1} and {2} bytes such as 0x02
                let mut text = trf(
                    "the aquaero did not take the change: output{0} was sent {1} but reads back {2}.",
                    &[
                        &(index + 1),
                        &format!("{sent:#04x}"),
                        &format!("{read:#04x}"),
                    ],
                );
                text.push(' ');
                text.push_str(&match save {
                    // i18n: error reason, after "the aquaero did not take the change"
                    Save::Sent => tr("Report 0x06 had already been sent"),
                    // i18n: error reason, after "the aquaero did not take the change"
                    Save::Refused => tr("Report 0x06 was refused too"),
                    // i18n: error reason, after "the aquaero did not take the change"; --no-save is an option
                    Save::Skipped => tr("Report 0x06 was not sent, as --no-save asks"),
                });
                f.write_str(&text)
            }
            Self::NotReadBack {
                reason,
                save: Save::Sent,
            } => {
                // i18n: error reason; {0} is the reason; `coldplatectl aquaero get` is a command
                f.write_str(&trf(
                    "report 0x0b was written and report 0x06 sent, but the aquaero could not be read afterwards: {0}. Check with `coldplatectl aquaero get`",
                    &[reason],
                ))
            }
            Self::NotReadBack {
                reason,
                save: Save::Refused,
            } => {
                // i18n: error reason; {0} is the reason; `coldplatectl aquaero get` is a command
                f.write_str(&trf(
                    "report 0x0b was written, but report 0x06 was refused and the aquaero could not be read afterwards: {0}. Check with `coldplatectl aquaero get`",
                    &[reason],
                ))
            }
            Self::NotReadBack {
                reason,
                save: Save::Skipped,
            } => {
                // i18n: error reason; {0} is the reason; `coldplatectl aquaero get` is a command
                f.write_str(&trf(
                    "report 0x0b was written without report 0x06, but the aquaero could not be read afterwards: {0}. Check with `coldplatectl aquaero get`",
                    &[reason],
                ))
            }
            // i18n: error reason; {0} is the reason
            Self::NotSaved { reason } => f.write_str(&trf(
                "the aquaero took the change, but refused report 0x06, which most likely saves it: {0}. The change may be lost at a power loss",
                &[reason],
            )),
            // i18n: error reason
            Self::NoStatus => f.write_str(&tr("the aquaero sent no status report in time")),
            Self::NotSent(reason) => write!(f, "{reason}"),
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

fn reachable() -> io::Result<Vec<hidraw::Found>> {
    Ok(hidraw::nodes(USB_VENDOR_ID)?
        .into_iter()
        .filter(|found| {
            found.product_id == USB_PRODUCT_ID
                && interface_number(&found.usb_interface) == Some(USB_INTERFACE)
                && found.node.is_some()
        })
        .collect())
}

fn read_status_report(hid: &mut Hidraw, timeout: Duration) -> Result<Vec<u8>, Error> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::NoStatus);
        }
        match hid.read_input_report(left)? {
            Some(report) if report.first() == Some(&STATUS_REPORT_ID) => return Ok(report),
            Some(_) => {}
            None => return Err(Error::NoStatus),
        }
    }
}

pub struct AquaeroListener {
    hid: Hidraw,
}

impl AquaeroListener {
    pub fn find() -> io::Result<Option<(PathBuf, String)>> {
        Ok(reachable()?
            .into_iter()
            .filter_map(|found| Some((found.serial, found.node?)))
            .min()
            .map(|(serial, node)| (node, serial)))
    }

    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        read_status_report(&mut self.hid, timeout)
    }
}

impl Aquaero {
    pub fn find() -> io::Result<Vec<PathBuf>> {
        Ok(reachable()?
            .into_iter()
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
        self.hid.report_descriptor()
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
        read_status_report(&mut self.hid, timeout)
    }

    pub fn read_settings_report(&self) -> io::Result<Vec<u8>> {
        self.hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Ok(Settings::from_report(&self.read_settings_report()?)?)
    }

    pub fn write_settings(
        &mut self,
        settings: &Settings,
        save: bool,
        status_timeout: Duration,
    ) -> Result<Settings, Error> {
        self.check_before_write(status_timeout)
            .map_err(|reason| Error::NotSent(Box::new(reason)))?;
        self.hid.set_feature_report(settings.as_report())?;
        let saved = ControlReport::after_write(save).map(|report| self.send(&report));
        let save = match &saved {
            Some(Ok(())) => Save::Sent,
            Some(Err(_)) => Save::Refused,
            None => Save::Skipped,
        };
        thread::sleep(READ_BACK_DELAY);
        let stored = self.read_settings().map_err(|reason| Error::NotReadBack {
            reason: Box::new(reason),
            save,
        })?;
        check_stored(settings, &stored, save)?;
        if let Some(saved) = saved {
            saved.map_err(|reason| Error::NotSaved { reason })?;
        }
        Ok(stored)
    }

    pub fn set_speed(
        &mut self,
        index: usize,
        speed: FanSpeed,
        status_timeout: Duration,
    ) -> Result<(), Error> {
        self.check_before_write(status_timeout)?;
        let report = ControlReport::speed(index, speed)?;
        Ok(self.send(&report)?)
    }

    fn check_before_write(&mut self, status_timeout: Duration) -> Result<(), Error> {
        self.check_writable()?;
        self.read_status(status_timeout)?.writable_model()?;
        Ok(())
    }

    fn send(&mut self, report: &ControlReport) -> io::Result<()> {
        match report.transport() {
            Transport::Feature => self.hid.set_feature_report(report.as_bytes()),
            Transport::Output => self.hid.write_output_report(report.as_bytes()),
        }
    }
}

pub fn interface_number(usb_interface: &str) -> Option<u8> {
    let (_, configuration) = usb_interface.rsplit_once(':')?;
    configuration.rsplit_once('.')?.1.parse().ok()
}

fn check_stored(sent: &Settings, stored: &Settings, save: Save) -> Result<(), Error> {
    for index in 0..OUTPUT_COUNT {
        let (Some(sent), Some(read)) = (sent.mode_byte(index), stored.mode_byte(index)) else {
            continue;
        };
        if sent != read {
            return Err(Error::NotStored {
                index,
                sent,
                read,
                save,
            });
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

        assert!(check_stored(&sent, &sent, Save::Sent).is_ok());
        for save in [Save::Sent, Save::Refused, Save::Skipped] {
            match check_stored(&sent, &stored, save) {
                Err(Error::NotStored {
                    index: 2,
                    sent: 0x02,
                    read: 0x00,
                    save: reported,
                }) if reported == save => {}
                other => panic!("unexpected result: {other:?}"),
            }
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
