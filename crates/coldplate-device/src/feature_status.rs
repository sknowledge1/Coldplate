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
    const SETTINGS: Option<(u8, usize)> = None;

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
        let found =
            hidraw::status_interface(nodes, matches, serial.is_some(), R::LABEL, R::COMMAND)?;
        R::check_identity(found, nodes)?;
        Self::checked_serial(&found.serial)?;
        Ok(found)
    }

    pub fn open_selected(found: &Found, how_to_install: fn() -> String) -> Result<Self, String> {
        Self::open_with(found, how_to_install, false)
    }

    pub(crate) fn open_held(found: &Found, how_to_install: fn() -> String) -> Result<Self, String> {
        Self::open_with(found, how_to_install, true)
    }

    fn open_with(
        found: &Found,
        how_to_install: fn() -> String,
        writing: bool,
    ) -> Result<Self, String> {
        let node = found
            .node
            .as_deref()
            .ok_or_else(|| trf("{0} has no hidraw device file.", &[&R::LABEL]))?;
        let opened = if writing {
            Hidraw::open_read_write(node).and_then(|hid| hid.hold().map(|()| hid))
        } else {
            Hidraw::open_read_only(node)
        };
        let hid = opened.map_err(|error| hidraw::open_refused(node, &error, how_to_install))?;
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

    pub(crate) fn hid(&self) -> &Hidraw {
        &self.hid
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

    pub fn read_status_if_idle(&self) -> Result<R, String> {
        let unreadable = |error: std::io::Error| trf("Cannot read {0}. {1}", &[&R::LABEL, &error]);
        self.hid.hold().map_err(unreadable)?;
        let status = self.read_status();
        self.hid.release().map_err(unreadable)?;
        status
    }

    pub fn read_settings(&self) -> Result<Vec<u8>, String> {
        let (id, len) = R::SETTINGS
            .ok_or_else(|| trf("Coldplate reads no settings from the {0}.", &[&R::LABEL]))?;
        self.hid
            .get_feature_report_once(id, len)
            .map_err(|error| trf("Cannot read {0}. {1}", &[&R::LABEL, &error]))
    }
}
