use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use coldplate_proto::octo::{
    DEVICE_QUERY, DeviceInfo, LedController, NAMES_REPORT_ID, NAMES_REPORT_LEN, Names,
    OVERRIDE_CHANNELS, Override, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Settings,
    SoftwareSensor, SoftwareSensorValue, Status, USB_PRODUCT_ID, USB_VENDOR_ID, override_packet,
    software_sensor_packet, sound_packet,
};

use coldplate_i18n::{tr, trf, trn};
use coldplate_proto::hid_descriptor::{self, ReportKind};
use coldplate_proto::report::ReportError;
use coldplate_proto::versions::{FIRST_RUNNING, NotRunning};

use crate::hidraw::{self, Hidraw};
use crate::usbfs;

mod target;

pub use target::{Target, parse_serial};

pub const SAVE_DELAY: Duration = Duration::from_millis(3800);

const READ_BACK_DELAY: Duration = crate::hidraw::CONTROL_SPACING;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    NoStatus,
    Status(ReportError),
    Settings(ReportError),
    Names(ReportError),
    Write(Written, io::Error),
    ReadBack(Written, Box<Error>),
    NotStored {
        report: Written,
        differing_bytes: usize,
    },
    NotRunning(NotRunning),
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
            Self::NoStatus => f.write_str("the OCTO sent no status report in time"),
            Self::Status(error) => write!(f, "{error}"),
            Self::Settings(error) => write!(f, "{error}"),
            Self::Names(error) => write!(f, "{error}"),
            Self::Write(Written::Settings, error) => f.write_str(&trf(
                "Could not send the settings to the OCTO. Check the USB connection before trying again. ({0})",
                &[error],
            )),
            Self::Write(Written::Names, error) => f.write_str(&trf(
                "Could not send the names to the OCTO. Check the USB connection before trying again. ({0})",
                &[error],
            )),
            Self::ReadBack(Written::Settings, error) => f.write_str(&trf(
                "The settings were sent to the OCTO but could not be checked. Read them again before making another change. ({0})",
                &[error],
            )),
            Self::ReadBack(Written::Names, error) => f.write_str(&trf(
                "The names were sent to the OCTO but could not be checked. Read them again before making another change. ({0})",
                &[error],
            )),
            Self::NotStored {
                report: Written::Settings,
                differing_bytes,
            } => f.write_str(&trn(
                "the device did not take the settings as sent: {n} byte reads back differently",
                "the device did not take the settings as sent: {n} bytes read back differently",
                *differing_bytes,
                &[],
            )),
            Self::NotStored {
                report: Written::Names,
                differing_bytes,
            } => f.write_str(&trn(
                "the device did not take the names as sent: {n} byte reads back differently",
                "the device did not take the names as sent: {n} bytes read back differently",
                *differing_bytes,
                &[],
            )),
            Self::NotRunning(not) => f.write_str(&not_running(*not)),
        }
    }
}

pub fn not_running(not: NotRunning) -> String {
    match not {
        // i18n: why Coldplate sends nothing to the OCTO; {0} is a version number such as 1000
        NotRunning::UpdateMode => trf(
            "it reports firmware version 1, and Coldplate sends nothing to a device below firmware {0}",
            &[&FIRST_RUNNING],
        ),
        // i18n: why Coldplate sends nothing to the OCTO; {0} is the number the device reports, {1} a version number such as 1000
        NotRunning::NotAVersion(firmware) => trf(
            "it reports firmware version {0}, and Coldplate sends nothing to a device below firmware {1}",
            &[&firmware, &FIRST_RUNNING],
        ),
        NotRunning::Short {
            len,
            firmware: Some(firmware),
        } => {
            // i18n: why Coldplate sends nothing to the OCTO; {0} is a number of bytes, {1} the firmware version the report holds
            trf(
                "its status report has {0} bytes (firmware {1}); Coldplate reads the 327-byte report of firmware 1020 and 1021",
                &[&len, &firmware],
            )
        }
        NotRunning::Short {
            len,
            firmware: None,
        } => {
            // i18n: why Coldplate sends nothing to the OCTO; {0} is a number of bytes
            trf(
                "its status report has {0} bytes; Coldplate reads the 327-byte report of firmware 1020 and 1021",
                &[&len],
            )
        }
        NotRunning::Silent => {
            // i18n: why Coldplate sends nothing to the OCTO
            tr("it sends no status reports, and Coldplate sends it nothing until it does")
        }
    }
}

impl Error {
    pub fn sent_nothing(&self) -> bool {
        match self {
            Self::Io(error) | Self::Write(_, error) => hidraw::sent_nothing(error),
            _ => false,
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Write(_, error) => Some(error),
            Self::ReadBack(_, error) => Some(error.as_ref()),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct Octo {
    hid: Hidraw,
}

impl Octo {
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
        self.hid.read_input_report(timeout)?.ok_or(Error::NoStatus)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Status::parse(&self.read_status_report(timeout)?).map_err(Error::Status)
    }

    pub fn read_feature_report(&self, report_id: u8, len: usize) -> io::Result<Vec<u8>> {
        self.hid.get_feature_report(report_id, len)
    }

    pub fn described_feature_len(&self, report_id: u8) -> Option<usize> {
        let descriptor = self.hid.report_descriptor().ok()?;
        hid_descriptor::report_len(&descriptor, ReportKind::Feature, report_id)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        let report = self.read_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?;
        Settings::from_report(&report).map_err(Error::Settings)
    }

    pub fn write_settings(&self, settings: &Settings) -> Result<(), Error> {
        self.hid
            .set_feature_report(settings.as_report())
            .map_err(|error| Error::Write(Written::Settings, error))?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self
            .read_settings()
            .map_err(|error| Error::ReadBack(Written::Settings, Box::new(error)))?;
        check_stored(Written::Settings, settings.as_report(), stored.as_report())
    }

    pub fn read_names(&self) -> Result<Names, Error> {
        let report = self.read_feature_report(NAMES_REPORT_ID, NAMES_REPORT_LEN)?;
        Names::from_report(&report).map_err(Error::Names)
    }

    pub fn write_names(&self, names: &Names) -> Result<(), Error> {
        self.hid
            .set_feature_report(names.as_report())
            .map_err(|error| Error::Write(Written::Names, error))?;
        thread::sleep(READ_BACK_DELAY);
        let stored = self
            .read_names()
            .map_err(|error| Error::ReadBack(Written::Names, Box::new(error)))?;
        check_stored(Written::Names, names.as_report(), stored.as_report())
    }

    pub fn save(&mut self) -> Result<(), Error> {
        const _: () = assert!(matches!(
            coldplate_proto::octo::SAVE_KIND,
            coldplate_proto::hid_descriptor::ReportKind::Output
        ));
        Ok(self.hid.write_output_report(&SAVE_REPORT)?)
    }
}

pub struct OctoBulk {
    interface: usbfs::Interface,
}

const BULK_INTERFACE: u8 = 0;
const BULK_OUT_ENDPOINT: u8 = 0x02;
const BULK_IN_ENDPOINT: u8 = 0x81;
const BULK_TIMEOUT: Duration = Duration::from_millis(500);

impl OctoBulk {
    pub fn open(hidraw_node: &Path) -> io::Result<Self> {
        let node = usbfs::node_of_hidraw(hidraw_node)?;
        Ok(Self {
            interface: usbfs::Interface::claim(&node, BULK_INTERFACE)?,
        })
    }

    pub fn send_software_sensors(
        &self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> io::Result<()> {
        self.interface.bulk_out(
            BULK_OUT_ENDPOINT,
            &software_sensor_packet(values),
            BULK_TIMEOUT,
        )
    }

    pub fn send_overrides(&self, overrides: &[Override; OVERRIDE_CHANNELS]) -> io::Result<()> {
        self.interface
            .bulk_out(BULK_OUT_ENDPOINT, &override_packet(overrides), BULK_TIMEOUT)
    }

    pub fn send_screen(
        &self,
        packet: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
        timeout: Duration,
    ) -> io::Result<()> {
        self.interface.bulk_out(BULK_OUT_ENDPOINT, packet, timeout)
    }

    pub fn send_sound(&self, levels: &[[u8; 4]; LedController::COUNT]) -> io::Result<()> {
        self.interface.bulk_out(
            BULK_OUT_ENDPOINT,
            &sound_packet(levels),
            Duration::from_millis(32),
        )
    }

    pub fn query(&self) -> io::Result<DeviceInfo> {
        self.interface
            .bulk_out(BULK_OUT_ENDPOINT, &DEVICE_QUERY, BULK_TIMEOUT)?;
        let mut answer = [0u8; 64];
        let len = self
            .interface
            .bulk_in(BULK_IN_ENDPOINT, &mut answer, BULK_TIMEOUT)?;
        DeviceInfo::parse(&answer[..len]).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                tr("unexpected answer to the device query"),
            )
        })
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
        match check_stored(Written::Settings, &[1, 2, 3, 4], &[1, 9, 3, 8]) {
            Err(Error::NotStored {
                report: Written::Settings,
                differing_bytes: 2,
            }) => {}
            other => panic!("unexpected result: {other:?}"),
        }
    }
}
