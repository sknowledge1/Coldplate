use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write as _};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};
use coldplate_proto::devices::USB_VENDOR_ID;
use serde::{Deserialize, Serialize};

use crate::record::{Fault, Link, Time};
use crate::trial::keep::{
    Choice, GAP, How, Keep, Kept, Login, Program, RESTORE, Restored, restore, standing, stem,
    unfinished,
};
use crate::trial::{AQUAERO, AQUASTREAM_XT, LEAKSHIELD};

const GUARD: &str = "COLDPLATE_COLLECT_GUARD";
const SYSTEM: &str = "/sys/bus/usb/devices";
const HID: u8 = 3;
const SEND: u8 = 2;
const ANSWER: u32 = 2_000;
const LISTEN: u32 = 2_500;
const TRIES: u8 = 3;

const fn code(direction: u32, number: u32, size: usize) -> libc::Ioctl {
    (direction << 30 | (size as u32) << 16 | (b'U' as u32) << 8 | number) as libc::Ioctl
}

#[repr(C)]
struct ControlTransfer {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout: u32,
    data: *mut libc::c_void,
}

#[repr(C)]
struct BulkTransfer {
    endpoint: u32,
    length: u32,
    timeout: u32,
    data: *mut libc::c_void,
}

#[repr(C)]
struct Take {
    interface: u32,
    flags: u32,
    driver: [u8; 256],
}

#[repr(C)]
struct Driver {
    interface: i32,
    code: i32,
    data: *mut libc::c_void,
}

const CONTROL: libc::Ioctl = code(3, 0, size_of::<ControlTransfer>());
const BULK: libc::Ioctl = code(3, 2, size_of::<BulkTransfer>());
const RELEASE: libc::Ioctl = code(2, 16, size_of::<u32>());
const DRIVER: libc::Ioctl = code(3, 18, size_of::<Driver>());
const TAKE: libc::Ioctl = code(2, 27, size_of::<Take>());
const CONNECT: i32 = 0x5517;
const EXCEPT: u32 = 2;

fn fault(error: &io::Error) -> Fault {
    match error.raw_os_error() {
        Some(libc::EPIPE) => Fault::Refused,
        Some(libc::ETIMEDOUT | libc::EPROTO | libc::EILSEQ | libc::EOVERFLOW | libc::EIO) => {
            Fault::NoAnswer
        }
        Some(libc::ENODEV | libc::ESHUTDOWN | libc::ENOENT) => Fault::Gone,
        _ => Fault::Other(error.to_string()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    number: u8,
    class: u8,
    protocol: u8,
    listen: Option<(u8, usize)>,
    bulk: bool,
}

fn parts(descriptors: &[u8]) -> Vec<Part> {
    let mut found: Vec<Part> = Vec::new();
    let mut at = 18;
    let mut first = true;
    while let Some(&[size, kind]) = descriptors.get(at..at + 2) {
        let Some(part) = descriptors.get(at..at + usize::from(size)) else {
            break;
        };
        match (kind, part.len()) {
            (_, 0..2) => break,
            (4, 9..) => {
                first = part[3] == 0;
                if first {
                    found.push(Part {
                        number: part[2],
                        class: part[5],
                        protocol: part[7],
                        listen: None,
                        bulk: false,
                    });
                }
            }
            (5, 7..) if first => {
                if let Some(last) = found.last_mut() {
                    let size = usize::from(u16::from_le_bytes([part[4], part[5]]) & 0x7FF);
                    match (part[3] & 3, part[2] & 0x80 != 0) {
                        (3, true) => last.listen = Some((part[2], size)),
                        (2, false) => last.bulk |= part[2] == SEND,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        at += usize::from(size);
    }
    found
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Spot {
    pub node: PathBuf,
    pub port: String,
    pub product: u16,
    pub serial: String,
}

impl Spot {
    pub fn all() -> Vec<Self> {
        let mut found: Vec<Self> = fs::read_dir(SYSTEM)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| Self::at(&entry.path()))
            .collect();
        found.sort_by(|a, b| a.port.cmp(&b.port));
        found
    }

    fn of(kept: &Kept, spots: &[Self]) -> Option<Self> {
        let base = &kept.baseline;
        let same = |s: &&Self| s.product == base.product && s.serial == base.serial;
        let mut found = spots.iter().filter(same);
        found.next().filter(|_| found.next().is_none()).cloned()
    }

    fn at(folder: &Path) -> Option<Self> {
        let read = |file: &str| {
            let text = fs::read_to_string(folder.join(file)).ok()?;
            Some(text.trim().to_owned())
        };
        let hex = |file| u16::from_str_radix(&read(file)?, 16).ok();
        if hex("idVendor")? != USB_VENDOR_ID {
            return None;
        }
        let number = |file| read(file)?.parse::<u16>().ok();
        let (bus, device) = (number("busnum")?, number("devnum")?);
        Some(Self {
            node: format!("/dev/bus/usb/{bus:03}/{device:03}").into(),
            port: folder.file_name()?.to_str()?.to_owned(),
            product: hex("idProduct")?,
            serial: read("serial").unwrap_or_default(),
        })
    }

    fn open(&self) -> io::Result<File> {
        OpenOptions::new().read(true).write(true).open(&self.node)
    }

    fn driver(&self, interface: u8) -> Option<String> {
        let start = format!("{}:", self.port);
        let end = format!(".{interface}");
        let folder = fs::read_dir(SYSTEM)
            .ok()?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|name| name.starts_with(&start) && name.ends_with(&end))?;
        let driver = fs::canonicalize(Path::new(SYSTEM).join(folder).join("driver")).ok()?;
        Some(driver.file_name()?.to_str()?.to_owned())
    }

    fn free(&self, parts: &[Part]) -> Result<(), String> {
        let held = |p: &Part| self.driver(p.number).as_deref() == Some("usbfs");
        if parts.iter().filter(|p| p.class == HID).any(held) {
            return Err(in_use());
        }
        Ok(())
    }
}

fn in_use() -> String {
    tr("Another program or a virtual machine uses this device. Close it and start again.")
}

fn refused(error: &io::Error) -> String {
    if error.raw_os_error() == Some(libc::EBUSY) {
        in_use()
    } else {
        trf("Linux refused access to the device: {0}", &[error])
    }
}

struct Usb {
    file: File,
    spot: Spot,
    parts: Vec<Part>,
    status: Part,
}

impl Usb {
    fn open(spot: &Spot) -> Result<Self, String> {
        let file = spot.open().map_err(|e| refused(&e))?;
        Self::with(file, spot)
    }

    fn with(mut file: File, spot: &Spot) -> Result<Self, String> {
        let mut descriptors = Vec::new();
        io::Seek::rewind(&mut file)
            .and_then(|()| (&file).take(65_536).read_to_end(&mut descriptors))
            .map_err(|e| e.to_string())?;
        let mut parts = parts(&descriptors);
        let kept = |p: &Part| match spot.product {
            LEAKSHIELD => p.class == HID && p.protocol != 0,
            AQUAERO => p.number != 2,
            _ => false,
        };
        parts.retain(|p| !kept(p));
        let status = parts
            .iter()
            .find(|p| {
                p.class == HID
                    && (spot.product == AQUAERO
                        || p.protocol == 0 && (p.listen.is_some() || spot.product == AQUASTREAM_XT))
            })
            .copied()
            .ok_or_else(|| tr("The device has no interface for readings."))?;
        Ok(Self {
            file,
            spot: spot.clone(),
            parts,
            status,
        })
    }

    fn ioctl<T>(&self, code: libc::Ioctl, argument: &mut T) -> io::Result<usize> {
        // SAFETY: every caller passes the structure this request code names,
        // and its buffers outlive the call.
        let done =
            unsafe { libc::ioctl(self.file.as_raw_fd(), code, std::ptr::from_mut(argument)) };
        usize::try_from(done).map_err(|_| io::Error::last_os_error())
    }

    fn control(&self, out: bool, kind: u16, id: u8, data: &mut [u8]) -> io::Result<usize> {
        let mut transfer = ControlTransfer {
            request_type: if out { 0x21 } else { 0xA1 },
            request: if out { 0x09 } else { 0x01 },
            value: kind << 8 | u16::from(id),
            index: self.status.number.into(),
            length: data.len() as u16,
            timeout: ANSWER,
            data: data.as_mut_ptr().cast(),
        };
        self.ioctl(CONTROL, &mut transfer)
    }

    fn transfer(&self, endpoint: u8, data: &mut [u8], timeout: u32) -> io::Result<usize> {
        let mut transfer = BulkTransfer {
            endpoint: endpoint.into(),
            length: data.len() as u32,
            timeout,
            data: data.as_mut_ptr().cast(),
        };
        self.ioctl(BULK, &mut transfer)
    }

    fn take(&self, interface: u8) -> io::Result<()> {
        let mut take = Take {
            interface: interface.into(),
            flags: EXCEPT,
            driver: [0; 256],
        };
        take.driver[..5].copy_from_slice(b"usbfs");
        self.ioctl(TAKE, &mut take).map(drop)
    }

    fn take_all(&self) -> Result<(), String> {
        self.spot.free(&self.parts)?;
        let (hid, other): (Vec<Part>, Vec<Part>) = self.parts.iter().partition(|p| p.class == HID);
        for part in hid {
            self.take(part.number).map_err(|e| refused(&e))?;
        }
        for part in other {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                match self.take(part.number) {
                    Ok(()) => break,
                    Err(e) if e.raw_os_error() == Some(libc::EBUSY) && Instant::now() < end => {
                        std::thread::sleep(Duration::from_millis(250));
                    }
                    Err(e) => return Err(refused(&e)),
                }
            }
        }
        let whole = |p: &Part| self.spot.driver(p.number).as_deref() == Some("usbfs");
        if self.parts.iter().all(whole) {
            Ok(())
        } else {
            Err(in_use())
        }
    }

    fn give_back(&self) -> bool {
        for part in &self.parts {
            _ = self.ioctl(RELEASE, &mut u32::from(part.number));
        }
        let hid = || self.parts.iter().filter(|p| p.class == HID);
        for _ in 0..20 {
            for part in hid().filter(|p| self.spot.driver(p.number).is_none()) {
                let mut driver = Driver {
                    interface: part.number.into(),
                    code: CONNECT,
                    data: std::ptr::null_mut(),
                };
                _ = self.ioctl(DRIVER, &mut driver);
            }
            if hid().all(|p| self.spot.driver(p.number).is_some()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        false
    }
}

struct Ear {
    heard: Receiver<Result<Vec<u8>, Fault>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Ear {
    fn new(usb: &Arc<Usb>) -> Self {
        let (send, heard) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (usb, end, failed) = (usb.clone(), stop.clone(), send.clone());
        let thread = usb.status.listen.and_then(|(endpoint, _)| {
            let listen = move || {
                let mut buffer = vec![0; 4_096];
                while !end.load(Ordering::Relaxed) {
                    let one = match usb.transfer(endpoint, &mut buffer, LISTEN) {
                        Ok(0) => continue,
                        Ok(size) => Ok(buffer[..size].to_vec()),
                        Err(e) => match fault(&e) {
                            Fault::NoAnswer => continue,
                            other => Err(other),
                        },
                    };
                    let last = one.is_err();
                    if send.send(one).is_err() || last {
                        break;
                    }
                }
            };
            match std::thread::Builder::new().spawn(listen) {
                Ok(thread) => Some(thread),
                Err(e) => {
                    _ = failed.send(Err(Fault::Other(e.to_string())));
                    None
                }
            }
        });
        Self {
            heard,
            stop,
            thread,
        }
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            _ = thread.join();
        }
    }
}

struct Wire {
    usb: Arc<Usb>,
    ear: Ear,
    gone: bool,
}

impl Wire {
    fn new(usb: Usb) -> Self {
        let usb = Arc::new(usb);
        Self {
            ear: Ear::new(&usb),
            usb,
            gone: false,
        }
    }

    fn set(&mut self, kind: u16, report: &[u8]) -> Result<(), Fault> {
        let id = report.first().copied().ok_or(Fault::Refused)?;
        let mut data = report.to_vec();
        match self.usb.control(true, kind, id, &mut data) {
            Ok(sent) if sent == report.len() => Ok(()),
            Ok(_) => Err(Fault::NoAnswer),
            Err(e) => Err(fault(&e)),
        }
    }
}

impl Link for Wire {
    fn feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        let mut data = vec![0; len];
        let size = self
            .usb
            .control(false, 3, id, &mut data)
            .map_err(|e| fault(&e))?;
        data.truncate(size);
        Ok(data)
    }

    fn set_feature(&mut self, report: &[u8]) -> Result<(), Fault> {
        self.set(3, report)
    }

    fn output(&mut self, report: &[u8]) -> Result<(), Fault> {
        self.set(2, report)
    }

    fn bulk(&mut self, packet: &[u8]) -> Result<(), Fault> {
        if !self.usb.parts.iter().any(|p| p.bulk) {
            return Err(Fault::Refused);
        }
        let mut data = packet.to_vec();
        match self.usb.transfer(SEND, &mut data, ANSWER) {
            Ok(sent) if sent == packet.len() => Ok(()),
            Ok(_) => Err(Fault::NoAnswer),
            Err(e) => Err(fault(&e)),
        }
    }

    fn input(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, Fault> {
        if self.gone {
            return Err(Fault::Gone);
        }
        let heard = if wait.is_zero() {
            match self.ear.heard.try_recv() {
                Ok(one) => Some(one),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) if self.usb.status.listen.is_none() => None,
                Err(TryRecvError::Disconnected) => Some(Err(Fault::Gone)),
            }
        } else {
            self.ear.heard.recv_timeout(wait).ok()
        };
        match heard {
            Some(Err(fault)) => {
                self.gone = true;
                Err(fault)
            }
            Some(Ok(report)) => Ok(Some(report)),
            None => Ok(None),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Duty {
    spot: Spot,
    state: PathBuf,
    config: PathBuf,
    restores: bool,
}

pub(crate) struct Claim {
    wire: Option<Wire>,
    guard: Child,
    pipe: Option<UnixStream>,
}

impl Claim {
    pub fn take(spot: &Spot, keep: &Keep, restores: bool) -> Result<Self, String> {
        if Path::new("/.flatpak-info").exists() {
            return Err(tr(
                "Tests need the standalone download. A Flatpak cannot restore a device after a crash.",
            ));
        }
        if restores && keep.unfinished(spot.product, &spot.serial) {
            return Err(unfinished());
        }
        let usb = Usb::open(spot)?;
        spot.free(&usb.parts)?;
        let duty = Duty {
            spot: spot.clone(),
            state: keep.folder().to_owned(),
            config: config(),
            restores,
        };
        let (guard, pipe) = hire(&usb.file, &duty)
            .map_err(|e| trf("The helper for a crash did not start: {0}", &[&e]))?;
        let mut claim = Self {
            wire: None,
            guard,
            pipe: Some(pipe),
        };
        usb.take_all()?;
        claim.wire = Some(Wire::new(usb));
        Ok(claim)
    }

    fn wire(&mut self) -> Result<&mut Wire, Fault> {
        self.wire.as_mut().ok_or(Fault::Gone)
    }

    fn guarded(&mut self) -> Result<(), Fault> {
        let alive = self.pipe.as_mut().is_some_and(
            |pipe| matches!(pipe.read(&mut [0]), Err(e) if e.kind() == io::ErrorKind::WouldBlock),
        );
        if alive {
            Ok(())
        } else {
            Err(Fault::Other(tr(
                "The helper that restores your settings after a crash ended.",
            )))
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let usb = self.wire.as_ref().map(|wire| wire.usb.clone());
        self.wire = None;
        self.pipe = None;
        let done = self.guard.wait().is_ok_and(|status| status.success());
        if let Some(usb) = usb.filter(|_| !done) {
            usb.give_back();
        }
    }
}

impl Link for Claim {
    fn feature(&mut self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        self.wire()?.feature(id, len)
    }
    fn set_feature(&mut self, report: &[u8]) -> Result<(), Fault> {
        self.wire()?.set_feature(report)
    }
    fn output(&mut self, report: &[u8]) -> Result<(), Fault> {
        self.wire()?.output(report)
    }
    fn bulk(&mut self, packet: &[u8]) -> Result<(), Fault> {
        self.wire()?.bulk(packet)
    }
    fn input(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, Fault> {
        self.guarded()?;
        self.wire()?.input(wait)
    }
}

fn copy_of_this_program() -> io::Result<OwnedFd> {
    // SAFETY: the name is a valid C string and the result is checked.
    let raw = unsafe { libc::memfd_create(c"coldplate-collect".as_ptr(), 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor is new and has no other owner.
    let copy = unsafe { OwnedFd::from_raw_fd(raw) };
    let mut file = File::from(copy);
    io::copy(&mut File::open("/proc/self/exe")?, &mut file)?;
    Ok(file.into())
}

fn hire(file: &File, duty: &Duty) -> io::Result<(Child, UnixStream)> {
    let start = |program: &str| -> io::Result<(Child, UnixStream)> {
        let (mut near, far) = UnixStream::pair()?;
        near.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut guard = Command::new(program)
            .args(std::env::args_os().skip(1))
            .env(GUARD, serde_json::to_string(duty)?)
            .env_remove(RESTORE)
            .current_dir("/")
            .stdin(Stdio::from(OwnedFd::from(far)))
            .stdout(Stdio::null())
            .stderr(Stdio::from(file.try_clone()?))
            .spawn()?;
        let mut ready = [0];
        match near.read_exact(&mut ready) {
            Ok(()) if ready == *b"r" => {
                near.set_nonblocking(true)?;
                Ok((guard, near))
            }
            other => {
                drop(near);
                _ = guard.kill();
                _ = guard.wait();
                Err(other
                    .err()
                    .unwrap_or_else(|| io::ErrorKind::InvalidData.into()))
            }
        }
    };
    if let Ok(copy) = copy_of_this_program()
        && let Ok(hired) = start(&format!("/proc/self/fd/{}", copy.as_raw_fd()))
    {
        return Ok(hired);
    }
    start("/proc/self/exe")
}

fn own_session() {
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM, libc::SIGPIPE] {
        // SAFETY: ignoring a signal installs no handler.
        unsafe { libc::signal(signal, libc::SIG_IGN) };
    }
    // SAFETY: setsid takes no arguments. It fails harmlessly for a leader.
    unsafe { libc::setsid() };
}

fn device_handle() -> io::Result<File> {
    // SAFETY: duplicating a descriptor touches no memory and the result is checked.
    let raw = unsafe { libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 3) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    let quiet = OpenOptions::new().write(true).open("/dev/null")?;
    // SAFETY: both descriptors are open, and nothing else uses number 2 yet.
    if unsafe { libc::dup2(quiet.as_raw_fd(), 2) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor is new and has no other owner.
    Ok(unsafe { File::from_raw_fd(raw) })
}

fn note(folder: &Path, text: &str) {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join("restore.log"));
    if let Ok(mut file) = file {
        _ = writeln!(file, "{text}");
    }
}

fn guard(duty: &Duty) -> Result<(), String> {
    own_session();
    let file = device_handle().map_err(|e| e.to_string())?;
    let mut pipe = io::stdin().lock();
    let usb = Usb::with(file, &duty.spot);
    {
        // SAFETY: descriptor 0 is this process's end of the pair and stays open
        // until the process ends, so it is never closed twice.
        let near = std::mem::ManuallyDrop::new(unsafe { UnixStream::from_raw_fd(0) });
        (&*near).write_all(b"r").map_err(|e| e.to_string())?;
    }
    _ = io::copy(&mut pipe, &mut io::sink());
    let keep = Keep::at(duty.state.clone())?;
    let kept = keep
        .find(duty.spot.product, &duty.spot.serial)
        .filter(|_| duty.restores);
    let mut failed = None;
    if let Ok(usb) = usb {
        let usb = if let Some(kept) = &kept {
            let mut wire = Wire::new(usb);
            let how = How {
                held: true,
                ..How::default()
            };
            match put_back(kept, &mut wire, &keep, how) {
                Ok(Restored::Standing) => note(&duty.state, &standing()),
                end => failed = end.err(),
            }
            wire.usb.clone()
        } else {
            Arc::new(usb)
        };
        usb.give_back();
    }
    let login = login(&duty.config, None);
    if let Some(why) = failed {
        note(&duty.state, &why);
        return recover(&keep, &login, Duration::from_secs(60), false);
    }
    if !keep.waits() {
        login.remove();
    }
    Ok(())
}

fn put_back(kept: &Kept, link: &mut dyn Link, keep: &Keep, how: How) -> Result<Restored, String> {
    let base = &kept.baseline;
    let clock = Clock::default();
    if how.held {
        clock.wait(GAP);
    }
    if how.held && !base.safe.is_empty() && base.safe != base.settings {
        _ = link.set_feature(&base.safe);
        clock.wait(GAP);
    }
    let (end, _) = restore(kept, link, &clock, how)?;
    match end {
        Restored::Standing => {}
        Restored::Ask(_) if how.by_hand => {}
        Restored::Ask(_) => keep.mark_asked(kept)?,
        _ => keep.settle(base.product, &base.serial)?,
    }
    Ok(end)
}

fn once(
    spot: &Spot,
    kept: &Kept,
    keep: &Keep,
    how: How,
    guarded: bool,
) -> Result<Restored, String> {
    if guarded {
        let mut claim = Claim::take(spot, keep, false)?;
        return put_back(kept, &mut claim, keep, how);
    }
    let mut wire = Wire::new(Usb::open(spot)?);
    let done = wire
        .usb
        .take_all()
        .and_then(|()| put_back(kept, &mut wire, keep, how));
    let usb = wire.usb.clone();
    drop(wire);
    usb.give_back();
    done
}

pub(crate) fn finish(kept: &Kept, keep: &Keep, choice: Option<Choice>) -> Result<Restored, String> {
    let spot = Spot::of(kept, &Spot::all()).ok_or_else(|| tr("The device is not connected."))?;
    let how = How {
        by_hand: true,
        choice,
        ..How::default()
    };
    let end = once(&spot, kept, keep, how, true)?;
    if !keep.waits() {
        login(&config(), None).remove();
    }
    Ok(end)
}

pub(crate) fn discard(kept: &Kept, keep: &Keep) -> Result<(), String> {
    keep.settle(kept.baseline.product, &kept.baseline.serial)?;
    if !keep.waits() {
        login(&config(), None).remove();
    }
    Ok(())
}

fn recover(keep: &Keep, login: &Login, wait: Duration, guarded: bool) -> Result<(), String> {
    let end = Instant::now() + wait;
    let mut tries: BTreeMap<String, u8> = BTreeMap::new();
    let mut last = tr("The device is not connected.");
    loop {
        let spots = Spot::all();
        let mut open = false;
        for kept in keep.pending().iter().filter(|kept| !kept.asked()) {
            let base = &kept.baseline;
            let tried = tries.entry(stem(base.product, &base.serial)).or_default();
            if *tried >= TRIES {
                continue;
            }
            open = true;
            let Some(spot) = Spot::of(kept, &spots) else {
                continue;
            };
            if let Err(e) = spot.open() {
                last = refused(&e);
                continue;
            }
            *tried += 1;
            match once(&spot, kept, keep, How::default(), guarded) {
                Ok(Restored::Ask(places)) => {
                    last = trf(
                        "Another program changed these settings after the tests: {0}. Start the collector to decide.",
                        &[&places.join(", ")],
                    );
                    note(keep.folder(), &last);
                }
                Ok(_) => {}
                Err(why) => {
                    note(keep.folder(), &why);
                    last = why;
                }
            }
        }
        if !keep.waits() {
            login.remove();
            return if keep.pending().is_empty() {
                Ok(())
            } else {
                Err(last)
            };
        }
        if !open || Instant::now() >= end {
            return Err(last);
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

fn config() -> PathBuf {
    let manager = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|shown| shown.status.success());
    let folder = match manager {
        Some(shown) => String::from_utf8_lossy(&shown.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("XDG_CONFIG_HOME=").map(PathBuf::from)),
        None => std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
    };
    folder
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
        .unwrap_or_default()
}

fn login(config: &Path, program: Option<Program>) -> Login {
    let run = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    Login {
        config: config.to_owned(),
        systemd: Path::new("/run/systemd/system").exists()
            && run.is_some_and(|run| run.join("systemd").exists()),
        program: program.unwrap_or_else(|| Program {
            path: PathBuf::new(),
            arguments: Vec::new(),
        }),
    }
}

pub(crate) fn login_start(arguments: &[&str]) -> Result<Login, String> {
    let path = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| std::env::current_exe().ok())
        .ok_or_else(|| tr("The collector does not find its own file."))?;
    let arguments = arguments.iter().map(ToString::to_string).collect();
    let login = login(&config(), Some(Program { path, arguments }));
    let root = fs::metadata("/proc/self").map_or(true, |me| me.uid() == 0);
    if root || !login.systemd && std::env::var_os("XDG_CURRENT_DESKTOP").is_none() {
        return Err(tr(
            "Tests need your own login, which puts your settings back after a crash. Start the collector as a normal user, without sudo.",
        ));
    }
    Ok(login)
}

pub(crate) fn started_for_restore() -> Option<bool> {
    let done = if let Some(duty) = std::env::var_os(GUARD) {
        let duty = serde_json::from_str(&duty.to_string_lossy()).ok()?;
        guard(&duty).is_ok()
    } else if std::env::var_os(RESTORE).is_some_and(|v| v == "1") {
        let wait = Duration::from_secs(120);
        Keep::open().is_ok_and(|keep| recover(&keep, &login(&config(), None), wait, true).is_ok())
    } else {
        return None;
    };
    Some(done)
}

pub(crate) struct Clock(Instant);

impl Default for Clock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Time for Clock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

static ASKED: AtomicBool = AtomicBool::new(false);

extern "C" fn ask_to_stop(_: libc::c_int) {
    ASKED.store(true, Ordering::Relaxed);
}

pub(crate) fn signals() -> &'static AtomicBool {
    let handler: extern "C" fn(libc::c_int) = ask_to_stop;
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
        // SAFETY: the handler only stores into an atomic, which is allowed in a
        // signal handler.
        unsafe { libc::signal(signal, handler as libc::sighandler_t) };
    }
    &ASKED
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interfaces(product: u16, parts: &[(u8, u8, u8)]) -> Result<Usb, String> {
        let mut bytes = vec![0; 18];
        bytes.extend([9, 2, 0, 0, parts.len() as u8, 1, 0, 0, 0]);
        for &(number, class, protocol) in parts {
            bytes.extend([9, 4, number, 0, 1, class, 0, protocol, 0]);
            let (endpoint, kind) = if class == HID {
                (0x81 + number, 3)
            } else {
                (SEND, 2)
            };
            bytes.extend([7, 5, endpoint, kind, 64, 0, 1]);
        }
        let path =
            std::env::temp_dir().join(format!("coldplate-parts-{}-{product}", std::process::id()));
        fs::write(&path, bytes).unwrap();
        let file = File::open(&path).unwrap();
        fs::remove_file(path).unwrap();
        let spot = Spot {
            node: PathBuf::new(),
            port: String::new(),
            product,
            serial: String::new(),
        };
        Usb::with(file, &spot)
    }

    #[test]
    fn a_leakshield_keeps_its_keyboard_so_a_leak_still_ends_the_computer() {
        for (status, keyboard) in [(1, 2), (2, 1)] {
            let usb = interfaces(
                LEAKSHIELD,
                &[(0, 255, 0), (status, HID, 0), (keyboard, HID, 1)],
            )
            .unwrap();
            let taken: Vec<_> = usb.parts.iter().map(|p| p.number).collect();
            assert_eq!(taken, [0, status]);
            assert_eq!(usb.status.number, status);
            assert!(usb.parts[0].bulk);
        }
        assert!(interfaces(LEAKSHIELD, &[(0, 255, 0), (1, HID, 1)]).is_err());
    }

    #[test]
    fn an_aquaero_keeps_its_keyboard_and_system_control() {
        let usb = interfaces(AQUAERO, &[(0, HID, 1), (1, HID, 0), (2, HID, 0)]).unwrap();
        let taken: Vec<_> = usb.parts.iter().map(|p| p.number).collect();
        assert_eq!((taken, usb.status.number), (vec![2], 2));
    }
}
