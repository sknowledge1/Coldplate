use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::leakshield::{
    FEED_ENDPOINT, FEED_LEN, ParseError, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, Status,
    USB_PRODUCT_ID, USB_VENDOR_ID,
};

use crate::hidraw::{self, Hidraw};
use crate::usbfs;

const FEED_TIMEOUT: Duration = Duration::from_millis(1000);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    NoStatus,
    Status(ParseError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            // i18n: error reason
            Self::NoStatus => f.write_str(&tr("the LEAKSHIELD sent no status report in time")),
            Self::Status(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct LeakShield {
    hid: Hidraw,
}

impl LeakShield {
    pub fn selected(serial: Option<&str>) -> Result<hidraw::Found, String> {
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        Self::select(&nodes, serial).cloned()
    }

    // Its other HID interface acts as a keyboard. The kernel driver also takes protocol 0.
    pub fn select<'a>(
        nodes: &'a [hidraw::Found],
        serial: Option<&str>,
    ) -> Result<&'a hidraw::Found, String> {
        let mut matching = nodes.iter().filter(|f| {
            f.product_id == USB_PRODUCT_ID
                && serial.is_none_or(|s| f.serial == s)
                && interface_protocol(&f.hid) == Some(0)
        });
        let found = matching
            .next()
            .ok_or_else(|| tr("No matching LEAKSHIELD status interface was found."))?;
        if serial == Some("")
            || matching.next().is_some()
            || nodes.iter().any(|other| {
                other.product_id == USB_PRODUCT_ID
                    && serial.is_none_or(|s| other.serial == s)
                    && other.hid != found.hid
                    && (found.usb_device().is_empty() || other.usb_device() != found.usb_device())
            })
        {
            return Err(if serial.is_some() {
                tr("Coldplate needs a unique USB serial number to tell this LEAKSHIELD apart.")
            } else {
                tr(
                    "Several LEAKSHIELD devices are connected. Choose one with coldplatectl leakshield --serial NUMBER.",
                )
            });
        }
        Ok(found)
    }

    pub fn confirm(serial: Option<&str>, status: &Status) -> Result<(), String> {
        if status.firmware == 1 {
            return Err(tr(
                "The LEAKSHIELD reports firmware version 1. Wait for it to start.",
            ));
        }
        if serial.is_some_and(|s| status.serial_number() != s) {
            return Err(tr(
                "The serial numbers in the LEAKSHIELD status report and on USB differ.",
            ));
        }
        Ok(())
    }

    pub fn find() -> io::Result<Vec<PathBuf>> {
        let mut nodes: Vec<PathBuf> = hidraw::nodes(USB_VENDOR_ID)?
            .into_iter()
            .filter(|found| found.product_id == USB_PRODUCT_ID)
            .filter(|found| interface_protocol(&found.hid) == Some(0))
            .filter_map(|found| found.node)
            .collect();
        nodes.sort();
        Ok(nodes)
    }

    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            hid: Hidraw::open_read_only(path)?,
        })
    }

    pub fn path(&self) -> &Path {
        self.hid.path()
    }

    pub fn read_status_report(&mut self, timeout: Duration) -> Result<Vec<u8>, Error> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.hid.read_input_report(left)? {
                Some(report)
                    if report.first() == Some(&STATUS_REPORT_ID)
                        && report.len() >= STATUS_REPORT_MIN_LEN =>
                {
                    return Ok(report);
                }
                Some(_) => {}
                None => break,
            }
        }
        Err(Error::NoStatus)
    }

    pub fn read_status(&mut self, timeout: Duration) -> Result<Status, Error> {
        Status::parse(&self.read_status_report(timeout)?).map_err(Error::Status)
    }
}

fn interface_protocol(hid: &Path) -> Option<u8> {
    let interface = fs::canonicalize(hid).ok()?.parent()?.to_path_buf();
    let text = fs::read_to_string(interface.join("bInterfaceProtocol")).ok()?;
    u8::from_str_radix(text.trim(), 16).ok()
}

pub struct LeakShieldFeed {
    interface: usbfs::Interface,
}

impl LeakShieldFeed {
    pub fn open(hidraw_node: &Path) -> io::Result<Self> {
        let number = feed_interface(hidraw_node)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                // i18n: error reason; {0} is a USB endpoint number such as 0x02
                trf(
                    "the LEAKSHIELD's USB descriptors name no bulk OUT endpoint {0}, so nothing was sent",
                    &[&format!("{FEED_ENDPOINT:#04x}")],
                ),
            )
        })?;
        let node = usbfs::node_of_hidraw(hidraw_node)?;
        let interface = usbfs::Interface::claim(&node, number)?;
        if usbfs::node_of_hidraw(hidraw_node)? != node {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(Self { interface })
    }

    pub fn send(&self, packet: &[u8; FEED_LEN]) -> io::Result<()> {
        self.interface.bulk_out(FEED_ENDPOINT, packet, FEED_TIMEOUT)
    }
}

fn feed_interface(hidraw_node: &Path) -> io::Result<Option<u8>> {
    let name = hidraw_node
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a hidraw device node"))?;
    let usb_device = fs::canonicalize(
        Path::new("/sys/class/hidraw")
            .join(name)
            .join("device/../.."),
    )?;
    let endpoint = format!("ep_{FEED_ENDPOINT:02x}");
    for entry in fs::read_dir(&usb_device)? {
        let interface = entry?.path();
        let read = |file: &str| {
            fs::read_to_string(interface.join(file)).map(|text| text.trim().to_string())
        };
        let (Ok(kind), Ok(direction), Ok(number)) = (
            read(&format!("{endpoint}/type")),
            read(&format!("{endpoint}/direction")),
            read("bInterfaceNumber"),
        ) else {
            continue;
        };
        if kind == "Bulk"
            && direction == "out"
            && let Ok(number) = u8::from_str_radix(&number, 16)
        {
            return Ok(Some(number));
        }
    }
    Ok(None)
}
