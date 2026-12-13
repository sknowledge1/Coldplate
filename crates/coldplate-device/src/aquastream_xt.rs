use std::path::Path;

use coldplate_i18n::{tr, trf};
use coldplate_proto::aquastream_xt::{
    STATUS_REPORT_ID, STATUS_REPORT_LEN, Status, USB_PRODUCT_ID, USB_VENDOR_ID,
};
use coldplate_proto::versions;

use crate::hidraw::{self, Found, Hidraw};

pub struct AquastreamXt {
    hid: Hidraw,
    serial: u16,
}

fn serial_word(serial: &str) -> Option<u16> {
    let digits = serial.strip_suffix("-00000").unwrap_or(serial);
    if digits.len() > 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|&word| word != 0)
}

fn checked_serial(serial: &str) -> Result<u16, String> {
    serial_word(serial)
        .ok_or_else(|| tr("Coldplate cannot verify the aquastream XT USB serial number."))
}

impl AquastreamXt {
    pub fn selected(serial: Option<&str>) -> Result<Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    pub fn select<'a>(nodes: &'a [Found], serial: Option<&str>) -> Result<&'a Found, String> {
        let requested = serial.map(checked_serial).transpose()?;
        let matches = |f: &Found| {
            f.product_id == USB_PRODUCT_ID
                && requested.is_none_or(|word| serial_word(&f.serial) == Some(word))
        };
        let mut candidates = nodes
            .iter()
            .filter(|f| matches(f) && !matches!(f.interface_protocol(), Some(1 | 2)));
        let found = candidates
            .next()
            .ok_or_else(|| tr("No matching aquastream XT status interface was found."))?;
        if candidates.next().is_some()
            || nodes.iter().any(|other| {
                matches(other)
                    && other.hid != found.hid
                    && (found.usb_device().is_empty() || other.usb_device() != found.usb_device())
            })
        {
            return Err(if serial.is_some() {
                tr("Coldplate needs a unique USB serial number to tell this aquastream XT apart.")
            } else {
                tr(
                    "Several aquastream XT pumps are connected. Choose one with coldplatectl aquastream-xt --serial NUMBER.",
                )
            });
        }
        checked_serial(&found.serial)?;
        Ok(found)
    }

    pub fn open_selected(found: &Found, how_to_install: fn() -> String) -> Result<Self, String> {
        let node = found
            .node
            .as_deref()
            .ok_or_else(|| tr("The aquastream XT has no hidraw device file."))?;
        let hid = Hidraw::open_read_only(node)
            .map_err(|error| hidraw::open_refused(node, &error, how_to_install))?;
        if Self::selected(Some(&found.serial))? != *found {
            return Err(tr("The aquastream XT connection changed. Try again."));
        }
        Ok(Self {
            hid,
            serial: checked_serial(&found.serial)?,
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn read_status(&self) -> Result<Status, String> {
        let report = self
            .hid
            .get_feature_report_once(STATUS_REPORT_ID, STATUS_REPORT_LEN + 1)
            .map_err(|error| trf("Cannot read {0}. {1}", &[&"aquastream XT", &error]))?;
        let status = Status::parse(&report, self.serial).map_err(|error| error.to_string())?;
        if status.firmware < versions::FIRST_RUNNING {
            return Err(tr("Wait for the aquastream XT to finish starting."));
        }
        Ok(status)
    }
}
