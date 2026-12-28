use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::ampinel::{
    STATUS_REPORT_ID, Status, USB_INTERFACE, USB_PRODUCT_ID, status_descriptor,
};
use coldplate_proto::devices::{USB_VENDOR_ID, valid_serial};

use crate::hidraw::{self, Found, Hidraw};

pub struct Ampinel {
    hid: Hidraw,
    serial: String,
}

impl Ampinel {
    pub fn status_interface(node: &Found) -> bool {
        node.product_id == USB_PRODUCT_ID
            && hidraw::interface_number(&node.usb_interface) == Some(USB_INTERFACE)
            && !matches!(node.interface_protocol(), Some(1 | 2))
            && hidraw::report_descriptor(node).is_ok_and(|bytes| status_descriptor(&bytes))
    }

    pub fn select<'a>(nodes: &'a [Found], serial: Option<&str>) -> Result<&'a Found, String> {
        let found = hidraw::status_interface(
            nodes,
            |f| serial.is_none_or(|s| f.serial == s) && Self::status_interface(f),
            serial.is_some(),
            "AMPINEL",
            "coldplatectl ampinel --serial NUMBER status",
        )?;
        if !valid_serial(&found.serial) {
            return Err(tr(
                "Coldplate cannot verify the USB serial number of this AMPINEL.",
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
            .ok_or_else(|| trf("{0} has no hidraw device file.", &[&"AMPINEL"]))?;
        let hid = Hidraw::open_read_only(node)
            .map_err(|error| hidraw::open_refused(node, &error, how_to_install))?;
        if Self::selected(Some(&found.serial))? != found {
            return Err(trf("The {0} connection changed. Try again.", &[&"AMPINEL"]));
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
        if !valid_serial(serial) || status.serial_number() != serial {
            return Err(tr(
                "The serial numbers in the AMPINEL status report and on USB differ.",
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
        Err(tr("The AMPINEL sent no status report in time."))
    }
}
