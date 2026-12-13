use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::farbwerk_usb::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID, USB_VENDOR_ID};
use coldplate_proto::versions;

use crate::hidraw::{self, Found, Hidraw};

pub struct FarbwerkUsb {
    hid: Hidraw,
    serial: String,
}

fn valid_serial(serial: &str) -> bool {
    serial != "00000-00000"
        && serial.split_once('-').is_some_and(|(a, b)| {
            [a, b].into_iter().all(|word| {
                word.len() == 5
                    && word.bytes().all(|byte| byte.is_ascii_digit())
                    && word.parse::<u16>().is_ok()
            })
        })
}

impl FarbwerkUsb {
    pub fn select<'a>(nodes: &'a [Found], serial: Option<&str>) -> Result<&'a Found, String> {
        let found = hidraw::status_interface(
            nodes,
            |f| f.product_id == USB_PRODUCT_ID && serial.is_none_or(|s| f.serial == s),
            serial.is_some(),
            "farbwerk",
            "coldplatectl farbwerk --serial NUMBER status",
        )?;
        if !valid_serial(&found.serial) {
            return Err(tr(
                "Coldplate cannot verify the USB serial number of this farbwerk.",
            ));
        }
        Ok(found)
    }

    fn selected(serial: Option<&str>) -> Result<Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    pub fn open(serial: Option<&str>, how_to_install: fn() -> String) -> Result<Self, String> {
        let found = Self::selected(serial)?;
        let node = found
            .node
            .as_deref()
            .ok_or_else(|| trf("{0} has no hidraw device file.", &[&"farbwerk"]))?;
        let hid = Hidraw::open_read_only(node)
            .map_err(|error| hidraw::open_refused(node, &error, how_to_install))?;
        if Self::selected(Some(&found.serial))? != found {
            return Err(trf(
                "The {0} connection changed. Try again.",
                &[&"farbwerk"],
            ));
        }
        Ok(Self {
            hid,
            serial: found.serial,
        })
    }

    pub fn path(&self) -> &std::path::Path {
        self.hid.path()
    }

    pub fn decode(report: &[u8], serial: &str) -> Result<Status, String> {
        let status = Status::parse(report).map_err(|error| error.to_string())?;
        if status.firmware < versions::FIRST_RUNNING {
            return Err(trf("Wait for the {0} to finish starting.", &[&"farbwerk"]));
        }
        if status.serial == (0, 0) || status.serial_number() != serial {
            return Err(tr(
                "The serial numbers in the farbwerk status report and on USB differ.",
            ));
        }
        Ok(status)
    }

    pub fn read_status(&self, timeout: Duration) -> Result<Status, String> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self
                .hid
                .read_input_report(left)
                .map_err(|e| e.to_string())?
            {
                Some(report) if report.first() == Some(&STATUS_REPORT_ID) => {
                    return Self::decode(&report, &self.serial);
                }
                Some(report) if !report.is_empty() => {}
                _ => break,
            }
        }
        Err(tr("The farbwerk sent no status report in time."))
    }
}
