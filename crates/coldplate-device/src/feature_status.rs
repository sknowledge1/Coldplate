use std::marker::PhantomData;
use std::path::Path;

use coldplate_i18n::trf;
use coldplate_proto::{devices::USB_VENDOR_ID, versions};

use crate::hidraw::{self, Found, Hidraw};

pub trait FeatureStatus: Sized {
    const LABEL: &'static str;
    const COMMAND: &'static str;
    const PRODUCT_ID: u16;
    const REPORT_ID: u8;
    const REPORT_LEN: usize;

    fn check_identity(_found: &Found, _nodes: &[Found]) -> Result<(), String> {
        Ok(())
    }

    fn decode(bytes: &[u8], serial: u16) -> Result<Self, String>;
    fn firmware(&self) -> u16;
}

pub struct Device<R> {
    hid: Hidraw,
    serial: u16,
    status: PhantomData<R>,
}

fn serial_word(serial: &str) -> Option<u16> {
    let digits = serial.strip_suffix("-00000").unwrap_or(serial);
    if digits.len() > 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|&word| word != 0)
}

impl<R: FeatureStatus> Device<R> {
    fn checked_serial(serial: &str) -> Result<u16, String> {
        serial_word(serial).ok_or_else(|| {
            trf(
                "Coldplate cannot verify the USB serial number of this {0}.",
                &[&R::LABEL],
            )
        })
    }

    pub fn selected(serial: Option<&str>) -> Result<Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    pub fn select<'a>(nodes: &'a [Found], serial: Option<&str>) -> Result<&'a Found, String> {
        let requested = serial.map(Self::checked_serial).transpose()?;
        let matches = |f: &Found| {
            f.product_id == R::PRODUCT_ID
                && requested.is_none_or(|word| serial_word(&f.serial) == Some(word))
        };
        let mut candidates = nodes
            .iter()
            .filter(|f| matches(f) && !matches!(f.interface_protocol(), Some(1 | 2)));
        let found = candidates
            .next()
            .ok_or_else(|| trf("No matching {0} status interface was found.", &[&R::LABEL]))?;
        if candidates.next().is_some()
            || nodes.iter().any(|other| {
                matches(other)
                    && other.hid != found.hid
                    && (found.usb_device().is_empty() || other.usb_device() != found.usb_device())
            })
        {
            return Err(if serial.is_some() {
                trf(
                    "Coldplate needs a unique USB serial number to tell this {0} apart.",
                    &[&R::LABEL],
                )
            } else {
                // i18n: {0} is the model and {1} is a command including the serial number option.
                trf(
                    "Several devices of this model are connected ({0}). Choose one with {1}.",
                    &[&R::LABEL, &R::COMMAND],
                )
            });
        }
        R::check_identity(found, nodes)?;
        Self::checked_serial(&found.serial)?;
        Ok(found)
    }

    pub fn open_selected(found: &Found, how_to_install: fn() -> String) -> Result<Self, String> {
        let node = found
            .node
            .as_deref()
            .ok_or_else(|| trf("{0} has no hidraw device file.", &[&R::LABEL]))?;
        let hid = Hidraw::open_read_only(node)
            .map_err(|error| hidraw::open_refused(node, &error, how_to_install))?;
        if Self::selected(Some(&found.serial))? != *found {
            return Err(trf("The {0} connection changed. Try again.", &[&R::LABEL]));
        }
        Ok(Self {
            hid,
            status: PhantomData,
            serial: Self::checked_serial(&found.serial)?,
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn read_status(&self) -> Result<R, String> {
        let report = self
            .hid
            .get_feature_report_once(R::REPORT_ID, R::REPORT_LEN + 1)
            .map_err(|error| trf("Cannot read {0}. {1}", &[&R::LABEL, &error]))?;
        let status = R::decode(&report, self.serial)?;
        if status.firmware() < versions::FIRST_RUNNING {
            return Err(trf("Wait for the {0} to finish starting.", &[&R::LABEL]));
        }
        Ok(status)
    }
}
