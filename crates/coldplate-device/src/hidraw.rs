use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf, trn};
use coldplate_proto::versions::{Look, of_firmware};

use crate::error::Error;
use crate::usbfs::{DeviceRead, Usb};

mod clock;
mod reservation;

pub use clock::{Unsent, sent_nothing};
pub use reservation::{HeldByColdplate, held_by};

const MAX_REPORT_LEN: usize = (1 << 14) - 1;

pub const CONTROL_SPACING: Duration = Duration::from_millis(200);

pub fn find(vendor_id: u16, product_id: u16) -> io::Result<Vec<PathBuf>> {
    let mut nodes: Vec<PathBuf> = nodes(vendor_id)?
        .into_iter()
        .filter(|found| found.product_id == product_id)
        .filter_map(|found| found.node)
        .collect();
    nodes.sort();
    Ok(nodes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub product_id: u16,
    pub name: String,
    pub serial: String,
    pub driver: String,
    pub node: Option<PathBuf>,
    pub hid: PathBuf,
    pub usb_interface: String,
}

pub fn interface_number(usb_interface: &str) -> Option<u8> {
    let (_, configuration) = usb_interface.rsplit_once(':')?;
    configuration.rsplit_once('.')?.1.parse().ok()
}

impl Found {
    pub fn usb_device(&self) -> &str {
        self.usb_interface
            .split_once(':')
            .map_or(&self.usb_interface, |(device, _)| device)
    }

    pub(crate) fn interface_protocol(&self) -> Option<u8> {
        let device = fs::canonicalize(&self.hid).ok()?;
        let text = fs::read_to_string(device.parent()?.join("bInterfaceProtocol")).ok()?;
        u8::from_str_radix(text.trim(), 16).ok()
    }

    fn same_device(&self, other: &Found) -> bool {
        (!self.usb_interface.is_empty() && self.usb_device() == other.usb_device())
            || (self.product_id == other.product_id
                && !self.serial.is_empty()
                && self.serial == other.serial)
    }
}

fn described(uevent: &str, vendor_id: u16, hid: &Path) -> Option<Found> {
    let value = |key: &str| {
        uevent
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or("")
    };
    let mut id = value("HID_ID").split(':');
    let (bus, vendor, product) = (id.next()?, id.next()?, id.next()?);
    if u16::from_str_radix(bus, 16).ok()? != 3
        || u32::from_str_radix(vendor, 16).ok()? != u32::from(vendor_id)
    {
        return None;
    }
    let node = fs::read_dir(hid.join("hidraw"))
        .ok()
        .and_then(|mut entries| entries.find_map(Result::ok))
        .map(|entry| Path::new("/dev").join(entry.file_name()));
    let usb_interface = fs::canonicalize(hid)
        .ok()
        .and_then(|path| Some(path.parent()?.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    Some(Found {
        product_id: u16::try_from(u32::from_str_radix(product, 16).ok()?).ok()?,
        name: value("HID_NAME").to_string(),
        serial: value("HID_UNIQ").to_string(),
        driver: value("DRIVER").to_string(),
        node,
        hid: hid.to_path_buf(),
        usb_interface,
    })
}

pub fn nodes(vendor_id: u16) -> io::Result<Vec<Found>> {
    let mut entries: Vec<_> = match fs::read_dir("/sys/bus/hid/devices") {
        Ok(entries) => entries.filter_map(Result::ok).collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    entries.sort_by_key(std::fs::DirEntry::file_name);
    Ok(entries
        .into_iter()
        .filter_map(|entry| {
            let hid = entry.path();
            let uevent = fs::read_to_string(hid.join("uevent")).ok()?;
            described(&uevent, vendor_id, &hid)
        })
        .collect())
}

pub(crate) fn status_interface<'a>(
    nodes: &'a [Found],
    matches: impl Fn(&Found) -> bool,
    serial: Option<&str>,
    label: &str,
    command: &str,
) -> Result<&'a Found, String> {
    let mut candidates = nodes
        .iter()
        .filter(|f| matches(f) && !matches!(f.interface_protocol(), Some(1 | 2)));
    let found = candidates.next().ok_or_else(|| not_connected(label))?;
    if serial == Some("")
        || candidates.next().is_some()
        || nodes.iter().any(|other| {
            matches(other)
                && other.hid != found.hid
                && (found.usb_device().is_empty() || other.usb_device() != found.usb_device())
        })
    {
        return Err(if serial.is_some() {
            trf(
                "Coldplate needs a unique USB serial number to tell this {0} apart.",
                &[&label],
            )
        } else {
            // i18n: {0} is the model and {1} is a command including the serial number option.
            trf(
                "Several devices of this model are connected ({0}). Choose one with {1}.",
                &[&label, &command],
            )
        });
    }
    Ok(found)
}

pub(crate) fn by_serial<'a>(
    nodes: &'a [Found],
    product_id: u16,
    serial: Option<&str>,
    label: &str,
    command: &str,
) -> Result<&'a Found, String> {
    let matches = |f: &Found| f.product_id == product_id && serial.is_none_or(|s| f.serial == s);
    status_interface(nodes, matches, serial, label, command)
}

pub fn not_connected(label: &str) -> String {
    // i18n: {0} is a model such as D5 NEXT
    trf("No matching {0} is connected.", &[&label])
}

pub(crate) fn serials_differ(label: &str) -> String {
    // i18n: {0} is a model such as D5 NEXT
    trf(
        "The serial numbers in the {0} status report and on USB differ.",
        &[&label],
    )
}

pub fn check_identity(
    label: &str,
    serial: &str,
    (first, second): (u16, u16),
    firmware: u16,
) -> Result<(), String> {
    if serial != format!("{first:05}-{second:05}")
        || !matches!(of_firmware(firmware), Look::Running(_))
    {
        // i18n: {0} is a model such as high flow NEXT
        return Err(trf(
            "The {0} did not confirm its USB serial number and running firmware.",
            &[&label],
        ));
    }
    Ok(())
}

pub(crate) fn open_selected(
    found: &Found,
    label: &str,
    open: impl Fn(&Path) -> io::Result<Hidraw>,
    how_to_install: fn() -> String,
    selected: impl Fn(Option<&str>) -> Result<Found, String>,
) -> Result<Hidraw, String> {
    let node = found
        .node
        .as_deref()
        .ok_or_else(|| trf("{0} has no hidraw device file.", &[&label]))?;
    let hid = open(node).map_err(|error| open_refused(node, &error, how_to_install))?;
    if selected(Some(&found.serial))? != *found {
        return Err(trf("The {0} connection changed. Try again.", &[&label]));
    }
    Ok(hid)
}

pub fn report_descriptor(device: &Found) -> io::Result<Vec<u8>> {
    fs::read(device.hid.join("report_descriptor"))
}

pub fn list(vendor_id: u16) -> io::Result<Vec<Found>> {
    Ok(devices(nodes(vendor_id)?))
}

pub fn devices(nodes: Vec<Found>) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for device in nodes {
        match found.iter_mut().find(|other| other.same_device(&device)) {
            Some(other) if other.node.is_none() && device.node.is_some() => *other = device,
            Some(_) => {}
            None => found.push(device),
        }
    }
    found
}

pub fn hidden_from_dev(node: &Path, error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        && node.parent() == Some(Path::new("/dev"))
        && node
            .file_name()
            .is_some_and(|name| Path::new("/sys/class/hidraw").join(name).exists())
}

pub fn open_refused(node: &Path, error: &io::Error, how_to_install: fn() -> String) -> String {
    if error.kind() == io::ErrorKind::PermissionDenied {
        // i18n: {0} is a device file such as /dev/hidraw3, {1} how to install the rule
        trf(
            "no permission to open {0}. Install the Coldplate udev rule, then try again. {1}",
            &[&node.display(), &how_to_install()],
        )
    } else if hidden_from_dev(node, error) {
        // i18n: {0} is a device file such as /dev/hidraw3; coldplatectl is a program name
        trf(
            "the kernel has {0}, but this environment's /dev does not show it. Run coldplatectl from a normal terminal",
            &[&node.display()],
        )
    } else {
        // i18n: {0} is a device file such as /dev/hidraw3, {1} the reason
        trf("cannot open {0}: {1}", &[&node.display(), error])
    }
}

pub struct Hidraw {
    file: File,
    path: PathBuf,
    pacing: Pacing,
}

impl Hidraw {
    pub fn open_read_only(path: impl Into<PathBuf>) -> io::Result<Self> {
        Self::open(path.into(), OpenOptions::new().read(true))
    }

    pub fn open_read_only_nonblocking(path: impl Into<PathBuf>) -> io::Result<Self> {
        Self::open(
            path.into(),
            OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK),
        )
    }

    pub fn open_read_write(path: impl Into<PathBuf>) -> io::Result<Self> {
        let hid = Self::open(path.into(), OpenOptions::new().read(true).write(true))?;
        hid.pacing.open_clock();
        Ok(hid)
    }

    pub fn open_direct(path: impl Into<PathBuf>) -> io::Result<Self> {
        let hid = Self::open_read_write(path)?;
        reservation::take_alone(&hid.file, &hid.path)?;
        hid.hold()?;
        Ok(hid)
    }

    pub fn open_for_service(path: impl Into<PathBuf>, write: bool) -> io::Result<Self> {
        let hid = if write {
            Self::open_read_write(path)?
        } else {
            Self::open_read_only(path)?
        };
        hid.reserve()?;
        if write {
            hid.hold()?;
        }
        Ok(hid)
    }

    fn open(path: PathBuf, options: &OpenOptions) -> io::Result<Self> {
        let file = options.open(&path)?;
        Ok(Self {
            pacing: Pacing::new(file.as_raw_fd(), path.clone()),
            file,
            path,
        })
    }

    #[must_use]
    pub fn with_pause_after_refusal(mut self, pause: Duration) -> Self {
        self.pacing.after_refusal = pause.max(CONTROL_SPACING);
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn report_descriptor(&self) -> io::Result<Vec<u8>> {
        let name = self.path.file_name().unwrap_or_default();
        fs::read(
            Path::new("/sys/class/hidraw")
                .join(name)
                .join("device/report_descriptor"),
        )
    }

    pub fn hold(&self) -> io::Result<()> {
        hold(&self.file)
    }

    pub fn reserve(&self) -> io::Result<()> {
        reservation::share(&self.file)
    }

    pub(crate) fn release(&self) -> io::Result<()> {
        self.file.unlock()
    }

    pub fn read_input_report(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        crate::completed(self.input(timeout))
    }

    pub(crate) fn read_status_report(
        &self,
        id: u8,
        label: &'static str,
        timeout: Duration,
    ) -> Result<Vec<u8>, Error> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.read_input_report(left)? {
                Some(report) if report.first() == Some(&id) => return Ok(report),
                Some(report) if !report.is_empty() => {}
                _ => break,
            }
        }
        Err(Error::NoStatus(label))
    }

    fn input(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let timeout_ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let mut pollfd = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            // SAFETY: `pollfd` is one valid, exclusively borrowed pollfd, and
            // the count passed is 1.
            let ready = unsafe { libc::poll(&mut pollfd, 1, timeout_ms) };
            match ready {
                0 => return Ok(None),
                n if n > 0 => break,
                _ => {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
            }
        }

        let mut report = vec![0u8; 4096];
        let len = (&self.file).read(&mut report)?;
        report.truncate(len);
        Ok(Some(report))
    }

    pub fn get_feature_report_if_idle(&self, report_id: u8, max_len: usize) -> io::Result<Vec<u8>> {
        self.hold()?;
        let result = self.get_feature_report(report_id, max_len);
        self.file.unlock()?;
        result
    }

    pub fn get_feature_report(&self, report_id: u8, max_len: usize) -> io::Result<Vec<u8>> {
        self.get_feature_report_with(report_id, max_len, read_refused)
    }

    pub fn read_usb(&self, usb: &Usb, what: DeviceRead, length: u16) -> io::Result<Vec<u8>> {
        self.pacing.run(read_refused, |go| {
            go()?;
            usb.read(what, length)
        })
    }

    pub(crate) fn get_feature_report_once(
        &self,
        report_id: u8,
        max_len: usize,
    ) -> io::Result<Vec<u8>> {
        self.get_feature_report_with(report_id, max_len, |_| false)
    }

    fn get_feature_report_with(
        &self,
        report_id: u8,
        max_len: usize,
        retry: fn(&io::Error) -> bool,
    ) -> io::Result<Vec<u8>> {
        if max_len == 0 || max_len > MAX_REPORT_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("feature report size must be between 1 and {MAX_REPORT_LEN} bytes"),
            ));
        }

        self.pacing.run(retry, |go| {
            go()?;
            let mut report = vec![0u8; max_len];
            report[0] = report_id;
            // SAFETY: the request encodes `max_len` as the buffer size, and
            // `report` is valid for writes of exactly that many bytes.
            let len = unsafe {
                libc::ioctl(
                    self.file.as_raw_fd(),
                    hidiocgfeature(max_len),
                    report.as_mut_ptr(),
                )
            };
            if len < 0 {
                return Err(io::Error::last_os_error());
            }
            report.truncate(len as usize);
            Ok(report)
        })
    }

    pub(crate) fn set_feature_report(&self, report: &[u8]) -> io::Result<()> {
        self.set_feature_report_with(report, write_refused, None)
    }

    pub(crate) fn set_feature_report_once(
        &self,
        report: &[u8],
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        self.set_feature_report_with(report, |_| false, Some(&mut check))
    }

    fn set_feature_report_with(
        &self,
        report: &[u8],
        retry: fn(&io::Error) -> bool,
        mut check: Option<&mut dyn FnMut() -> io::Result<()>>,
    ) -> io::Result<()> {
        if report.is_empty() || report.len() > MAX_REPORT_LEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("feature report size must be between 1 and {MAX_REPORT_LEN} bytes"),
            ));
        }
        let sent = self.pacing.run(retry, |go| {
            ready(go, &mut check)?;
            // SAFETY: the request encodes `report.len()` as the buffer size, and
            // `report` is valid for reads of exactly that many bytes. The kernel
            // only reads from the buffer for this request.
            let sent = unsafe {
                libc::ioctl(
                    self.file.as_raw_fd(),
                    hidiocsfeature(report.len()),
                    report.as_ptr(),
                )
            };
            if sent < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(sent)
        })?;
        if sent as usize != report.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                trn(
                    "only {0} of {n} byte of the feature report was sent",
                    "only {0} of {n} bytes of the feature report were sent",
                    report.len(),
                    &[&sent],
                ),
            ));
        }
        Ok(())
    }

    pub(crate) fn write_output_report(&mut self, report: &[u8]) -> io::Result<()> {
        self.write_output_report_with(report, None)
    }

    pub(crate) fn write_checked_output_report(
        &mut self,
        report: &[u8],
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        self.write_output_report_with(report, Some(&mut check))
    }

    fn write_output_report_with(
        &mut self,
        report: &[u8],
        mut check: Option<&mut dyn FnMut() -> io::Result<()>>,
    ) -> io::Result<()> {
        let sent = self.pacing.run(
            |_| false,
            |go| {
                ready(go, &mut check)?;
                (&self.file).write(report)
            },
        )?;
        if sent != report.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                trn(
                    "only {0} of {n} byte of the output report was sent",
                    "only {0} of {n} bytes of the output report were sent",
                    report.len(),
                    &[&sent],
                ),
            ));
        }
        Ok(())
    }
}

fn ready(
    go: &mut dyn FnMut() -> io::Result<bool>,
    check: &mut Option<&mut dyn FnMut() -> io::Result<()>>,
) -> io::Result<()> {
    if let Some(check) = check {
        check()?;
    }
    if go()?
        && let Some(check) = check
    {
        check()?;
        if go()? {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                Unsent(tr(
                    "The service paused twice while checking the change. Nothing was sent. Read the settings again.",
                )),
            ));
        }
    }
    Ok(())
}

struct Pacing {
    state: Mutex<(Instant, Box<clock::Clock>)>,
    device: RawFd,
    path: PathBuf,
    after_refusal: Duration,
    limits: clock::Limits,
}

impl Pacing {
    fn new(device: RawFd, path: PathBuf) -> Self {
        Self {
            state: Mutex::new((Instant::now(), Box::default())),
            device,
            path,
            after_refusal: CONTROL_SPACING,
            limits: clock::Limits::default(),
        }
    }

    fn open_clock(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.1.open(self.device, &self.path);
    }

    fn run<T>(
        &self,
        retry: fn(&io::Error) -> bool,
        mut operation: impl FnMut(&mut dyn FnMut() -> io::Result<bool>) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (next, clock) = &mut *state;
        let mut first: Option<io::Error> = None;
        loop {
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                thread::sleep(wait);
            }
            if let Err(error) = clock.begin(self.device, &self.path, self.limits) {
                return Err(first.unwrap_or(error));
            }
            let result =
                operation(&mut || clock.again_if_paused(self.device, &self.path, self.limits));
            clock.end();
            let pause = if result.is_ok() {
                CONTROL_SPACING
            } else {
                self.after_refusal
            };
            *next = Instant::now() + pause;
            match crate::completed(result) {
                Err(error) if first.is_none() && retry(&error) => first = Some(error),
                Err(error) if clock::sent_nothing(&error) => return Err(first.unwrap_or(error)),
                result => return result,
            }
        }
    }
}

fn read_refused(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EPIPE | libc::EIO | libc::EAGAIN)
    )
}

fn write_refused(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(libc::EPIPE | libc::EAGAIN))
}

pub fn held_by_coldplate(error: &io::Error) -> bool {
    held_by(error).is_some()
}

fn hold(file: &File) -> io::Result<()> {
    match file.try_lock() {
        Ok(()) => Ok(()),
        Err(fs::TryLockError::WouldBlock) => Err(reservation::busy(HeldByColdplate::Program)),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

fn hidiocgfeature(len: usize) -> libc::Ioctl {
    hid_feature_request(0x07, len)
}

fn hidiocsfeature(len: usize) -> libc::Ioctl {
    hid_feature_request(0x06, len)
}

fn hid_feature_request(number: u32, len: usize) -> libc::Ioctl {
    const READ_WRITE: u32 = 3;
    let request = (READ_WRITE << 30) | ((len as u32) << 16) | (u32::from(b'H') << 8) | number;
    request as libc::Ioctl
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) struct StandIn(PathBuf);

    impl StandIn {
        pub(super) fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
            File::create(&path).unwrap();
            Self(path)
        }
    }

    impl std::ops::Deref for StandIn {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for StandIn {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_refused_write_retries_once_and_a_timeout_never_retries() {
        for (error, attempts) in [(libc::EPIPE, 2), (libc::ETIMEDOUT, 1)] {
            let path = StandIn::new(&format!("pacing-errno-{error}"));
            let file = File::open(&path).unwrap();
            let pacing = Pacing {
                after_refusal: Duration::ZERO,
                ..Pacing::new(file.as_raw_fd(), path.to_path_buf())
            };
            let mut sent = 0;
            let result: io::Result<()> = pacing.run(write_refused, |_| {
                sent += 1;
                Err(io::Error::from_raw_os_error(error))
            });
            assert_eq!(sent, attempts, "errno {error}");
            assert_eq!(result.unwrap_err().raw_os_error(), Some(error));
        }
    }

    #[test]
    fn a_device_timeout_reports_progress_only_on_the_service_thread() {
        use std::cell::Cell;
        use std::rc::Rc;

        let path = StandIn::new("slow-device");
        let device = Hidraw::open_read_write(&*path).unwrap();
        let timeout = || {
            let result: io::Result<()> = device.pacing.run(write_refused, |_| {
                Err(io::Error::from_raw_os_error(libc::ETIMEDOUT))
            });
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        };
        let count = Rc::new(Cell::new(0));
        let progress = Rc::clone(&count);
        crate::with_request_progress(
            move || progress.set(progress.get() + 1),
            || {
                thread::scope(|scope| scope.spawn(timeout).join().unwrap());
                assert_eq!(count.get(), 0);
                timeout();
                assert_eq!(count.get(), 1);
            },
        );
        timeout();
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn a_single_attempt_checks_after_pacing_and_never_retries_a_refusal() {
        let path = StandIn::new("single-attempt");
        let device = Hidraw::open_read_write(&*path).unwrap();
        let start = Instant::now();
        device.pacing.run(|_| false, |_| Ok(())).unwrap();
        assert!(device.pacing.state.lock().unwrap().0 >= start + CONTROL_SPACING);
        let due = Instant::now() + Duration::from_millis(5);
        device.pacing.state.lock().unwrap().0 = due;
        let mut checks = 0;
        let result = device.set_feature_report_once(&[0x0b], || {
            assert!(Instant::now() >= due);
            checks += 1;
            Err(io::Error::from_raw_os_error(libc::EPIPE))
        });
        assert_eq!(result.unwrap_err().raw_os_error(), Some(libc::EPIPE));
        assert_eq!(checks, 1);
    }

    #[test]
    fn a_device_swapped_while_it_opens_is_refused() {
        let path = StandIn::new("swapped");
        let found = Found {
            product_id: 1,
            name: String::new(),
            serial: "10000-00001".into(),
            driver: String::new(),
            node: Some(path.to_path_buf()),
            hid: "/first".into(),
            usb_interface: String::new(),
        };
        let open = |now: Result<Found, String>| {
            open_selected(
                &found,
                "OCTO",
                |node| Hidraw::open_read_only(node),
                String::new,
                |serial| {
                    assert_eq!(serial, Some("10000-00001"));
                    now.clone()
                },
            )
        };
        assert!(open(Ok(found.clone())).is_ok());
        assert!(open(Err("gone".into())).is_err());
        let swapped = Found {
            hid: "/second".into(),
            ..found.clone()
        };
        assert!(open(Ok(swapped)).is_err());
    }

    #[test]
    fn a_report_confirms_the_whole_serial_number_and_running_firmware() {
        let check = |serial, firmware| check_identity("D5 NEXT", serial, (10000, 42), firmware);
        assert_eq!(check("10000-00042", 1019), Ok(()));
        for (serial, firmware) in [
            ("10000-00043", 1019),
            ("10001-00042", 1019),
            ("", 1019),
            ("10000-00042", 1),
        ] {
            assert!(check(serial, firmware).is_err(), "{serial:?} {firmware}");
        }
    }

    #[test]
    fn only_the_status_report_counts_as_status() {
        let path = StandIn::new("status-report");
        let read = |report: &[u8]| {
            fs::write(&path, report).unwrap();
            let device = Hidraw::open_read_only(&*path).unwrap();
            device.read_status_report(1, "AMPINEL", Duration::from_secs(1))
        };
        assert_eq!(read(&[1, 2, 3]).unwrap(), [1, 2, 3]);
        assert!(matches!(read(&[2, 1, 3]), Err(Error::NoStatus("AMPINEL"))));
    }

    #[test]
    fn a_second_holder_is_refused_until_the_first_lets_go() {
        let path = StandIn::new("hold");
        let first = Hidraw::open_read_write(&*path).unwrap();
        let second = Hidraw::open_read_write(&*path).unwrap();
        first.hold().unwrap();
        let refused = second.hold().unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::ResourceBusy);
        assert!(held_by_coldplate(&refused));
    }

    #[test]
    fn feature_reports_use_the_kernels_hidraw_requests() {
        assert_eq!(hidiocsfeature(1631) as u32, 0xC65F_4806);
        assert_eq!(hidiocgfeature(1631) as u32, 0xC65F_4807);
    }
}
