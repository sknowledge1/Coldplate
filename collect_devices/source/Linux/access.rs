use std::fs::OpenOptions;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use coldplate_device::{hidraw, usbfs};
use coldplate_i18n::{tr, trf};
use coldplate_ipc::access::{Refused, allow, allow_in_terminal};
use coldplate_ipc::package::Kind;
use coldplate_ipc::udev;
use coldplate_proto::devices::USB_VENDOR_ID;

use crate::Interface;

const WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Open,
    Missing,
    Elsewhere(String),
}

fn denied(node: &Path, write: bool) -> bool {
    OpenOptions::new()
        .read(true)
        .write(write)
        .open(node)
        .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
}

fn missing() -> bool {
    let vendor = |found: &hidraw::Found| {
        hidraw::report_descriptor(found)
            .is_ok_and(|bytes| Interface::describe(None, &bytes).kind == "vendor")
    };
    let hidraw = hidraw::nodes(USB_VENDOR_ID)
        .unwrap_or_default()
        .into_iter()
        .filter(vendor)
        .filter_map(|found| found.node)
        .any(|node| denied(&node, false));
    hidraw
        || usbfs::usb_devices(USB_VENDOR_ID)
            .unwrap_or_default()
            .iter()
            .filter_map(|device| usbfs::node_of_port(&device.port).ok())
            .any(|node| denied(&node, true))
}

pub(crate) fn check() -> Access {
    if !missing() {
        Access::Open
    } else if Kind::own() == Some(Kind::Flatpak) {
        Access::Elsewhere(format!(
            "{}\n{}",
            tr(
                "A Flatpak cannot set up USB access. Use the standalone Coldplate Device Collector \
                 instead, or install Coldplate’s udev rule yourself."
            ),
            udev::how_to_install()
        ))
    } else {
        Access::Missing
    }
}

pub(crate) fn install(in_terminal: bool) -> Result<(), String> {
    let outcome = if in_terminal {
        allow_in_terminal()
    } else {
        allow(false)
    };
    match outcome {
        Ok(()) => {}
        Err(Refused::NotAllowed) => {
            return Err(tr(
                "The password prompt was closed, or the password was refused. Nothing was changed.",
            ));
        }
        Err(Refused::NoPkexec) => {
            return Err(format!(
                "{}\n{}",
                tr("This system cannot ask for the password in a window."),
                udev::how_to_install_by_hand()
            ));
        }
        Err(Refused::Failed(said)) => {
            return Err(format!(
                "{}\n{}",
                // i18n: {0} is what the system said went wrong
                trf("Access could not be allowed: {0}", &[&said]),
                udev::how_to_install_by_hand()
            ));
        }
    }
    let start = Instant::now();
    while missing() {
        if start.elapsed() > WAIT {
            return Err(tr(
                "The udev rule is installed, but Linux still refuses access. Unplug the device’s \
                 USB cable and plug it in again.",
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}
