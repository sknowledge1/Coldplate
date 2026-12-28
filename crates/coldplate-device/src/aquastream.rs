use std::io;
use std::path::PathBuf;
use std::time::Duration;

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID, USB_VENDOR_ID};
use coldplate_proto::versions;

use crate::hidraw::{self, Found, Hidraw};

const LABEL: &str = "aquastream ULTIMATE";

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
        let found = hidraw::by_serial(
            nodes,
            USB_PRODUCT_ID,
            serial,
            LABEL,
            "coldplatectl aquastream-ultimate --serial NUMBER",
        )?;
        check_serial(&found.serial)?;
        Ok(found)
    }

    pub fn decode(report: &[u8], serial: &str) -> Result<Status, String> {
        check_serial(serial)?;
        let status = Status::parse(report).map_err(|error| error.to_string())?;
        if status.firmware < versions::FIRST_RUNNING {
            return Err(trf("Wait for the {0} to finish starting.", &[&LABEL]));
        }
        if status.serial_number() != serial {
            return Err(hidraw::serials_differ(LABEL));
        }
        Ok(status)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn read_status(&self, serial: &str, timeout: Duration) -> Result<Status, String> {
        let report = self
            .hid
            .read_status_report(STATUS_REPORT_ID, LABEL, timeout)
            .map_err(|error| error.to_string())?;
        Self::decode(&report, serial)
    }
}
