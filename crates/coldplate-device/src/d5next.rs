use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use coldplate_i18n::tr;

use coldplate_proto::d5next::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, ReportError, SAVE_REPORT, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_REPORT_ID, Settings, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::octo::NamesError;

use crate::hidraw::{self, Hidraw};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Unsent(io::Error),
    NoStatus,
    Report(ReportError),
    Names(NamesError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) | Self::Unsent(error) => write!(f, "{error}"),
            Self::NoStatus => f.write_str("the D5 NEXT sent no status report in time"),
            Self::Report(error) => write!(f, "{error}"),
            Self::Names(error) => write!(f, "{error}"),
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
    pub fn selected(serial: Option<&str>) -> Result<hidraw::Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    pub fn select<'a>(
        nodes: &'a [hidraw::Found],
        serial: Option<&str>,
    ) -> Result<&'a hidraw::Found, String> {
        let matches = |f: &hidraw::Found| {
            f.product_id == USB_PRODUCT_ID && serial.is_none_or(|s| f.serial == s)
        };
        let mut candidates = nodes
            .iter()
            .filter(|f| matches(f) && !matches!(f.interface_protocol(), Some(1 | 2)));
        let found = candidates
            .next()
            .ok_or_else(|| tr("No matching D5 NEXT status interface was found."))?;
        if serial == Some("")
            || candidates.next().is_some()
            || nodes.iter().any(|other| {
                matches(other)
                    && other.hid != found.hid
                    && (found.usb_device().is_empty() || other.usb_device() != found.usb_device())
            })
        {
            return Err(if serial.is_some() {
                tr("Coldplate needs a unique USB serial number to tell this D5 NEXT apart.")
            } else {
                tr(
                    "Several D5 NEXT pumps are connected. Choose one with coldplatectl d5next --serial NUMBER.",
                )
            });
        }
        Ok(found)
    }

    pub fn confirm(serial: &str, report: &[u8]) -> Result<(), String> {
        if !serial.is_empty()
            && coldplate_proto::d5next::status_serial(report).as_deref() != Some(serial)
        {
            return Err(tr(
                "The serial numbers in the D5 NEXT status report and on USB differ.",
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
        self.timed_status_report(Instant::now(), timeout)
            .map(|(report, _)| report)
    }

    pub fn timed_status_report(
        &self,
        mut earliest: Instant,
        timeout: Duration,
    ) -> Result<(Vec<u8>, Instant), Error> {
        let until = Instant::now() + timeout;
        loop {
            let start = Instant::now();
            let Some(left) = until.checked_duration_since(start) else {
                return Err(Error::NoStatus);
            };
            match self
                .hid
                .read_input_report(left.min(Duration::from_millis(50)))?
            {
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => {
                    return Ok((report, earliest));
                }
                Some(report) if report.is_empty() => return Err(Error::NoStatus),
                Some(_) => {}
                None => earliest = start,
            }
        }
    }

    pub fn check_queued_status(
        &self,
        mut check: impl FnMut(&[u8]) -> Result<(), String>,
        unavailable: fn() -> String,
    ) -> Result<(), String> {
        for _ in 0..64 {
            match self
                .hid
                .read_input_report(Duration::ZERO)
                .map_err(|_| unavailable())?
            {
                None => return Ok(()),
                Some(report) if report.is_empty() => break,
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => check(&report)?,
                Some(_) => {}
            }
        }
        Err(unavailable())
    }

    pub fn fresh_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.hid.read_input_report(Duration::ZERO)? {
                None => return self.read_status_report(left),
                Some(report) if report.is_empty() => break,
                Some(_) => {}
            }
        }
        Err(Error::NoStatus)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Status::parse(&self.read_status_report(timeout)?).map_err(Error::Report)
    }

    pub fn read_settings_report(&self) -> Result<Vec<u8>, Error> {
        Ok(self
            .hid
            .get_feature_report(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?)
    }

    pub fn write_settings(
        &self,
        settings: &Settings,
        check: &dyn Fn() -> io::Result<()>,
    ) -> Result<(), Error> {
        self.send_once(settings.as_report(), check)?;
        if self.read_settings()? != *settings {
            return Err(io::Error::other(tr(
                "The D5 NEXT settings read back differ from the write.",
            ))
            .into());
        }
        Ok(())
    }

    fn send_once(&self, report: &[u8], check: &dyn Fn() -> io::Result<()>) -> Result<(), Error> {
        self.hid
            .set_feature_report_once(report, check)
            .map_err(|error| {
                if hidraw::sent_nothing(&error) {
                    Error::Unsent(error)
                } else {
                    Error::Io(error)
                }
            })
    }

    pub fn read_names(&self) -> Result<Names, Error> {
        let report = self
            .hid
            .get_feature_report(NAMES_REPORT_ID, NAMES_REPORT_LEN)?;
        Names::from_report(&report).map_err(Error::Names)
    }

    pub fn write_names(
        &self,
        names: &Names,
        check: &dyn Fn() -> io::Result<()>,
    ) -> Result<(), Error> {
        self.send_once(names.as_report(), check)?;
        if self.read_names()? != *names {
            return Err(
                io::Error::other(tr("The D5 NEXT names read back differ from the write.")).into(),
            );
        }
        Ok(())
    }

    pub fn save(&self, check: &dyn Fn() -> io::Result<()>) -> io::Result<()> {
        const _: () = assert!(matches!(
            coldplate_proto::d5next::SAVE_KIND,
            coldplate_proto::hid_descriptor::ReportKind::Feature
        ));
        self.hid.set_feature_report_once(&SAVE_REPORT, check)
    }

    pub fn read_settings(&self) -> Result<Settings, Error> {
        Settings::from_report(&self.read_settings_report()?).map_err(Error::Report)
    }
}
