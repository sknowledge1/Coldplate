use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::tr;
use coldplate_proto::highflow::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, ParseError, SAVE_REPORT, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_REPORT_ID, Settings, SettingsError, Status, USB_PRODUCT_ID,
    USB_VENDOR_ID, VOLUME_RESET_REPORT,
};
use coldplate_proto::octo::NamesError;
use coldplate_proto::versions::{Look, of_firmware};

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
            .ok_or_else(|| tr("No matching high flow NEXT is connected."))?;
        if serial == Some("") || nodes.next().is_some() {
            return Err(if serial.is_none() {
                tr(
                    "Several meters are connected. Choose one with coldplatectl highflow --serial NUMBER.",
                )
            } else {
                tr("Coldplate needs a unique USB serial number to tell this high flow NEXT apart.")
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
            return Err(tr(
                "The selected high flow NEXT has changed. Read it again.",
            ));
        }
        Ok(status)
    }

    pub fn check_identity(serial: &str, status: &Status) -> Result<(), String> {
        let (first, second) = status.serial;
        if serial != format!("{first:05}-{second:05}")
            || !matches!(of_firmware(status.firmware), Look::Running(_))
        {
            return Err(tr(
                "The high flow NEXT did not confirm its USB serial number and running firmware.",
            ));
        }
        Ok(())
    }

    pub fn fresh_verified_status(
        &mut self,
        found: &hidraw::Found,
        firmware: u16,
        timeout: Duration,
    ) -> Result<Status, String> {
        let until = Instant::now() + timeout;
        let check = |status: &Status| {
            if status.firmware != firmware {
                return Err(tr(
                    "The high flow NEXT firmware changed. Read the meter again.",
                ));
            }
            Ok(())
        };
        for _ in 0..128 {
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                break;
            };
            let Some(report) = self
                .hid
                .read_input_report(Duration::ZERO)
                .map_err(|e| e.to_string())?
            else {
                let current = self.verified_status(found, left)?;
                check(&current)?;
                return Ok(current);
            };
            if report.is_empty() {
                break;
            }
            if report.first() == Some(&STATUS_REPORT_ID) {
                let queued = Status::parse(&report).map_err(|e| e.to_string())?;
                Self::check_identity(&found.serial, &queued)?;
                check(&queued)?;
            }
        }
        Err(Error::NoStatus.to_string())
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
        const _: () = assert!(matches!(
            coldplate_proto::highflow::SAVE_KIND,
            coldplate_proto::hid_descriptor::ReportKind::Output
        ));
        Ok(self.hid.write_output_report(&SAVE_REPORT)?)
    }

    pub(crate) fn reset_volume(&mut self) -> Result<(), Error> {
        Ok(self.hid.write_output_report(&VOLUME_RESET_REPORT)?)
    }

    pub fn reset_and_check_volume(
        &mut self,
        found: &hidraw::Found,
        before: &Status,
    ) -> Result<Status, String> {
        if before.volume_litres == 0 && before.impulses == 0 && before.since_reset_seconds == 0 {
            return Err(tr("The high flow NEXT volume counter is already at zero."));
        }
        self.reset_volume()
            .map_err(|e| format!("{} {e}", reset_unconfirmed()))?;
        let until = Instant::now() + Duration::from_secs(4);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let after = self
                .verified_status(found, left)
                .map_err(|_| reset_unconfirmed())?;
            if after.firmware != before.firmware {
                break;
            }
            if restarted(before, &after) {
                return Ok(after);
            }
        }
        Err(reset_unconfirmed())
    }
}

pub fn reset_unconfirmed() -> String {
    tr(
        "The volume reset is unconfirmed. Read the high flow NEXT again before trying another reset.",
    )
}

fn restarted(before: &Status, after: &Status) -> bool {
    after.volume_litres == 0
        && after.since_reset_seconds < 10
        && (after.volume_litres < before.volume_litres
            || after.impulses < before.impulses
            || after.since_reset_seconds < before.since_reset_seconds)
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
    fn a_reset_must_restart_the_counter_even_if_flow_continues() {
        let after = Status {
            impulses: 10,
            since_reset_seconds: 1,
            ..Status::default()
        };
        let before = Status {
            volume_litres: 15,
            impulses: 4910,
            since_reset_seconds: 491,
            ..Status::default()
        };
        assert!(restarted(&before, &after));
        assert!(!restarted(&after, &after));
        assert!(!restarted(
            &after,
            &Status {
                impulses: 20,
                since_reset_seconds: 2,
                ..after
            }
        ));
        assert!(!restarted(
            &before,
            &Status {
                volume_litres: 1,
                ..after
            }
        ));
        assert!(!restarted(
            &before,
            &Status {
                since_reset_seconds: 17,
                ..after
            }
        ));
    }
}
