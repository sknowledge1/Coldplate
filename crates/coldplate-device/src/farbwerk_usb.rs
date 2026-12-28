use std::time::Duration;

use coldplate_i18n::trf;
use coldplate_proto::devices::valid_serial;
use coldplate_proto::farbwerk_usb::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID, USB_VENDOR_ID};
use coldplate_proto::versions;

use crate::hidraw::{self, Found, Hidraw};

const LABEL: &str = "farbwerk";

pub struct FarbwerkUsb {
    hid: Hidraw,
    serial: String,
}

impl FarbwerkUsb {
    pub fn select<'a>(nodes: &'a [Found], serial: Option<&str>) -> Result<&'a Found, String> {
        let found = hidraw::by_serial(
            nodes,
            USB_PRODUCT_ID,
            serial,
            LABEL,
            "coldplatectl farbwerk --serial NUMBER status",
        )?;
        if !valid_serial(&found.serial) {
            return Err(trf(
                "Coldplate cannot verify the USB serial number of this {0}.",
                &[&LABEL],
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
        let hid = hidraw::open_selected(
            &found,
            LABEL,
            |node| Hidraw::open_read_only(node),
            how_to_install,
            Self::selected,
        )?;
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
            return Err(trf("Wait for the {0} to finish starting.", &[&LABEL]));
        }
        if status.serial_number() != serial {
            return Err(hidraw::serials_differ(LABEL));
        }
        Ok(status)
    }

    pub fn read_status(&self, timeout: Duration) -> Result<Status, String> {
        let report = self
            .hid
            .read_status_report(STATUS_REPORT_ID, LABEL, timeout)
            .map_err(|error| error.to_string())?;
        Self::decode(&report, &self.serial)
    }
}
