use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use coldplate_device::{
    hidraw::{self, Hidraw},
    usbfs,
};
use coldplate_proto::devices::USB_VENDOR_ID;

use crate::{
    Device, Interface,
    collect::{ReadPages, Reader, Target},
    record::Fault,
};

#[path = "usb.rs"]
mod usb;

pub(super) const COPIES: bool = true;
#[cfg_attr(
    not(feature = "desktop"),
    expect(dead_code, reason = "only the window reads pages")
)]
pub(super) const PAGES: Option<ReadPages> = None;
const USB: &str = "/sys/bus/usb/devices";

pub(super) fn discover() -> Vec<Target> {
    let nodes = hidraw::nodes(USB_VENDOR_ID).unwrap_or_default();
    let mut found = BTreeMap::new();
    for device in usbfs::usb_devices(USB_VENDOR_ID).unwrap_or_default() {
        found.insert(device.port, device.product_id);
    }
    for node in &nodes {
        if !node.usb_device().is_empty() {
            found.insert(node.usb_device().into(), node.product_id);
        }
    }
    found
        .into_iter()
        .map(|(port, pid)| {
            let mut device = Device::new(pid);
            device.key = format!("{port}-{pid}");
            let base = Path::new(USB).join(&port);
            device.power_before_open = match fs::read_to_string(base.join("power/runtime_status"))
                .unwrap_or_default()
                .trim()
            {
                "active" => Some("active"),
                "suspended" => Some("suspended"),
                _ => None,
            };
            let mut candidate = None;
            let mut interfaces: Vec<_> = fs::read_dir(&base)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with(&format!("{port}:"))
                })
                .take(16)
                .collect();
            interfaces.sort_by_key(|e| e.file_name());
            for entry in interfaces {
                let path = entry.path();
                let number = fs::read_to_string(path.join("bInterfaceNumber"))
                    .ok()
                    .and_then(|n| u8::from_str_radix(n.trim(), 16).ok());
                let mut interface = Interface {
                    number,
                    kind: "usb",
                    ..Default::default()
                };
                if let Some(node) = nodes.iter().find(|n| {
                    n.product_id == pid && n.usb_interface == entry.file_name().to_string_lossy()
                }) {
                    if let Ok(bytes) = hidraw::report_descriptor(node) {
                        interface = Interface::describe(number, &bytes);
                        if interface.status_size(pid).is_some() {
                            candidate = Some((node.clone(), bytes));
                        }
                    } else {
                        interface.kind = "denied";
                    }
                }
                for endpoint in fs::read_dir(path)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("ep_"))
                    .take(16)
                {
                    let read =
                        |file| fs::read_to_string(endpoint.path().join(file)).unwrap_or_default();
                    match (read("type").trim(), read("direction").trim()) {
                        ("Interrupt", "in") => interface.endpoints.push("interrupt_in"),
                        ("Interrupt", "out") => interface.endpoints.push("interrupt_out"),
                        ("Bulk", "in") => interface.endpoints.push("bulk_in"),
                        ("Bulk", "out") => interface.endpoints.push("bulk_out"),
                        _ => {}
                    }
                }
                interface.endpoints.sort();
                device.interfaces.push(interface);
            }
            let own: Vec<_> = nodes
                .iter()
                .filter(|n| n.product_id == pid && n.usb_device() == port)
                .cloned()
                .collect();
            Target {
                device,
                copy: Some(Box::new(move || usb::source(&port, pid, &own))),
                open: Box::new(move || {
                    let (found, expected) = candidate.ok_or("access_denied")?;
                    let raw = Hidraw::open_read_only(found.node.ok_or("access_denied")?)
                        .map_err(|_| "access_denied")?;
                    if raw.report_descriptor().ok().as_ref() != Some(&expected) {
                        return Err("disconnected");
                    }
                    Ok(Box::new(Linux {
                        raw,
                        chip: chip(&found.hid),
                    }))
                }),
            }
        })
        .collect()
}

fn chip(hid: &Path) -> Option<PathBuf> {
    let hid = fs::canonicalize(hid).ok()?;
    fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            (fs::canonicalize(path.join("device")).ok()? == hid).then_some(path)
        })
}

struct Linux {
    raw: Hidraw,
    chip: Option<PathBuf>,
}

impl Reader for Linux {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        self.raw
            .read_input_report(Duration::from_millis(150))
            .map_err(|_| ())
    }
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        self.raw
            .get_feature_report(id, len)
            .map_err(|error| usb::fault(&error))
    }
    fn kernel(&self) -> BTreeMap<String, i32> {
        let mut values = BTreeMap::new();
        if let Some(chip) = &self.chip {
            for (prefix, max) in [("temp", 4), ("fan", 8), ("power", 2)] {
                for index in 1..=max {
                    let key = format!("{prefix}{index}_input");
                    if let Some(value) = fs::read_to_string(chip.join(&key))
                        .ok()
                        .and_then(|s| s.trim().parse().ok())
                    {
                        values.insert(key, value);
                    }
                }
            }
        }
        values
    }
}
