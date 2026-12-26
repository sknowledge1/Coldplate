use std::ffi::{c_uint, c_void};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use coldplate_i18n::{trf, trn};

#[repr(C)]
struct BulkTransfer {
    endpoint: c_uint,
    len: c_uint,
    timeout_ms: c_uint,
    data: *mut c_void,
}

#[repr(C)]
struct ControlTransfer {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout_ms: u32,
    data: *mut c_void,
}

const fn ioctl_request(direction: u32, number: u32, size: usize) -> libc::Ioctl {
    ((direction << 30) | ((size as u32) << 16) | ((b'U' as u32) << 8) | number) as libc::Ioctl
}

const READ: u32 = 2;
const READ_WRITE: u32 = 3;
const CONTROL: libc::Ioctl = ioctl_request(READ_WRITE, 0, size_of::<ControlTransfer>());
const BULK: libc::Ioctl = ioctl_request(READ_WRITE, 2, size_of::<BulkTransfer>());
const CLAIM_INTERFACE: libc::Ioctl = ioctl_request(READ, 15, size_of::<c_uint>());
const RELEASE_INTERFACE: libc::Ioctl = ioctl_request(READ, 16, size_of::<c_uint>());

const USB_DEVICES: &str = "/sys/bus/usb/devices";
const HID_CLASS: u8 = 0x03;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbSeen {
    pub port: String,
    pub product_id: u16,
    pub bcd_device: Option<u16>,
    pub product: String,
    pub interface_count: Option<u8>,
    pub interface_classes: Vec<u8>,
}

impl UsbSeen {
    pub fn has_hid(&self) -> Option<bool> {
        if self.interface_classes.contains(&HID_CLASS) {
            return Some(true);
        }
        let complete = self
            .interface_count
            .is_some_and(|count| count > 0 && usize::from(count) == self.interface_classes.len());
        complete.then_some(false)
    }
}

pub fn usb_devices(vendor_id: u16) -> io::Result<Vec<UsbSeen>> {
    let root = Path::new(USB_DEVICES);
    let read = |folder: &Path, file: &str| {
        fs::read_to_string(folder.join(file)).map(|text| text.trim().to_string())
    };
    let hex =
        |text: io::Result<String>| -> Option<u16> { u16::from_str_radix(&text.ok()?, 16).ok() };
    let mut names: Vec<String> = fs::read_dir(root)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    let mut seen = Vec::new();
    for name in names.iter().filter(|name| !name.contains(':')) {
        let folder = root.join(name);
        if hex(read(&folder, "idVendor")) != Some(vendor_id) {
            continue;
        }
        let Some(product_id) = hex(read(&folder, "idProduct")) else {
            continue;
        };
        let prefix = format!("{name}:");
        let interface_classes = names
            .iter()
            .filter(|other| other.starts_with(&prefix))
            .filter_map(|other| {
                u8::from_str_radix(&read(&root.join(other), "bInterfaceClass").ok()?, 16).ok()
            })
            .collect();
        seen.push(UsbSeen {
            port: name.clone(),
            product_id,
            bcd_device: hex(read(&folder, "bcdDevice")),
            product: read(&folder, "product").unwrap_or_default(),
            interface_count: read(&folder, "bNumInterfaces")
                .ok()
                .and_then(|text| text.parse().ok()),
            interface_classes,
        });
    }
    Ok(seen)
}

pub fn node_of_hidraw(hidraw: &Path) -> io::Result<PathBuf> {
    let name = hidraw
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a hidraw device node"))?;
    node_in(
        &Path::new("/sys/class/hidraw")
            .join(name)
            .join("device/../.."),
    )
}

pub fn node_of_port(port: &str) -> io::Result<PathBuf> {
    node_in(&Path::new(USB_DEVICES).join(port))
}

fn node_in(usb_device: &Path) -> io::Result<PathBuf> {
    let number = |file: &str| -> io::Result<u32> {
        let text = fs::read_to_string(usb_device.join(file))?;
        text.trim().parse().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                // i18n: {0} is the name of a file the system keeps about a USB device
                trf("unexpected content in {0}", &[&file]),
            )
        })
    };
    Ok(PathBuf::from(format!(
        "/dev/bus/usb/{:03}/{:03}",
        number("busnum")?,
        number("devnum")?
    )))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceRead {
    Descriptor { value: u16, index: u16 },
    Vendor { code: u8, index: u16 },
}

pub struct Usb {
    file: File,
}

impl Usb {
    pub fn open(node: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(node)?;
        Ok(Self { file })
    }

    pub fn read(&self, what: DeviceRead, length: u16) -> io::Result<Vec<u8>> {
        const TIMEOUT_MS: u32 = 2000;
        let (request_type, request, value, index) = match what {
            DeviceRead::Descriptor { value, index } => (0x80, 6, value, index),
            DeviceRead::Vendor { code, index } => (0xC0, code, 0, index),
        };
        let mut data = vec![0u8; usize::from(length)];
        let mut transfer = ControlTransfer {
            request_type,
            request,
            value,
            index,
            length,
            timeout_ms: TIMEOUT_MS,
            data: data.as_mut_ptr().cast(),
        };
        // SAFETY: `transfer` is a valid usbdevfs_ctrltransfer. Its request
        // type always reads, and `data` is valid for writes of `length` bytes.
        let len = unsafe { libc::ioctl(self.file.as_raw_fd(), CONTROL, &mut transfer) };
        if len < 0 {
            return Err(io::Error::last_os_error());
        }
        data.truncate(len as usize);
        Ok(data)
    }
}

pub struct Interface {
    file: File,
    number: c_uint,
}

impl Interface {
    pub fn claim(node: &Path, number: u8) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(node)?;
        let mut interface = c_uint::from(number);
        // SAFETY: the request takes a pointer to one unsigned int, which
        // `interface` is for the duration of the call.
        let result = unsafe { libc::ioctl(file.as_raw_fd(), CLAIM_INTERFACE, &mut interface) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            file,
            number: interface,
        })
    }

    pub(crate) fn bulk_out(&self, endpoint: u8, data: &[u8], timeout: Duration) -> io::Result<()> {
        let sent = self.transfer(
            endpoint & 0x7F,
            data.as_ptr().cast_mut(),
            data.len(),
            timeout,
        )?;
        if sent != data.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                trn(
                    "only {0} of {n} byte was sent",
                    "only {0} of {n} bytes were sent",
                    data.len(),
                    &[&sent],
                ),
            ));
        }
        Ok(())
    }

    pub fn bulk_in(&self, endpoint: u8, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.transfer(endpoint | 0x80, buffer.as_mut_ptr(), buffer.len(), timeout)
    }

    fn transfer(
        &self,
        endpoint: u8,
        data: *mut u8,
        len: usize,
        timeout: Duration,
    ) -> io::Result<usize> {
        let mut transfer = BulkTransfer {
            endpoint: c_uint::from(endpoint),
            len: c_uint::try_from(len)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "transfer too large"))?,
            timeout_ms: c_uint::try_from(timeout.as_millis()).unwrap_or(c_uint::MAX),
            data: data.cast(),
        };
        // SAFETY: `transfer` is a valid usbdevfs_bulktransfer, and `data` is
        // valid for `len` bytes for the duration of the call: reads for an
        // OUT endpoint, writes for an IN endpoint, as the callers guarantee.
        let result = unsafe { libc::ioctl(self.file.as_raw_fd(), BULK, &mut transfer) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(result as usize)
    }
}

impl Drop for Interface {
    fn drop(&mut self) {
        // SAFETY: as in `claim`.
        unsafe { libc::ioctl(self.file.as_raw_fd(), RELEASE_INTERFACE, &mut self.number) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn requests_use_the_kernels_numbers() {
        assert_eq!(CONTROL as u32, 0xC018_5500);
        assert_eq!(BULK as u32, 0xC018_5502);
    }
}
