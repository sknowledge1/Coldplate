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

const fn ioctl_request(direction: u32, number: u32, size: usize) -> libc::Ioctl {
    ((direction << 30) | ((size as u32) << 16) | ((b'U' as u32) << 8) | number) as libc::Ioctl
}

const READ: u32 = 2;
const READ_WRITE: u32 = 3;
const BULK: libc::Ioctl = ioctl_request(READ_WRITE, 2, size_of::<BulkTransfer>());
const CLAIM_INTERFACE: libc::Ioctl = ioctl_request(READ, 15, size_of::<c_uint>());
const RELEASE_INTERFACE: libc::Ioctl = ioctl_request(READ, 16, size_of::<c_uint>());

pub fn node_of_hidraw(hidraw: &Path) -> io::Result<PathBuf> {
    let name = hidraw
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a hidraw device node"))?;
    let usb_device = Path::new("/sys/class/hidraw")
        .join(name)
        .join("device/../..");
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

    pub fn bulk_out(&self, endpoint: u8, data: &[u8], timeout: Duration) -> io::Result<()> {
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
