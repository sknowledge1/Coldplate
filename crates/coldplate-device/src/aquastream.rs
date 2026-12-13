use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use coldplate_i18n::tr;
use coldplate_proto::aquastream::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID, USB_VENDOR_ID};
use coldplate_proto::versions;

use crate::hidraw::{self, Found, Hidraw};

pub struct Aquastream {
    hid: Hidraw,
}

fn check_serial(serial: &str) -> Result<(), String> {
    if serial.trim().is_empty() || serial == "00000-00000" {
        return Err(tr("The aquastream ULTIMATE needs a USB serial number."));
    }
    Ok(())
}

impl Aquastream {
    pub fn selected(serial: Option<&str>) -> Result<Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    pub fn select<'a>(nodes: &'a [Found], serial: Option<&str>) -> Result<&'a Found, String> {
        let matches =
            |f: &Found| f.product_id == USB_PRODUCT_ID && serial.is_none_or(|s| f.serial == s);
        let mut candidates = nodes
            .iter()
            .filter(|f| matches(f) && !matches!(f.interface_protocol(), Some(1 | 2)));
        let found = candidates
            .next()
            .ok_or_else(|| tr("No matching aquastream ULTIMATE status interface was found."))?;
        if candidates.next().is_some()
            || nodes.iter().any(|other| {
                matches(other)
                    && other.hid != found.hid
                    && (found.usb_device().is_empty() || other.usb_device() != found.usb_device())
            })
        {
            return Err(if serial.is_some() {
                tr(
                    "Coldplate needs a unique USB serial number to tell this aquastream ULTIMATE apart.",
                )
            } else {
                tr(
                    "Several aquastream ULTIMATE pumps are connected. Choose one with coldplatectl aquastream-ultimate --serial NUMBER.",
                )
            });
        }
        check_serial(&found.serial)?;
        Ok(found)
    }

    pub fn decode(report: &[u8], serial: &str) -> Result<Status, String> {
        check_serial(serial)?;
        let status = Status::parse(report).map_err(|error| error.to_string())?;
        if status.firmware < versions::FIRST_RUNNING {
            return Err(tr("Wait for the aquastream ULTIMATE to finish starting."));
        }
        if status.serial_number() != serial {
            return Err(tr(
                "The serial numbers in the aquastream ULTIMATE status report and on USB differ.",
            ));
        }
        Ok(status)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn read_status(&self, serial: &str, timeout: Duration) -> Result<Status, String> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self
                .hid
                .read_input_report(left)
                .map_err(|e| e.to_string())?
            {
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => {
                    return Self::decode(&report, serial);
                }
                Some(report) if !report.is_empty() => {}
                _ => break,
            }
        }
        Err(tr("The aquastream ULTIMATE sent no status report in time."))
    }
}
