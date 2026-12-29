use std::io;
use std::path::{Path, PathBuf};

use coldplate_i18n::tr;
use coldplate_proto::octo::{DeviceInfo, Status, USB_PRODUCT_ID, USB_VENDOR_ID};
use coldplate_proto::versions::{self, Look};

use super::Error;
use crate::{hidraw, usbfs};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    node: PathBuf,
    usb: PathBuf,
    hid: PathBuf,
    serial: String,
    name: String,
    single: bool,
}

fn changed() -> io::Error {
    io::Error::other(tr(
        "The OCTO identity changed. Check the connected devices and try again.",
    ))
}

pub fn parse_serial(serial: &str) -> Result<String, String> {
    if coldplate_proto::octo::valid_serial(serial) {
        Ok(serial.to_owned())
    } else {
        Err(tr(
            "The OCTO needs a USB serial number in the form 12345-00042.",
        ))
    }
}

fn usb_serial(found: &hidraw::Found, wanted: Option<&str>) -> io::Result<Option<String>> {
    let path = found.hid.join("../../serial");
    let usb = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let usb = usb.trim();
    let hid = found.serial.as_str();
    if wanted.is_some_and(|serial| serial != hid && serial != usb) {
        return Ok(None);
    }
    if !usb.is_empty() && !hid.is_empty() && usb != hid {
        return Err(changed());
    }
    parse_serial(if usb.is_empty() { hid } else { usb })
        .map(Some)
        .map_err(io::Error::other)
}

impl Target {
    pub fn listed_serial(found: &hidraw::Found) -> Option<String> {
        usb_serial(found, None).ok().flatten()
    }

    pub fn absent(serial: &str) -> bool {
        hidraw::nodes(USB_VENDOR_ID).is_ok_and(|nodes| {
            nodes
                .iter()
                .filter(|found| found.product_id == USB_PRODUCT_ID)
                .all(|found| Self::listed_serial(found).is_some_and(|other| other != serial))
        })
    }

    pub fn find(serial: Option<&str>) -> io::Result<Option<Self>> {
        let mut nodes = Vec::new();
        for mut found in hidraw::nodes(USB_VENDOR_ID)? {
            if found.product_id == USB_PRODUCT_ID
                && let Some(number) = usb_serial(&found, serial)?
            {
                found.serial = number;
                nodes.push(found);
            }
        }
        if nodes.is_empty() {
            return Ok(None);
        }
        let found = hidraw::status_interface(
            &nodes,
            |_| true,
            serial,
            "OCTO",
            "coldplatectl octo remember SERIAL",
        )
        .map_err(io::Error::other)?;
        if !found.usb_interface.ends_with(".1") {
            return Err(io::Error::other(tr(
                "The OCTO needs USB interface 1 for status reports.",
            )));
        }
        let node = found
            .node
            .as_ref()
            .ok_or_else(|| io::Error::other(tr("The OCTO has no hidraw device file.")))?;
        let hid = std::fs::canonicalize(&found.hid)?;
        let class = Path::new("/sys/class/hidraw").join(node.file_name().ok_or_else(changed)?);
        if std::fs::canonicalize(class.join("device"))? != hid {
            return Err(changed());
        }
        Ok(Some(Self {
            usb: usbfs::node_of_hidraw(node)?,
            node: node.clone(),
            hid,
            serial: found.serial.clone(),
            name: found.name.clone(),
            single: serial.is_none(),
        }))
    }

    pub fn pin(&mut self) {
        self.single = false;
    }

    pub fn node(&self) -> &Path {
        &self.node
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn recheck(&self) -> io::Result<()> {
        if Self::find((!self.single).then_some(self.serial()))?.as_ref() != Some(self) {
            return Err(changed());
        }
        Ok(())
    }

    pub fn check_status(&self, status: &Status) -> Result<(), Error> {
        if let Look::Not(not) = versions::of_firmware(status.firmware) {
            return Err(Error::NotRunning(not));
        }
        if status.serial_text() != self.serial {
            return Err(changed().into());
        }
        Ok(())
    }

    pub fn check_query(&self, status: &Status, info: &DeviceInfo) -> Result<(), Error> {
        self.check_status(status)?;
        if let Look::Not(not) = versions::of_firmware(info.firmware) {
            return Err(Error::NotRunning(not));
        }
        if info.serial != status.serial || info.firmware != status.firmware {
            return Err(changed().into());
        }
        Ok(self.recheck()?)
    }
}
