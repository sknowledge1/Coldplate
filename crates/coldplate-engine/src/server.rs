use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader, Write as _};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coldplate_device::octo::{Error as DeviceError, Octo, OctoBulk, Target};
use coldplate_device::{completed, hidraw, usbfs};
use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::{
    Audio, DeviceInfo, Event, HostSensorInfo, MOST_REQUEST_LINE, ProblemKind, Request, SeenDevice,
    read_message,
};
use coldplate_proto::devices::{self, USB_VENDOR_ID};
use coldplate_proto::octo::USB_PRODUCT_ID;
use coldplate_proto::octo::{
    LedController, Names, OVERRIDE_CHANNELS, Override, STATUS_FIRMWARE_OFFSET, STATUS_REPORT_ID,
    STATUS_REPORT_LEN, Settings, SoftwareSensor, SoftwareSensorValue, Status,
};
use coldplate_proto::versions::{self, Listening, NotRunning};

use crate::aquaero::{self, Watch};
use crate::audio::Capture;
use crate::desktop::{self, Asked, Desktop};
use crate::host::{HWMON_ROOT, HostSensor, Reader, Stalled};
use crate::hotkeys::{Keys, Report};
use crate::notify::Notify;
use crate::reviews::{NOBODY, failure};
use crate::session::{Port, Session, problem_kind, upper_first};
use crate::sleep::Sleep;
use crate::threads;
use crate::tray::Shown;
use crate::web::{Asking, Web};

mod instances;
mod routing;
#[cfg(test)]
mod tests;

const COMMAND_BUDGET: Duration = Duration::from_millis(100);
const COMMAND_QUEUE: usize = 128;
const POLL: Duration = Duration::from_millis(20);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(3);
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const SILENT_AFTER: Duration = Duration::from_millis(2500);
const SILENT_NOTED_AFTER: u8 = 3;
const REFUSED_RETRY_FIRST: Duration = Duration::from_secs(60);
const REFUSED_RETRY_MOST: Duration = Duration::from_secs(15 * 60);
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const HOST_INTERVAL: Duration = Duration::from_secs(1);
const LOOK_INTERVAL: Duration = Duration::from_secs(5);
const CHOICE_INTERVAL: Duration = Duration::from_secs(1);
const DESKTOP_INTERVAL: Duration = Duration::from_millis(200);
const CLIENT_QUEUE: usize = 1024;
const CLIENT_PAUSE: Duration = Duration::from_millis(100);
const LAST_LINES: Duration = Duration::from_secs(2);
const DROPPED_SOON: Duration = Duration::from_secs(30);
const DROPPED_IN_A_ROW: u8 = 3;
const STAYED: Duration = Duration::from_secs(60);
const GONE_LONG: Duration = Duration::from_secs(30);
const WEB_CLIENT: u64 = u64::MAX;
const ACCEPT_PAUSE: Duration = Duration::from_millis(100);

pub struct Release {
    pub why: String,
    pub comes_back: bool,
}

pub enum Command {
    OpenOcto {
        serial: String,
        safe_mode: bool,
        reply: SyncSender<Result<Commands, String>>,
    },
    Joined {
        client: u64,
        connected: Arc<AtomicBool>,
        resume: SyncSender<()>,
        sender: SyncSender<Arc<str>>,
        stream: UnixStream,
    },
    Request {
        client: u64,
        request: Request,
        queued: Instant,
    },
    Left {
        client: u64,
    },
    Quit {
        client: u64,
        sender: SyncSender<Arc<str>>,
        submitted: usize,
    },
    Hotkeys(Report, Instant),
    Sleep(Sleep),
    Desktop(Asked, Instant),
    Web(Asking),
    Note(String),
}

#[derive(Clone)]
pub struct Commands {
    normal: SyncSender<Command>,
    urgent: Sender<Command>,
    connected: Arc<()>,
}

pub struct Inbox {
    normal: Receiver<Command>,
    urgent: Receiver<Command>,
}

pub fn channel() -> (Commands, Inbox) {
    let (normal, requests) = mpsc::sync_channel(COMMAND_QUEUE);
    let (urgent, interrupts) = mpsc::channel();
    (
        Commands {
            normal,
            urgent,
            connected: Arc::default(),
        },
        Inbox {
            normal: requests,
            urgent: interrupts,
        },
    )
}

impl Commands {
    pub fn in_use(&self) -> bool {
        Arc::weak_count(&self.connected) > 0
    }

    pub fn send(&self, command: Command) -> bool {
        if command.urgent() {
            self.urgent.send(command).is_ok()
        } else {
            self.normal.send(command).is_ok()
        }
    }
}

impl Command {
    fn urgent(&self) -> bool {
        matches!(
            self,
            Self::Quit { .. } | Self::Sleep(_) | Self::Desktop(Asked::Stop(_), _)
        )
    }
}

impl Inbox {
    fn recv_timeout(&self, wait: Duration) -> Result<Command, RecvTimeoutError> {
        if let Ok(command) = self.urgent.try_recv() {
            return Ok(command);
        }
        self.normal.recv_timeout(wait)
    }

    pub(crate) fn batch(
        &self,
        start: Instant,
        last_status: Instant,
        mut handle: impl FnMut(Command) -> Option<Instant>,
    ) {
        let until = (start + COMMAND_BUDGET).min(last_status + HOST_INTERVAL);
        while let Ok(command) = self.recv_timeout(Duration::ZERO) {
            let interrupt = command.urgent();
            let Some(now) = handle(command) else { break };
            if interrupt || now >= until {
                break;
            }
        }
    }
}

pub enum Waiting {
    Go,
    Wait,
    Leave,
}

const HOLD_INTERVAL: Duration = Duration::from_millis(250);

pub fn hold_back(
    commands: &Inbox,
    reason: &str,
    mut look: impl FnMut() -> Waiting,
) -> Option<Vec<Command>> {
    let told = line_of(&Event::DeviceProblem {
        message: reason.to_string(),
        kind: ProblemKind::Other,
    });
    let mut earlier = Vec::new();
    let mut senders: HashMap<u64, SyncSender<Arc<str>>> = HashMap::new();
    loop {
        match look() {
            Waiting::Go => return Some(earlier),
            Waiting::Leave => return None,
            Waiting::Wait => {}
        }
        let command = match commands.recv_timeout(HOLD_INTERVAL) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                thread::sleep(HOLD_INTERVAL);
                continue;
            }
        };
        match &command {
            Command::Joined { client, sender, .. } => {
                senders.insert(*client, sender.clone());
            }
            Command::Left { client } => {
                senders.remove(client);
            }
            Command::Quit {
                sender, submitted, ..
            } => {
                if *submitted == 0 {
                    let _ = sender.try_send(line_of(&Event::Done));
                }
                let stopping = line_of(&Event::Stopping);
                for sender in senders.values() {
                    let _ = sender.try_send(Arc::clone(&stopping));
                }
                thread::sleep(Duration::from_millis(150));
                return None;
            }
            Command::Request {
                client,
                request: Request::Subscribe,
                ..
            } => {
                if let Some(sender) = senders.get(client) {
                    let _ = sender.try_send(Arc::clone(&told));
                }
            }
            _ => {}
        }
        earlier.push(command);
    }
}

pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    if UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            format!(
                "another Coldplate service already answers at {}",
                path.display()
            ),
        ));
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    UnixListener::bind(path)
}

pub fn accept_clients(listener: UnixListener, commands: Commands) -> io::Result<()> {
    threads::spawn("coldplate-accept", move || {
        let mut next_client = 0u64;
        let mut refusing = false;
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(stream) => stream,
                Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => continue,
                Err(error) => {
                    if !refusing {
                        eprintln!("could not take a client, waiting: {error}");
                        refusing = true;
                    }
                    thread::sleep(ACCEPT_PAUSE);
                    continue;
                }
            };
            next_client += 1;
            match serve_client(next_client, stream, commands.clone()) {
                Ok(()) if refusing => {
                    eprintln!("taking clients again");
                    refusing = false;
                }
                Ok(()) => {}
                Err(error) => {
                    if !refusing {
                        eprintln!("could not take a client: {error}");
                    }
                    thread::sleep(CLIENT_PAUSE);
                }
            }
        }
    })?;
    Ok(())
}

fn changes_log(request: &Request) -> bool {
    matches!(
        request,
        Request::SetLogs { .. } | Request::ClearLog { .. } | Request::DeleteLogData { .. }
    )
}

fn serve_client(client: u64, stream: UnixStream, commands: Commands) -> io::Result<()> {
    let (sender, outbox) = mpsc::sync_channel::<Arc<str>>(CLIENT_QUEUE);
    let mut writer = stream.try_clone()?;
    let (resume, ready) = mpsc::sync_channel(1);
    let connected = Arc::new(AtomicBool::new(true));
    let joined = Command::Joined {
        client,
        connected: Arc::clone(&connected),
        resume,
        sender: sender.clone(),
        stream: stream.try_clone()?,
    };
    let writer_connected = Arc::clone(&connected);
    let counted = Arc::downgrade(&commands.connected);
    let (writing, written) = mpsc::channel::<()>();
    threads::spawn("coldplate-client", move || {
        let _writing = writing;
        for line in outbox {
            if writer.write_all(line.as_bytes()).is_err() {
                break;
            }
        }
        writer_connected.store(false, Ordering::Release);
        let _ = writer.shutdown(Shutdown::Both);
    })?;
    threads::spawn("coldplate-client", move || {
        let mut reader = BufReader::new(stream);
        let mut join = Some(joined);
        let mut commands = commands;
        let mut first = true;
        let mut submitted = 0;
        let mut waiting = false;
        loop {
            let next = read_message::<Request>(&mut reader, MOST_REQUEST_LINE);
            let queued = Instant::now();
            if matches!(next, Ok(None | Some(Request::Quit)))
                || matches!(&next, Err(e) if e.kind() != io::ErrorKind::InvalidData)
            {
                connected.store(false, Ordering::Release);
            }
            if waiting && !matches!(next, Ok(Some(Request::Quit))) && ready.recv().is_err() {
                break;
            }
            waiting = false;
            let initial = std::mem::take(&mut first);
            match next {
                Ok(Some(Request::OpenOcto { serial, safe_mode })) => {
                    let result = if initial {
                        instances::open(&commands, serial, safe_mode)
                    } else {
                        Err(tr("Open a new connection to use another OCTO."))
                    };
                    match result {
                        Ok(target) => {
                            commands = target;
                            let _ = sender.try_send(line_of(&Event::Done));
                        }
                        Err(message) => {
                            let _ = sender.try_send(line_of(&Event::Failed { message }));
                            break;
                        }
                    }
                }
                Ok(Some(Request::Quit)) => {
                    let _ = commands.send(Command::Quit {
                        client,
                        sender,
                        submitted,
                    });
                    return;
                }
                Ok(Some(request)) => {
                    if let Some(joined) = join.take()
                        && !commands.send(joined)
                    {
                        return;
                    }
                    if request != Request::Subscribe {
                        submitted += 1;
                    }
                    waiting = changes_log(&request);
                    if !commands.send(Command::Request {
                        client,
                        request,
                        queued,
                    }) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    let failed = Event::Failed {
                        // i18n: {0} says what is wrong with what was sent
                        message: trf("That is not a request: {0}", &[&error]),
                    };
                    let _ = sender.try_send(line_of(&failed));
                }
                Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                    let _ = reader.get_ref().shutdown(Shutdown::Read);
                    let failed = Event::Failed {
                        // i18n: a program sent the service a message too long to read; the service then closes the connection
                        message: tr("That request is too long"),
                    };
                    let _ = sender.try_send(line_of(&failed));
                    break;
                }
                Err(_) => break,
            }
        }
        if join.is_none() {
            let _ = commands.send(Command::Left { client });
            drop((counted, sender));
            while ready.recv().is_ok() {}
            let _ = written.recv_timeout(LAST_LINES);
            let _ = reader.get_ref().shutdown(Shutdown::Both);
        }
    })?;
    Ok(())
}

fn line_of(event: &Event) -> Arc<str> {
    let mut line = serde_json::to_string(event).unwrap_or_else(|error| {
        serde_json::json!({ "type": "failed", "message": error.to_string() }).to_string()
    });
    line.push('\n');
    line.into()
}

struct Client {
    connected: Arc<AtomicBool>,
    resume: SyncSender<()>,
    quitting: bool,
    sender: SyncSender<Arc<str>>,
    stream: UnixStream,
    subscribed: bool,
    handled: usize,
}

struct Link {
    connected: Arc<AtomicBool>,
    stream: UnixStream,
    _open: UnixStream,
}

struct Hub {
    clients: HashMap<u64, Client>,
    web: Web,
    web_link: Option<Link>,
}

impl Hub {
    fn link(&self, client: u64) -> Option<(&Arc<AtomicBool>, &UnixStream)> {
        if client == WEB_CLIENT {
            let link = self.web_link.as_ref()?;
            return Some((&link.connected, &link.stream));
        }
        let entry = self.clients.get(&client)?;
        Some((&entry.connected, &entry.stream))
    }

    fn join(
        &mut self,
        client: u64,
        connected: Arc<AtomicBool>,
        sender: SyncSender<Arc<str>>,
        stream: UnixStream,
        resume: SyncSender<()>,
    ) {
        self.clients.insert(
            client,
            Client {
                connected,
                sender,
                resume,
                quitting: false,
                stream,
                subscribed: false,
                handled: 0,
            },
        );
    }

    fn leave(&mut self, client: u64) -> Option<Client> {
        let client = self.clients.remove(&client)?;
        client.connected.store(false, Ordering::Release);
        Some(client)
    }

    fn cut_off(&mut self, client: u64) {
        if let Some(client) = self.leave(client) {
            let _ = client.stream.shutdown(Shutdown::Both);
        }
    }

    fn subscribe(&mut self, client: u64) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.subscribed = true;
        }
    }

    fn reply(&mut self, client: u64, events: &[Event]) {
        if client == WEB_CLIENT {
            let changed = self.web.answered(events, Instant::now());
            self.broadcast(&changed);
            return;
        }
        self.web.overheard(events);
        let Some(entry) = self.clients.get(&client) else {
            return;
        };
        let stalled = events
            .iter()
            .any(|event| entry.sender.try_send(line_of(event)).is_err());
        if stalled {
            self.cut_off(client);
        }
    }

    fn write_answered<'a>(&mut self, client: u64, event: &'a Event) -> Option<&'a str> {
        self.reply(client, std::slice::from_ref(event));
        failure(event).filter(|_| client == NOBODY)
    }

    fn settle(&self, quitting: bool) {
        if quitting || self.clients.values().any(|client| client.subscribed) {
            thread::sleep(Duration::from_millis(150));
        }
    }

    fn broadcast(&mut self, events: &[Event]) {
        self.web.tell(events);
        if !self.clients.values().any(|client| client.subscribed) {
            return;
        }
        let mut stalled = Vec::new();
        for event in events {
            let line = line_of(event);
            for (&id, client) in &self.clients {
                if !client.subscribed {
                    continue;
                }
                match client.sender.try_send(Arc::clone(&line)) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                        client.connected.store(false, Ordering::Release);
                        stalled.push(id);
                    }
                }
            }
        }
        for client in stalled {
            self.cut_off(client);
        }
    }
}

struct OctoPort {
    octo: Octo,
    bulk: OctoBulk,
    target: Target,
    status: Status,
    invalid: bool,
}

struct Listen {
    octo: Octo,
    target: Target,
    hearing: Listening,
    heard: Instant,
    silent: u8,
}

#[derive(Default)]
struct Dropouts {
    opened: Option<Instant>,
    soon: u8,
    quiet: bool,
    held: Option<String>,
    gone: Option<(Instant, String)>,
}

enum Lost {
    Say,
    Dropping,
    Quiet,
}

impl Dropouts {
    fn opened(&mut self, now: Instant, line: String) -> Option<String> {
        self.opened = Some(now);
        self.gone = None;
        if self.quiet {
            self.held = Some(line);
            None
        } else {
            Some(line)
        }
    }

    fn lost(&mut self, now: Instant, why: String) -> Lost {
        let soon = self
            .opened
            .take()
            .is_some_and(|opened| now.saturating_duration_since(opened) < DROPPED_SOON);
        self.soon = if soon { self.soon.saturating_add(1) } else { 0 };
        self.held = None;
        if self.quiet {
            self.gone = Some((now, why));
            Lost::Quiet
        } else if self.soon >= DROPPED_IN_A_ROW {
            self.quiet = true;
            self.gone = Some((now, why));
            Lost::Dropping
        } else {
            Lost::Say
        }
    }

    fn away(&mut self, now: Instant) -> Option<(Duration, String)> {
        let away = now.saturating_duration_since(self.gone.as_ref()?.0);
        if away <= GONE_LONG {
            return None;
        }
        let (_, why) = self.gone.take()?;
        Some((away, why))
    }

    fn stayed(&mut self, now: Instant) -> Option<String> {
        let stayed = self
            .opened
            .is_some_and(|opened| now.saturating_duration_since(opened) >= STAYED);
        if !self.quiet || !stayed {
            return None;
        }
        self.quiet = false;
        self.soon = 0;
        self.held.take()
    }
}

struct Refused {
    node: PathBuf,
    heard: Option<u16>,
    not: NotRunning,
    retry_at: Instant,
    backoff: Duration,
}

pub(crate) fn open_octo(node: &Path) -> io::Result<Octo> {
    Octo::open_for_service(node, true)
}

impl OctoPort {
    fn open(mut target: Target, firmware: u16) -> Result<(Self, DeviceInfo), DeviceError> {
        target.recheck()?;
        let mut octo = open_octo(target.node())?;
        let status = octo.read_status(SILENT_AFTER)?;
        target.check_status(&status)?;
        if status.firmware != firmware {
            return Err(io::Error::other(tr(
                "The OCTO firmware changed while opening the device.",
            ))
            .into());
        }
        target.recheck()?;
        let bulk = OctoBulk::open(target.node()).map_err(bulk_silent)?;
        target.recheck()?;
        let info = completed(bulk.query()).map_err(bulk_silent)?;
        target.check_query(&status, &info)?;
        target.pin();
        let info = DeviceInfo {
            name: devices::shown_name(USB_PRODUCT_ID, target.name()),
            serial: info.serial_text(),
            firmware: info.firmware,
            hardware: info.hardware,
        };
        Ok((
            Self {
                octo,
                bulk,
                target,
                status,
                invalid: false,
            },
            info,
        ))
    }

    fn check(&self) -> Result<(), DeviceError> {
        if self.invalid {
            return Err(io::Error::other(tr("The OCTO identity could not be verified.")).into());
        }
        Ok(())
    }
}

impl Port for OctoPort {
    fn opened_at(&self) -> Option<(u32, u32)> {
        Some((self.status.starts, self.status.uptime_deciseconds))
    }

    fn read_settings(&mut self) -> Result<Settings, DeviceError> {
        self.octo.read_settings()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to write the OCTO's settings"
    )]
    fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError> {
        self.check()?;
        self.octo.write_settings(settings)
    }

    fn read_names(&mut self) -> Result<Names, DeviceError> {
        self.octo.read_names()
    }

    fn query(&mut self) -> Result<u8, DeviceError> {
        self.check()?;
        self.invalid = true;
        let info = completed(self.bulk.query())?;
        self.target.check_query(&self.status, &info)?;
        self.invalid = false;
        Ok(info.active_profile)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to write the OCTO's names"
    )]
    fn write_names(&mut self, names: &Names) -> Result<(), DeviceError> {
        self.check()?;
        self.octo.write_names(names)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to have the OCTO keep what was written"
    )]
    fn save(&mut self) -> Result<(), DeviceError> {
        self.query()?;
        self.octo.save()
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to send the OCTO software sensor values"
    )]
    fn send_software_sensors(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> Result<(), DeviceError> {
        self.check()?;
        Ok(completed(self.bulk.send_software_sensors(values))?)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to send the OCTO overrides"
    )]
    fn send_overrides(
        &mut self,
        overrides: &[Override; OVERRIDE_CHANNELS],
    ) -> Result<(), DeviceError> {
        self.check()?;
        Ok(completed(self.bulk.send_overrides(overrides))?)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to send the OCTO screen colours"
    )]
    fn send_screen(
        &mut self,
        packet: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
        timeout: std::time::Duration,
    ) -> Result<(), DeviceError> {
        self.check()?;
        Ok(completed(self.bulk.send_screen(packet, timeout))?)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the service's one way to send the OCTO sound levels"
    )]
    fn send_sound(&mut self, levels: &[[u8; 4]; LedController::COUNT]) -> Result<(), DeviceError> {
        self.check()?;
        Ok(completed(self.bulk.send_sound(levels))?)
    }

    fn read_status(&mut self, timeout: Duration) -> Result<Option<Status>, DeviceError> {
        self.check()?;
        let report = self.octo.read_status_report(timeout)?;
        if report.first() != Some(&STATUS_REPORT_ID) {
            return Ok(None);
        }
        Ok(Status::parse(&report).ok())
    }

    fn holders(&mut self) -> Vec<String> {
        crate::host::holders_of(self.target.node())
    }
}

pub struct Service {
    instances: instances::Instances,
    session: Session,
    hub: Hub,
    host: Vec<HostSensor>,
    reader: Reader,
    octo_node: Option<PathBuf>,
    hwmon_layout: Vec<(String, PathBuf)>,
    layout_settling: bool,
    rediscover_due: bool,
    stop: Arc<AtomicBool>,
    port: Option<OctoPort>,
    listening: Option<Listen>,
    query_refused: Option<Refused>,
    waiting_for: Option<(String, ProblemKind)>,
    next_connect: Instant,
    next_refresh: Instant,
    next_host_sample: Instant,
    next_look: Instant,
    last_status: Instant,
    dropouts: Dropouts,
    aquaero_noted: bool,
    usb_fix_noted: bool,
    keys: Option<Keys>,
    work_from: Instant,
    sleep_until: Instant,
    audio: Option<(Capture, Audio)>,
    audio_problem: Option<String>,
    aquaero: Watch,
    aquaero_shown: aquaero::Shown,
    quadros: crate::quadro::Watch,
    shields: crate::leakshield::Watch,
    pumps: crate::d5next::Watch,
    aquastreams: crate::aquastream::Watch,
    xt_pumps: crate::aquastream_xt::Watch,
    xt_settings: crate::aquastream_xt::SettingsReads,
    poweradjusts: crate::poweradjust3::Watch,
    aquaero4s: crate::aquaero4::Watch,
    aquaero4_names: crate::aquaero4::names::Worker,
    flow_meters: crate::highflow_usb::Watch,
    ampinel: crate::ampinel::Watch,
    farbwerk_usb: crate::farbwerk_usb::Watch,
    highflow_next: crate::highflow_next::Watch,
    farbwerk360: crate::farbwerk360::Watch,
    pump_settings: crate::d5next::SettingsWorker,
    highflow: crate::highflow::Watch,
    farbwerk: crate::farbwerk::Watch,
    work_begun: bool,
    discover: Box<dyn Fn(coldplate_ipc::Monitor) -> Vec<HostSensor>>,
    released: Box<dyn FnMut(bool) -> Option<Release>>,
    handover: Arc<instances::Handover>,
    next_choice_check: Instant,
    desktop: Option<Desktop>,
    next_desktop: Instant,
    notify: Notify,
}

fn end_of(serial: &str) -> String {
    let from = serial.len().saturating_sub(3);
    format!("…{}", serial.get(from..).unwrap_or(serial))
}

pub fn host_sensor_infos(host: &[HostSensor]) -> Vec<HostSensorInfo> {
    host.iter()
        .map(|sensor| HostSensorInfo {
            id: sensor.id.clone(),
            name: sensor.name.clone(),
            unit: sensor.unit,
            folder: sensor.folder.clone(),
        })
        .collect()
}

fn legacy_devices(nodes: &[hidraw::Found], host: &[HostSensor]) -> Vec<SeenDevice> {
    let mut listed = Vec::new();
    for device in usbfs::usb_devices(USB_VENDOR_ID).unwrap_or_default() {
        if let Some(mut seen) = SeenDevice::legacy(device.product_id, &device.product, &device.port)
        {
            seen.unreachable = true;
            listed.push(seen);
        }
    }
    for node in nodes {
        let port = node.usb_device();
        let hid = SeenDevice::legacy(node.product_id, &node.name, port);
        if let Some(seen) = listed
            .iter_mut()
            .find(|d| d.product == node.product_id && d.usb_port == port)
        {
            if let Some(hid) = hid
                && devices::legacy(node.product_id, &seen.name).is_some_and(|d| seen.name == d.name)
            {
                seen.name = hid.name;
            }
        } else if let Some(hid) = hid {
            listed.push(hid);
        }
    }
    for seen in &mut listed {
        let mut interfaces = nodes
            .iter()
            .filter(|node| node.product_id == seen.product && node.usb_device() == seen.usb_port);
        if let Some(node) = interfaces
            .clone()
            .max_by_key(|node| !node.serial.is_empty())
        {
            seen.serial.clone_from(&node.serial);
            seen.unreachable = !interfaces.any(|node| node.node.is_some());
            (seen.kernel_driver, seen.hwmon) = linux_sensors(node, nodes, host);
        }
    }
    listed
}

fn linux_sensors(
    found: &hidraw::Found,
    nodes: &[hidraw::Found],
    host: &[HostSensor],
) -> (bool, Option<coldplate_ipc::LinuxSensors>) {
    let mut kernel_driver = false;
    let mut chips = std::collections::BTreeSet::new();
    let mut ambiguous = false;
    for node in nodes
        .iter()
        .filter(|node| node.product_id == found.product_id)
    {
        if node.hid != found.hid
            && (found.usb_device().is_empty() || node.usb_device() != found.usb_device())
        {
            ambiguous |= !found.serial.is_empty() && node.serial == found.serial;
            continue;
        }
        kernel_driver |= node.driver == "aquacomputer_d5next";
        chips.extend(host.iter().filter_map(|sensor| sensor.chip_on(&node.hid)));
    }
    let page = match found.product_id {
        USB_PRODUCT_ID
        | coldplate_proto::aquaero::USB_PRODUCT_ID
        | coldplate_proto::quadro::USB_PRODUCT_ID => false,
        coldplate_proto::highflow_usb::USB_PRODUCT_ID
        | coldplate_proto::ampinel::USB_PRODUCT_ID
        | coldplate_proto::farbwerk_usb::USB_PRODUCT_ID
        | coldplate_proto::aquastream::USB_PRODUCT_ID
        | coldplate_proto::d5next::USB_PRODUCT_ID
        | coldplate_proto::farbwerk360::USB_PRODUCT_ID
        | coldplate_proto::highflow::USB_PRODUCT_ID
        | coldplate_proto::leakshield::USB_PRODUCT_ID
        | coldplate_proto::aquastream_xt::USB_PRODUCT_ID
        | coldplate_proto::poweradjust3::USB_PRODUCT_ID => true,
        _ => kernel_driver || !chips.is_empty(),
    };
    let sensors = page.then(|| {
        let chip = match chips.first() {
            Some(chip) if chips.len() == 1 && !ambiguous => (*chip).to_owned(),
            _ => String::new(),
        };
        let port = if found.serial.is_empty() {
            found.usb_device().to_owned()
        } else {
            String::new()
        };
        coldplate_ipc::LinuxSensors {
            chip,
            port,
            usb_problem: String::new(),
        }
    });
    (kernel_driver, sensors)
}

impl Service {
    pub fn new(session: Session, host: Vec<HostSensor>, stop: Arc<AtomicBool>) -> Self {
        let now = Instant::now();
        let mut reader = Reader::default();
        reader.set(&host);
        Self {
            instances: Default::default(),
            session,
            hub: Hub {
                clients: HashMap::new(),
                web: Web::none(),
                web_link: UnixStream::pair().ok().map(|(stream, open)| Link {
                    connected: Arc::new(AtomicBool::new(true)),
                    stream,
                    _open: open,
                }),
            },
            host,
            reader,
            octo_node: None,
            hwmon_layout: crate::host::hwmon_layout(Path::new(HWMON_ROOT)),
            layout_settling: false,
            rediscover_due: false,
            stop,
            port: None,
            listening: None,
            query_refused: None,
            waiting_for: None,
            next_connect: now,
            next_refresh: now,
            next_host_sample: now,
            next_look: now,
            last_status: now,
            dropouts: Dropouts::default(),
            aquaero_noted: false,
            usb_fix_noted: false,
            keys: None,
            work_from: now,
            sleep_until: now,
            audio: None,
            audio_problem: None,
            aquaero: Watch::default(),
            aquaero_shown: aquaero::Shown::default(),
            quadros: crate::quadro::Watch::default(),
            shields: crate::leakshield::Watch::default(),
            pumps: crate::d5next::Watch::default(),
            aquastreams: crate::aquastream::Watch::default(),
            xt_pumps: crate::aquastream_xt::Watch::default(),
            xt_settings: crate::aquastream_xt::SettingsReads::default(),
            poweradjusts: crate::poweradjust3::Watch::default(),
            aquaero4s: crate::aquaero4::Watch::default(),
            aquaero4_names: crate::aquaero4::names::Worker::default(),
            flow_meters: crate::highflow_usb::Watch::default(),
            ampinel: crate::ampinel::Watch::default(),
            farbwerk_usb: crate::farbwerk_usb::Watch::default(),
            highflow_next: crate::highflow_next::Watch::default(),
            farbwerk360: crate::farbwerk360::Watch::default(),
            pump_settings: crate::d5next::SettingsWorker::default(),
            highflow: crate::highflow::Watch::default(),
            farbwerk: crate::farbwerk::Watch::default(),
            work_begun: false,
            discover: Box::new(crate::host::discover_all),
            released: Box::new(|_| None),
            handover: Arc::default(),
            next_choice_check: now,
            desktop: None,
            next_desktop: now,
            notify: Notify::none(),
        }
    }

    #[must_use]
    pub fn with_instances(mut self, resume: bool) -> Self {
        self.instances.resume = resume;
        self
    }

    #[must_use]
    pub fn with_discovery(
        mut self,
        discover: impl Fn(coldplate_ipc::Monitor) -> Vec<HostSensor> + 'static,
    ) -> Self {
        self.discover = Box::new(discover);
        self
    }

    #[must_use]
    pub fn with_release(mut self, released: impl FnMut(bool) -> Option<Release> + 'static) -> Self {
        self.released = Box::new(released);
        self
    }

    #[must_use]
    pub fn with_hotkeys(mut self, keys: Keys) -> Self {
        self.keys = Some(keys);
        self
    }

    #[must_use]
    pub fn with_desktop(mut self, desktop: Desktop) -> Self {
        self.desktop = Some(desktop);
        self
    }

    #[must_use]
    pub fn with_web(mut self, commands: Commands) -> Self {
        self.hub.web = Web::new(Arc::new(move |asking| {
            commands.normal.try_send(Command::Web(asking)).is_ok()
        }));
        self
    }

    #[must_use]
    pub fn with_notify(mut self, notify: Notify) -> Self {
        self.notify = notify;
        self
    }

    pub fn run(mut self, commands: Inbox, earlier: Vec<Command>) {
        let notify = std::mem::replace(&mut self.notify, Notify::none());
        notify.serving(|begin| self.serve(&commands, earlier, begin));
        let handing_over = self.handover.begun.load(Ordering::Acquire);
        self.instances.stop(handing_over);
        self.aquaero.finish();
        self.quadros.finish();
        self.highflow.finish();
        self.farbwerk.finish();
        self.pump_settings.finish();
        self.aquaero4_names.finish();
        self.xt_settings.finish(&mut self.xt_pumps);
        if handing_over {
            self.session.carry_over();
        }
        let port = self.port.as_mut().map(|port| port as &mut dyn Port);
        let exported = self.session.finish(port);
        self.storage_updates();
        self.hub.broadcast(&exported);
        self.hub.web.bye();
        self.hub.settle(self.session.quit_requested());
    }

    fn serve(&mut self, commands: &Inbox, earlier: Vec<Command>, begin: &dyn Fn(Instant)) -> bool {
        if self.stopping() {
            return true;
        }
        self.session.started();
        let delay = self.session.start_delay();
        self.work_from = Instant::now() + Duration::from_secs(u64::from(delay));
        if delay > 0 {
            // i18n: why no device is used yet
            let reason = trn(
                "the service begins its work {n} second after it started",
                "the service begins its work {n} seconds after it started",
                delay as usize,
                &[],
            );
            let events = self.session.waiting(&reason, ProblemKind::Other);
            self.hub.broadcast(&events);
        }
        if let Some(keys) = &self.keys {
            keys.want(self.session.hotkeys().to_vec(), false);
        }
        let mut earlier = earlier.into_iter();
        while !self.stopping() {
            self.session.begin_pass();
            let now = Instant::now();
            begin(now);
            let can_hand_over = self.can_hand_over();
            self.handover.ready.store(can_hand_over, Ordering::Release);
            if let Ok(command) = commands.urgent.try_recv() {
                self.handle(command);
                continue;
            }
            if now < self.sleep_until {
                if let Ok(command) = commands.urgent.recv_timeout(POLL) {
                    self.handle(command);
                }
                continue;
            }
            if let Some(command) = earlier.next() {
                self.handle(command);
                continue;
            }
            if now >= self.next_choice_check {
                self.next_choice_check = now + CHOICE_INTERVAL;
                if let Some(release) = (self.released)(can_hand_over) {
                    eprintln!("{}", release.why);
                    self.session.note(&release.why);
                    self.handover
                        .begun
                        .store(release.comes_back, Ordering::Release);
                    return !release.comes_back;
                }
            }
            self.storage_updates();
            for (client, event) in self.session.log_answers() {
                self.hub.reply(client, &[event]);
            }
            self.follow_desktop(now);
            if now < self.work_from {
                for (client, event) in self
                    .highflow
                    .answers()
                    .into_iter()
                    .chain(self.farbwerk.answers())
                {
                    self.write_answered(client, event);
                }
                self.wait_for_work(now, commands);
                continue;
            }
            if self.port.is_none() && now >= self.next_connect {
                self.next_connect = now + RECONNECT_INTERVAL;
                self.connect(now);
            }
            if self.port.is_some() {
                self.read_device();
                commands.batch(Instant::now(), self.last_status, |command| {
                    self.handle(command);
                    (!self.stopping()).then(Instant::now)
                });
                self.send_sound();
                if let Some(port) = self.port.as_mut()
                    && let Some(event) = self.session.send_screen(port, Instant::now())
                {
                    self.hub.broadcast(&[event]);
                }
            } else {
                self.note_long_loss(now);
                self.listen();
                self.wait_without_device(commands);
            }
            if let Ok(command) = commands.urgent.try_recv() {
                self.handle(command);
            }
            if !self.stopping() && Instant::now() >= self.sleep_until {
                self.do_what_is_due();
            }
        }
        true
    }

    fn can_hand_over(&self) -> bool {
        self.session.can_hand_over() && !self.shields.feeding() && self.instances.can_hand_over()
    }

    fn storage_updates(&mut self) {
        for (client, outcome) in self.session.storage_updates() {
            self.hub.broadcast(&outcome.broadcast);
            if !outcome.reply.is_empty() {
                self.hub.reply(client, &outcome.reply);
                self.log_answered(client);
            }
        }
    }

    fn log_answered(&mut self, client: u64) {
        if let Some(entry) = self.hub.clients.get(&client) {
            if entry.quitting {
                self.hub.reply(client, &[Event::Done]);
            } else {
                let _ = entry.resume.try_send(());
            }
        }
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || self.session.quit_requested()
    }

    fn write_answered(&mut self, client: u64, event: Event) {
        if let Some(message) = self.hub.write_answered(client, &event) {
            self.session.warn(message);
        }
    }

    fn follow_desktop(&mut self, now: Instant) {
        let Some(desktop) = &mut self.desktop else {
            return;
        };
        if now < self.next_desktop {
            return;
        }
        self.next_desktop = now + DESKTOP_INTERVAL;
        let (profiles, active, inputs, values) = self.session.automation();
        desktop.show(Shown {
            alarm: self.session.alarming(),
            ..Shown::of(desktop.finish(), profiles, active, inputs, values)
        });
        let profile = usize::from(active)
            .checked_sub(1)
            .and_then(|index| profiles.profiles.get(index));
        let status = match profile {
            _ if self.session.standing_by() => {
                // i18n: the status line under Coldplate in the desktop's list of background apps; at most 96 characters
                tr("Holding back: another Coldplate uses the device")
            }
            // i18n: the status line under Coldplate in the desktop's list of background apps; at most 96 characters
            _ if self.port.is_none() => tr("Waiting for the device"),
            // i18n: the status line under Coldplate in the desktop's list of background apps; {0} is the name of the active global profile; at most 96 characters
            Some(profile) => trf(
                "Controlling the fans and pump · Profile: {0}",
                &[&profile.name],
            ),
            // i18n: the status line under Coldplate in the desktop's list of background apps; at most 96 characters
            None => tr("Controlling the fans and pump"),
        };
        desktop.set_status(&status);
    }

    fn asked(&mut self, asked: Asked, queued: Instant) {
        let request = match asked {
            Asked::Stop(why) => {
                self.aquaero.invalidate();
                let events = self.session.stop_for(why);
                self.hub.broadcast(&events);
                return;
            }
            Asked::Open(token) => {
                desktop::open_window(token.as_deref());
                return;
            }
            Asked::Tray(shown) => {
                if let Some(desktop) = &mut self.desktop
                    && desktop.set_tray_shown(shown)
                {
                    let shown = desktop.tray_shown();
                    self.hub.broadcast(&[Event::Tray { shown }]);
                }
                return;
            }
            Asked::Profile(profile) => {
                let (_, active, _, _) = self.session.automation();
                Request::SwitchGlobalProfile {
                    profile,
                    again: profile == active,
                    ask: false,
                }
            }
            Asked::Automatic(on) => {
                let mut profiles = self.session.automation().0.clone();
                profiles.automatic = on;
                Request::SetGlobalProfiles { profiles }
            }
            Asked::Input { id, value } => Request::SetInput { id, value },
            Asked::Press { input, control } => Request::PressControl { input, control },
        };
        self.local_request(request, queued);
        self.next_desktop = Instant::now();
    }

    fn local_request(&mut self, request: Request, queued: Instant) {
        let queued = self.session.request_time(&request, queued);
        let port = self.port.as_mut().map(|port| port as &mut dyn Port);
        let outcome = self
            .session
            .handle_from(0, request, port, queued, Instant::now());
        self.hub.broadcast(&outcome.broadcast);
    }

    fn connect(&mut self, now: Instant) {
        if self.listening.is_some() {
            return;
        }
        if self.session.octo_choice().needs_choice {
            let reason = if self.session.octo_choice().fixed {
                tr(
                    "This OCTO has not been chosen for the computer's settings. Start without --octo and choose it on the Service page.",
                )
            } else {
                tr("Choose the OCTO for this computer on the Service page.")
            };
            self.tell_waiting(reason, ProblemKind::Other);
            return;
        }
        let found =
            Target::find(self.session.octo_choice().selected.as_deref()).and_then(|target| {
                let Some(target) = target else {
                    return Ok(None);
                };
                let octo = Octo::open_read_only(target.node())?;
                Ok(Some(Listen {
                    octo,
                    target,
                    hearing: Listening::default(),
                    heard: now,
                    silent: 0,
                }))
            });
        if self.query_refused.as_ref().is_some_and(
            |refused| !matches!(&found, Ok(Some(listen)) if listen.target.node() == refused.node),
        ) {
            self.query_refused = None;
        }
        match found {
            Ok(Some(listen)) => self.listening = Some(listen),
            Ok(None) => {
                self.session.stand_by(false);
                let (reason, kind) = if self.session.octo_choice().selected.is_some() {
                    (
                        tr(
                            "the selected OCTO is not connected. To replace it, choose another on the Service page",
                        ),
                        ProblemKind::Other,
                    )
                } else {
                    without_node()
                };
                self.tell_waiting(reason, kind);
            }
            Err(error) => {
                self.tell_waiting(error.to_string(), ProblemKind::Other);
            }
        }
    }

    fn listen(&mut self) {
        let Some(listen) = &mut self.listening else {
            return;
        };
        let now = Instant::now();
        let verdict = match listen.octo.read_status_report(POLL) {
            Ok(report) => {
                let look = versions::look(
                    &report,
                    STATUS_REPORT_ID,
                    STATUS_FIRMWARE_OFFSET,
                    STATUS_REPORT_LEN,
                );
                if look != versions::Look::NotAStatus {
                    listen.heard = now;
                    listen.silent = 0;
                }
                if matches!(look, versions::Look::Running(_)) {
                    let checked = Status::parse(&report)
                        .map_err(DeviceError::Status)
                        .and_then(|status| listen.target.check_status(&status));
                    if let Err(error) = checked {
                        self.listening = None;
                        self.query_refused = None;
                        self.next_connect = now + RECONNECT_INTERVAL;
                        self.session.stand_by(false);
                        self.tell_waiting(error.to_string(), ProblemKind::Other);
                        return;
                    }
                }
                listen.hearing.hear(look)
            }
            Err(DeviceError::NoStatus) if listen.heard.elapsed() > SILENT_AFTER => {
                listen.heard = now;
                listen.silent = listen.silent.saturating_add(1);
                Some(Err(NotRunning::Silent))
            }
            Err(DeviceError::NoStatus) => None,
            Err(error) => {
                self.listening = None;
                self.query_refused = None;
                self.next_connect = now + RECONNECT_INTERVAL;
                self.session.stand_by(false);
                self.tell_waiting(error.to_string(), ProblemKind::Other);
                return;
            }
        };
        match verdict {
            Some(Ok(firmware)) => {
                let target = listen.target.clone();
                let mut backoff = None;
                if let Some(refused) = &mut self.query_refused
                    && refused.node == target.node()
                    && refused.heard.is_none_or(|heard| heard == firmware)
                {
                    refused.heard = Some(firmware);
                    if now < refused.retry_at {
                        let not = refused.not;
                        let reason = coldplate_device::octo::not_running(not);
                        self.tell_waiting(reason, problem_kind(not));
                        return;
                    }
                    backoff = Some(refused.backoff);
                }
                self.query_refused = None;
                let kept = self.listening.take();
                self.open(target, firmware, now, backoff);
                if self.port.is_none() {
                    if self.query_refused.is_some() {
                        self.listening = kept;
                    } else {
                        self.next_connect = now + RECONNECT_INTERVAL;
                    }
                }
            }
            Some(Err(not)) => {
                if not != NotRunning::Silent || listen.silent >= SILENT_NOTED_AFTER {
                    self.session.note_device_problem(not, listen.target.node());
                }
                let reason = coldplate_device::octo::not_running(not);
                self.tell_waiting(reason, problem_kind(not));
            }
            None => {}
        }
    }

    fn tell_waiting(&mut self, reason: String, kind: ProblemKind) {
        let problem = (reason, kind);
        if self.waiting_for.as_ref() != Some(&problem) {
            eprintln!("waiting for an OCTO: {}", problem.0);
            let events = self.session.waiting(&problem.0, kind);
            self.hub.broadcast(&events);
            self.waiting_for = Some(problem);
        }
    }

    fn open(
        &mut self,
        target: Target,
        firmware: u16,
        now: Instant,
        refused_before: Option<Duration>,
    ) {
        self.note_long_loss(Instant::now());
        let node = target.node().to_path_buf();
        let opened = OctoPort::open(target, firmware).and_then(|(mut port, info)| {
            match self.session.claim_octo(&info.serial) {
                Ok(Some(event)) => self.hub.broadcast(&[event]),
                Ok(None) => {}
                Err(message) => {
                    self.hub.broadcast(&[self.session.service_event()]);
                    return Err(io::Error::other(message).into());
                }
            }
            let events = self.session.connected(&mut port, info.clone())?;
            Ok((port, info, events))
        });
        let reason = match opened {
            Ok((port, info, events)) => {
                self.note_long_loss(Instant::now());
                if self.session.stand_by(false) {
                    // i18n: a line of the event log
                    self.session.note(&tr(
                        "The other Coldplate service let go of the device; this one takes over.",
                    ));
                }
                // i18n: a line of the event log; {0} is "…" and the last three digits of a serial number, {1} a version
                let line = trf(
                    "OCTO {0} connected (firmware {1})",
                    &[&end_of(&info.serial), &info.firmware],
                );
                if let Some(line) = self.dropouts.opened(now, line) {
                    self.session.note(&line);
                }
                if info.firmware < versions::OCTO_USB_FIX
                    && !std::mem::replace(&mut self.usb_fix_noted, true)
                {
                    // i18n: a line of the event log; {0} is the firmware version the OCTO reports, {1} and {2} are version numbers such as 1018
                    self.session.note(&trf(
                        "This OCTO runs firmware {0}. The maker's firmware changelog lists a fix for USB connection issues in firmware {1} and {2}.",
                        &[&info.firmware, &(versions::OCTO_USB_FIX - 1), &versions::OCTO_USB_FIX],
                    ));
                }
                if self.octo_node.as_ref() != Some(&node) {
                    self.octo_node = Some(node);
                    self.rediscover_due = true;
                }
                self.port = Some(port);
                self.waiting_for = None;
                self.last_status = Instant::now();
                self.next_refresh = now + REFRESH_INTERVAL;
                self.hub.broadcast(&events);
                self.note_aquaero();
                return;
            }
            Err(DeviceError::Io(error)) if error.kind() == io::ErrorKind::ResourceBusy => {
                let held = coldplate_device::hidraw::held_by(&error);
                let by_coldplate = held.is_some();
                let reason = match held {
                    Some(holder @ coldplate_device::hidraw::HeldByColdplate::DirectWrite) => {
                        holder.to_string()
                    }
                    _ => coldplate_ipc::package::held_elsewhere(by_coldplate),
                };
                if !by_coldplate {
                    self.session.stand_by(false);
                } else if self.session.stand_by(true) {
                    // i18n: a line of the event log; {0} says which Coldplate holds the device
                    self.session.note(&trf(
                        "{0}. This service waits, and leaves the device, the automation and the exports to it.",
                        &[&upper_first(&reason)],
                    ));
                }
                reason
            }
            Err(error @ (DeviceError::Settings(_) | DeviceError::Names(_))) => {
                self.session.stand_by(false);
                // i18n: why the device cannot be used; {0} is what is wrong with a report, {1} the firmware version
                trf("{0} (firmware {1})", &[&error, &firmware])
            }
            Err(DeviceError::NotRunning(not)) => {
                self.session.stand_by(false);
                let backoff = refused_before.map_or(REFUSED_RETRY_FIRST, |before| {
                    (before * 2).min(REFUSED_RETRY_MOST)
                });
                self.query_refused = Some(Refused {
                    node,
                    heard: None,
                    not,
                    retry_at: now + backoff,
                    backoff,
                });
                self.tell_waiting(coldplate_device::octo::not_running(not), problem_kind(not));
                return;
            }
            Err(error) => {
                self.session.stand_by(false);
                error.to_string()
            }
        };
        self.tell_waiting(reason, ProblemKind::Other);
    }

    fn note_aquaero(&mut self) {
        if !self.session.sees(coldplate_proto::aquaero::USB_PRODUCT_ID) {
            self.aquaero_noted = false;
            return;
        }
        if self.port.is_none() || std::mem::replace(&mut self.aquaero_noted, true) {
            return;
        }
        // i18n: a line of the event log; aquabus is the name of a connection between devices
        self.session.note(&tr(
            "An aquaero is connected too. If the OCTO is connected to it by aquabus, the aquaero controls the OCTO's outputs, and what Coldplate writes over USB has no effect on them.",
        ));
    }

    fn lose_device(&mut self, why: &dyn std::fmt::Display) {
        match self.dropouts.lost(Instant::now(), why.to_string()) {
            // i18n: a line of the event log; {0} says why the device is gone
            Lost::Say => self.session.note(&trf("Lost the OCTO: {0}", &[why])),
            // i18n: a line of the event log; {0} says why the device is gone, as after "Lost the OCTO:"
            Lost::Dropping => self.session.note(&trf(
                "The OCTO keeps dropping out: {0}. Coldplate keeps trying, and notes it connected again once it stays for a minute.",
                &[why],
            )),
            Lost::Quiet => {}
        }
        self.port = None;
        self.next_connect = Instant::now() + RECONNECT_INTERVAL;
        self.next_host_sample = Instant::now() + HOST_INTERVAL;
        let events = self.session.disconnected();
        self.hub.broadcast(&events);
    }

    fn note_long_loss(&mut self, now: Instant) {
        if let Some((away, why)) = self.dropouts.away(now) {
            let seconds = away.as_secs();
            // i18n: a line of the event log; {n} is a number of seconds, {0} says why the device is gone, as after "Lost the OCTO:"
            self.session.note(&trn(
                "Lost the OCTO {n} second ago: {0}",
                "Lost the OCTO {n} seconds ago: {0}",
                usize::try_from(seconds).unwrap_or(usize::MAX),
                &[&why],
            ));
        }
    }

    fn latest_status(&mut self) -> Result<Option<Vec<u8>>, DeviceError> {
        let mut latest = None;
        let mut wait = self
            .session
            .sound_due()
            .into_iter()
            .chain(self.session.screen_due())
            .min()
            .map_or(POLL, |due| {
                due.saturating_duration_since(Instant::now()).min(POLL)
            });
        for _ in 0..64 {
            let Some(port) = &mut self.port else { break };
            port.check()?;
            let report = match port.octo.read_status_report(wait) {
                Ok(report) => report,
                Err(DeviceError::NoStatus) => break,
                Err(error) => return Err(error),
            };
            wait = Duration::ZERO;
            if report.first() != Some(&STATUS_REPORT_ID) {
                continue;
            }
            if report.len() >= STATUS_REPORT_LEN
                && let Some((serial, firmware)) = Status::identity(&report)
                && firmware >= versions::FIRST_RUNNING
                && (serial != port.status.serial || firmware != port.status.firmware)
            {
                return Err(io::Error::other(tr(
                    "The OCTO reported a different serial number or firmware.",
                ))
                .into());
            }
            self.last_status = Instant::now();
            self.session.keep_latest_status(&mut latest, report)?;
        }
        Ok(latest)
    }

    fn send_sound(&mut self) {
        let heard = self.audio.as_ref().and_then(|(capture, _)| capture.heard());
        let Some(port) = self.port.as_mut() else {
            return;
        };
        let heard = heard.as_ref().map(|(frame, at)| (frame, *at));
        self.session.send_sound(heard, port, Instant::now());
    }

    fn read_device(&mut self) {
        match self.latest_status() {
            Ok(Some(report)) => {
                self.sample(Some(&report));
                if let Some(line) = self.dropouts.stayed(self.last_status) {
                    self.session.note(&line);
                }
                if self.session.take_reopen() {
                    self.reopen();
                }
            }
            Ok(None) => {
                if self.last_status.elapsed() > STATUS_TIMEOUT {
                    // i18n: why the device is gone, after "Lost the OCTO:"
                    self.lose_device(&tr("it stopped sending status reports"));
                }
            }
            Err(error) => self.lose_device(&error),
        }
    }

    fn longest_wait(&self) -> Duration {
        if self.session.reads_logs() {
            POLL
        } else {
            Duration::from_millis(250)
        }
    }

    fn wait_for_work(&mut self, now: Instant, commands: &Inbox) {
        let wait = self
            .work_from
            .saturating_duration_since(now)
            .min(self.longest_wait());
        match commands.recv_timeout(wait) {
            Ok(command) => self.handle(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(wait),
        }
    }

    fn reopen(&mut self) {
        // i18n: a line of the event log
        self.session.note(&tr(
            "The OCTO started again while it was open; it is opened afresh.",
        ));
        let Some((target, firmware)) = self
            .port
            .take()
            .map(|port| (port.target, port.status.firmware))
        else {
            return;
        };
        self.listening = None;
        self.open(target, firmware, Instant::now(), None);
        if self.port.is_none() {
            // i18n: why the device is gone, after "Lost the OCTO:"
            self.lose_device(&tr("it could not be opened again after it started again"));
        }
    }

    fn wait_without_device(&mut self, commands: &Inbox) {
        let due = self.next_connect.min(self.next_host_sample);
        let wait = due
            .saturating_duration_since(Instant::now())
            .min(self.longest_wait());
        match commands.recv_timeout(wait) {
            Ok(command) => self.handle(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(wait),
        }
        let now = Instant::now();
        if !self.stopping()
            && now >= self.sleep_until
            && self.port.is_none()
            && now >= self.next_host_sample
        {
            self.next_host_sample = now + HOST_INTERVAL;
            self.sample(None);
        }
    }

    fn leak_inputs(&self) -> Vec<coldplate_ipc::leakshield::Input> {
        if self.shields.readers.is_empty() {
            return Vec::new();
        }
        let mut inputs = self.session.leak_inputs(|product, serial| {
            (product == coldplate_proto::quadro::USB_PRODUCT_ID
                && self.quadros.target(serial).is_some())
                || self.pumps.fresh_for_feed(product, serial)
                || self.aquastreams.fresh_for_feed(product, serial)
                || self.xt_pumps.fresh_for_feed(product, serial)
                || self.flow_meters.fresh_for_feed(product, serial)
        });
        inputs.retain(|input| {
            !input.id.starts_with("host/hwmon/")
                || self.host.iter().any(|sensor| {
                    input.id.strip_prefix("host/") == Some(&sensor.id)
                        && sensor.still_on_usb(&input.serial)
                })
        });
        inputs
    }

    fn sample(&mut self, report: Option<&[u8]>) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let host = self.read_host();
        let port = self.port.as_mut().map(|port| port as &mut dyn Port);
        match self.session.sample(time, report, host, port) {
            Ok(events) => {
                self.hub.broadcast(&events);
                let fed = if matches!(events.first(), Some(Event::Sample(_))) {
                    let inputs = self.leak_inputs();
                    self.pumps.feed_sampled();
                    self.aquastreams.feed_sampled();
                    self.xt_pumps.feed_sampled();
                    self.flow_meters.feed_sampled();
                    self.shields.feed_sample(&self.session, time, &inputs)
                } else {
                    false
                };
                let sent = self.aquaero.feed(&mut self.session);
                if self.quadros.feed(&mut self.session) || fed || sent {
                    self.tell_seen();
                }
            }
            Err(error) => self.lose_device(&error),
        }
    }

    fn read_host(&mut self) -> Vec<Option<i64>> {
        let readings = self.reader.read(&self.host);
        for (stalled, seconds) in &readings.stalled {
            let line = match stalled {
                // i18n: a line of the event log; {0} is the name of a sensor chip of the computer, such as
                // i18n: drivetemp, {1} a number of seconds
                Stalled::Chip(chip) => trf(
                    "The sensor chip {0} took longer than half a second to answer; its values are left out for {1} s.",
                    &[chip, seconds],
                ),
                // i18n: a line of the event log; {0} is the kernel's name of a drive, such as nvme0n1,
                // i18n: {1} a number of seconds
                Stalled::Drive(drive) => trf(
                    "The drive {0} took longer than half a second to tell how full it is; its space values are left out for {1} s.",
                    &[drive, seconds],
                ),
                // i18n: a line of the event log; {0} is the name of a graphics card, such as
                // i18n: NVIDIA GeForce RTX 4080, {1} a number of seconds
                Stalled::Gpu(card) => trf(
                    "The graphics card {0} took longer than half a second to answer; its values are left out for {1} s.",
                    &[card, seconds],
                ),
            };
            self.session.note(&line);
        }
        self.rediscover_due |= readings.moved;
        let mut values = readings.values;
        let mut speeds = self.reader.speeds(&self.host, &values);
        self.aquaero.sample(&mut values, &mut speeds);
        self.quadros.sample(&mut values, &mut speeds);
        self.shields.sample(&mut values, &mut speeds);
        self.pumps.sample(&mut values, &mut speeds);
        self.aquastreams.sample(&mut values, &mut speeds);
        self.xt_pumps.sample(&mut values, &mut speeds);
        self.poweradjusts.sample(&mut values, &mut speeds);
        self.flow_meters.sample(&mut values, &mut speeds);
        self.ampinel.sample(&mut values, &mut speeds);
        self.farbwerk_usb.sample(&mut values, &mut speeds);
        self.highflow_next.sample(&mut values, &mut speeds);
        self.farbwerk360.sample(&mut values, &mut speeds);
        self.aquaero4s.sample(&mut values);
        self.session.speed_inputs(speeds);
        values
    }

    fn hardware(&self) -> Vec<HostSensorInfo> {
        let mut sensors = host_sensor_infos(&self.host);
        sensors.extend(self.aquaero.sensors());
        sensors.extend(self.quadros.sensors());
        sensors.extend(self.shields.sensors());
        sensors.extend(self.pumps.sensors());
        sensors.extend(self.aquastreams.sensors());
        sensors.extend(self.xt_pumps.sensors());
        sensors.extend(self.poweradjusts.sensors());
        sensors.extend(self.flow_meters.sensors());
        sensors.extend(self.ampinel.sensors());
        sensors.extend(self.farbwerk_usb.sensors());
        sensors.extend(self.highflow_next.sensors());
        sensors.extend(self.farbwerk360.sensors());
        sensors.extend(self.aquaero4s.sensors());
        sensors
    }

    fn tell_hardware(&mut self) {
        let events = self.session.set_hardware(self.hardware());
        self.hub.broadcast(&events);
    }

    fn rediscover(&mut self, tell: bool) {
        let before = self.hardware();
        self.host = (self.discover)(self.session.monitor());
        let own = self
            .port
            .as_ref()
            .map(|port| port.target.node().to_path_buf())
            .or_else(|| {
                Some(
                    Target::find(self.session.octo_choice().selected.as_deref())
                        .ok()??
                        .node()
                        .to_path_buf(),
                )
            });
        if let Some(node) = own {
            self.host.retain(|sensor| !sensor.on_hidraw(&node));
        }
        self.session.offer(&mut self.host);
        if let Some((capture, audio)) = &self.audio {
            self.host
                .extend(crate::host::audio_sensors(audio, &capture.levels));
        }
        self.reader.set(&self.host);
        let found = self.hardware();
        if tell || found != before {
            let events = self.session.set_hardware(found);
            self.hub.broadcast(&events);
        }
        self.tell_seen();
    }

    fn tell_seen(&mut self) {
        let monitor = self.session.monitor();
        let mut nodes = hidraw::nodes(USB_VENDOR_ID).unwrap_or_default();
        for found in nodes
            .iter_mut()
            .filter(|found| found.product_id == USB_PRODUCT_ID)
        {
            found.serial = Target::listed_serial(found).unwrap_or_default();
        }
        if let Some(serial) = &self.instances.own {
            nodes.retain(|f| f.product_id == USB_PRODUCT_ID && f.serial == *serial);
        }
        if let Some(event) = self.instances.refresh(&mut self.session, &nodes) {
            self.hub.broadcast(&[event]);
        }
        self.pump_settings.look(&nodes);
        self.aquaero4_names.look(&nodes);
        self.highflow.look(&nodes);
        self.farbwerk.look(&nodes);
        self.xt_settings.look(&nodes);
        let devices = hidraw::devices(
            nodes
                .iter()
                .filter(|f| aquaero::for_display(&nodes, f))
                .filter(|f| crate::ampinel::for_display(&nodes, f))
                .cloned()
                .collect(),
        );
        let shields_changed = self.shields.look(&nodes, &devices, monitor.boards);
        let pumps_changed = self.pumps.look(&nodes, &devices, monitor.boards);
        let aquastreams_changed = self.aquastreams.look(&nodes, &devices, monitor.boards);
        let xt_pumps_changed = self.xt_pumps.look(&nodes, &devices, monitor.boards);
        let poweradjusts_changed = self.poweradjusts.look(&nodes, &devices, monitor.boards);
        let flow_meters_changed = self.flow_meters.look(&nodes, &devices, monitor.boards);
        let ampinel_changed = self.ampinel.look(&nodes, &devices, monitor.boards);
        let farbwerk_usb_changed = self.farbwerk_usb.look(&nodes, &devices, monitor.boards);
        let highflow_next_changed = self.highflow_next.look(&nodes, &devices, monitor.boards);
        let farbwerk360_changed = self.farbwerk360.look(&nodes, &devices, monitor.boards);
        let aquaero4s_changed = self.aquaero4s.look(&nodes, monitor.boards);
        if self.quadros.look(&nodes, monitor.quadro)
            || shields_changed
            || pumps_changed
            || aquastreams_changed
            || xt_pumps_changed
            || poweradjusts_changed
            || flow_meters_changed
            || ampinel_changed
            || farbwerk_usb_changed
            || highflow_next_changed
            || farbwerk360_changed
            || aquaero4s_changed
        {
            self.tell_hardware();
        }
        let owner = self.aquaero.serial().map(str::to_owned);
        let remembered = self.session.followed_aquaero();
        if self
            .aquaero
            .look(&nodes, &devices, monitor.aquaero, remembered)
        {
            let reset = owner.is_some() && owner.as_deref() != self.aquaero.serial();
            let events = self.session.replace_hardware(self.hardware(), reset);
            self.hub.broadcast(&events);
        }
        if self.session.followed_aquaero().is_none()
            && let Some(serial) = self.aquaero.settled(Instant::now()).map(str::to_owned)
            && let Some(event) = self.session.stamp_aquaero(&serial)
        {
            self.hub.broadcast(&[event]);
        }
        let shown = self.aquaero.key(monitor.aquaero);
        for problem in shown.problems(&self.aquaero_shown) {
            self.session.note(&problem);
        }
        self.aquaero_shown = shown;
        let legacy = if self.instances.own.is_none() {
            let mut listed = legacy_devices(&nodes, &self.host);
            for seen in &mut listed {
                self.aquaero4s.describe(seen, monitor.boards);
            }
            listed
        } else {
            Vec::new()
        };
        let mut devices: Vec<_> = devices
            .into_iter()
            .filter(|found| {
                !legacy
                    .iter()
                    .any(|d| d.product == found.product_id && d.usb_port == found.usb_device())
            })
            .map(|found| {
                let known = devices::lookup(found.product_id);
                let name_problem =
                    if found.product_id == coldplate_proto::highflow_usb::USB_PRODUCT_ID {
                        coldplate_device::highflow_usb::check_name(&found, &nodes).err()
                    } else {
                        None
                    };
                let (kernel_driver, mut hwmon) = linux_sensors(&found, &nodes, &self.host);
                if let Some(sensors) = &mut hwmon {
                    sensors.usb_problem = match found.product_id {
                        coldplate_proto::leakshield::USB_PRODUCT_ID => {
                            self.shields.problem(&found.serial)
                        }
                        coldplate_proto::d5next::USB_PRODUCT_ID => {
                            self.pumps.problem(&found.serial)
                        }
                        coldplate_proto::aquastream::USB_PRODUCT_ID => {
                            self.aquastreams.problem(&found.serial)
                        }
                        coldplate_proto::aquastream_xt::USB_PRODUCT_ID => {
                            self.xt_pumps.problem(&found.serial)
                        }
                        coldplate_proto::poweradjust3::USB_PRODUCT_ID => {
                            self.poweradjusts.problem(&found.serial)
                        }
                        coldplate_proto::ampinel::USB_PRODUCT_ID => {
                            self.ampinel.problem(&found.serial)
                        }
                        coldplate_proto::farbwerk_usb::USB_PRODUCT_ID => {
                            self.farbwerk_usb.problem(&found.serial)
                        }
                        coldplate_proto::highflow::USB_PRODUCT_ID => {
                            self.highflow_next.problem(&found.serial)
                        }
                        coldplate_proto::farbwerk360::USB_PRODUCT_ID => {
                            self.farbwerk360.problem(&found.serial)
                        }
                        coldplate_proto::highflow_usb::USB_PRODUCT_ID => name_problem
                            .clone()
                            .unwrap_or_else(|| self.flow_meters.problem(&found.serial)),
                        _ => String::new(),
                    };
                }
                let reading = match found.product_id {
                    coldplate_proto::aquaero::USB_PRODUCT_ID => {
                        self.aquaero_shown.state(&found.serial).text()
                    }
                    coldplate_proto::quadro::USB_PRODUCT_ID => {
                        self.quadros.problem(&found.serial, monitor.quadro)
                    }
                    _ => String::new(),
                };
                let aquaero = (found.product_id == coldplate_proto::aquaero::USB_PRODUCT_ID)
                    .then_some(&self.aquaero_shown);
                let status = aquaero.and_then(|shown| shown.status(&found.serial));
                let monitor = aquaero.and_then(|shown| shown.monitor(&found.serial));
                SeenDevice {
                    aquaero: status,
                    aquaero_monitor: monitor,
                    aquaero_read_only: monitor.is_some(),
                    aquaero_source: status
                        .map(|_| {
                            crate::readings::Source::aquaero_usb(&found.serial, "aquaero").prefix
                        })
                        .unwrap_or_default(),
                    leak_feed: if found.product_id == coldplate_proto::leakshield::USB_PRODUCT_ID {
                        self.shields.feed(&found.serial)
                    } else {
                        None
                    },
                    quadro_target: if found.product_id == coldplate_proto::quadro::USB_PRODUCT_ID {
                        self.quadros.target(&found.serial)
                    } else {
                        None
                    },
                    software_sent: aquaero
                        .map(|_| self.aquaero.software_sent(&found.serial))
                        .unwrap_or_default(),
                    feed_problem: match found.product_id {
                        coldplate_proto::quadro::USB_PRODUCT_ID => {
                            self.quadros.feed_problem(&found.serial)
                        }
                        coldplate_proto::aquaero::USB_PRODUCT_ID => {
                            self.aquaero.feed_problem(&found.serial)
                        }
                        _ => String::new(),
                    },
                    product: found.product_id,
                    usb_port: String::new(),
                    name: if name_problem.is_some()
                        && coldplate_device::highflow_usb::conflicting_names(&found, &nodes)
                    {
                        devices::shown_name(found.product_id, "")
                    } else {
                        devices::shown_name(found.product_id, &found.name)
                    },
                    kind: if name_problem.is_some() {
                        tr("USB device")
                    } else {
                        known.map_or_else(String::new, |known| tr(known.kind))
                    },
                    serial: found.serial,
                    supported: known.is_some_and(|known| known.support == devices::Support::Full),
                    kernel_driver,
                    hwmon,
                    unreachable: found.node.is_none(),
                    reading,
                    aquaero4: None,
                }
            })
            .collect();
        devices.extend(legacy);
        let events = self.session.set_seen(devices);
        self.hub.broadcast(&events);
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::OpenOcto {
                serial,
                safe_mode,
                reply,
            } => {
                self.instances
                    .attach(&self.session, serial, safe_mode, reply);
            }
            Command::Joined {
                client,
                connected,
                sender,
                stream,
                resume,
            } => self.hub.join(client, connected, sender, stream, resume),
            Command::Left { client } => {
                self.hub.leave(client);
                self.session.left(client);
                self.aquaero.left(client);
                self.quadros.left(client);
                self.highflow.left(client);
                self.farbwerk.left(client);
                self.pump_settings.left(client);
                self.aquaero4_names.left(client);
                self.xt_settings.left(client);
            }
            Command::Request {
                client,
                request,
                queued,
            } => {
                if request != Request::Subscribe
                    && let Some(entry) = self.hub.clients.get_mut(&client)
                {
                    entry.handled += 1;
                }
                let choosing = if let Request::RememberOcto { serial, reset, .. } = &request {
                    if self.instances.running(serial) || self.session.separate_recovery(serial) {
                        self.hub.reply(client, &[Event::Failed { message: tr("Finish any pending save or alarm recovery and stop the separate service for this OCTO before switching to it.") }]);
                        return;
                    }
                    if self.port.is_some() && reset.is_none() {
                        self.hub.reply(
                            client,
                            &[Event::Failed {
                                message: tr(
                                    "Disconnect the open OCTO before choosing another one.",
                                ),
                            }],
                        );
                        return;
                    }
                    if self.listening.is_some()
                        || !matches!(Target::find(Some(serial)), Ok(Some(_)))
                    {
                        self.hub.reply(client, &[Event::Failed {
                            message: tr("Wait for the OCTO list to settle and check the connection again."),
                        }]);
                        return;
                    }
                    true
                } else {
                    false
                };
                if matches!(request, Request::FollowAquaero { .. }) && self.aquaero.busy() {
                    self.hub.reply(
                        client,
                        &[Event::Failed {
                            message: tr(
                                "This aquaero is busy. Wait for it to finish and read it again.",
                            ),
                        }],
                    );
                    return;
                }
                if self.route_device(client, &request) {
                    return;
                }
                if request == Request::Subscribe {
                    self.hub.subscribe(client);
                    if let Some(desktop) = &self.desktop {
                        let shown = desktop.tray_shown();
                        self.hub.reply(client, &[Event::Tray { shown }]);
                    }
                }
                if let (Request::SetIcon { finish }, Some(desktop)) = (&request, &mut self.desktop)
                {
                    desktop.set_finish(*finish);
                    self.next_desktop = Instant::now();
                }
                let monitoring = self.session.monitor();
                let following = self.session.followed_aquaero().map(str::to_owned);
                let feeding = self.session.leak_enabled();
                let about_hotkeys = match request {
                    Request::SetHotkeys { .. } => Some(false),
                    Request::BindHotkeys => Some(true),
                    _ => None,
                };
                let editing = changes_log(&request);
                let outcome = self.session.handle_queued(
                    client,
                    request,
                    &mut self.port,
                    queued,
                    Instant::now(),
                );
                self.hub.broadcast(&outcome.broadcast);
                self.hub.reply(client, &outcome.reply);
                if choosing && matches!(outcome.reply.as_slice(), [Event::Done]) {
                    if self.port.is_none() {
                        self.next_host_sample = Instant::now() + HOST_INTERVAL;
                    }
                    self.query_refused = None;
                    self.waiting_for = None;
                    self.next_connect = Instant::now();
                }
                if editing && !self.session.changing_log(client) {
                    self.log_answered(client);
                }
                if feeding && !self.session.leak_enabled() {
                    self.shields.invalidate();
                    self.tell_seen();
                }
                if monitoring.aquaero && !self.session.monitor().aquaero {
                    self.aquaero.invalidate();
                }
                if monitoring.boards && !self.session.monitor().boards {
                    self.xt_settings.invalidate();
                }
                if following.as_deref() != self.session.followed_aquaero() {
                    self.tell_seen();
                }
                if monitoring.quadro && !self.session.monitor().quadro {
                    self.quadros.invalidate();
                }
                let done = outcome.reply.contains(&Event::Done);
                if let (Some(ask), true, Some(keys)) = (about_hotkeys, done, &self.keys) {
                    keys.want(self.session.hotkeys().to_vec(), ask);
                }
            }
            Command::Quit {
                client,
                sender,
                submitted,
            } => {
                if let Err(message) = self.instances.disable() {
                    let _ = sender.try_send(line_of(&Event::Failed { message }));
                    return;
                }
                self.aquaero.invalidate();
                self.session.handle(Request::Quit, None, Instant::now());
                if self.session.changing_log(client)
                    && let Some(entry) = self.hub.clients.get_mut(&client)
                {
                    entry.quitting = true;
                    return;
                }
                let handled = self
                    .hub
                    .clients
                    .get(&client)
                    .map_or(0, |entry| entry.handled);
                for _ in handled..submitted {
                    let failed = Event::Failed {
                        message: tr("The service is stopping. It did not carry out this request."),
                    };
                    if sender.try_send(line_of(&failed)).is_err() {
                        return;
                    }
                }
                let _ = sender.try_send(line_of(&Event::Done));
            }
            Command::Hotkeys(Report::Bound(bound), _) => {
                let events = self.session.set_hotkeys_bound(bound);
                self.hub.broadcast(&events);
            }
            Command::Hotkeys(Report::Pressed(hotkey), queued) => {
                if self.session.hotkeys().iter().any(|key| key.id == hotkey) {
                    self.local_request(Request::PressHotkey { hotkey }, queued);
                }
            }
            Command::Hotkeys(Report::Note(text), _) | Command::Note(text) => {
                self.session.note(&text);
            }
            Command::Sleep(Sleep::Going(lock)) => {
                self.instances.sleep(lock.as_ref());
                self.aquaero.invalidate();
                let port = self.port.as_mut().map(|port| port as &mut dyn Port);
                match self.session.going_to_sleep(port) {
                    Ok(events) => self.hub.broadcast(&events),
                    Err(error) => self.lose_device(&error),
                }
                self.quadros.invalidate();
                self.shields.invalidate();
                self.pumps.invalidate();
                self.aquastreams.invalidate();
                self.xt_pumps.invalidate();
                self.xt_settings.invalidate();
                self.poweradjusts.invalidate();
                self.flow_meters.invalidate();
                self.ampinel.invalidate();
                self.farbwerk_usb.invalidate();
                self.highflow_next.invalidate();
                self.farbwerk360.invalidate();
                self.aquaero4s.invalidate();
                self.pump_settings.invalidate();
                self.aquaero4_names.invalidate();
                self.highflow.invalidate();
                self.farbwerk.invalidate();
                self.hub.web.sleeping();
                self.sleep_until = Instant::now() + Duration::from_secs(crate::session::SLEEP_GAP);
                drop(lock);
            }
            Command::Sleep(Sleep::Woke) => {
                self.instances.wake();
                self.hub.web.woke();
                self.sleep_until = Instant::now();
                self.session.woke();
                self.storage_updates();
                self.session.resume_storage();
                crate::nvidia::forget();
                self.aquaero.invalidate();
                self.quadros.invalidate();
                self.shields.invalidate();
                self.pumps.invalidate();
                self.aquastreams.invalidate();
                self.xt_pumps.invalidate();
                self.xt_settings.invalidate();
                self.poweradjusts.invalidate();
                self.flow_meters.invalidate();
                self.ampinel.invalidate();
                self.farbwerk_usb.invalidate();
                self.highflow_next.invalidate();
                self.farbwerk360.invalidate();
                self.aquaero4s.invalidate();
                self.pump_settings.invalidate();
                self.aquaero4_names.invalidate();
                self.highflow.invalidate();
                self.farbwerk.invalidate();
                self.next_look = Instant::now();
                self.rediscover_due = true;
            }
            Command::Desktop(asked, queued) => self.asked(asked, queued),
            Command::Web(asking) => {
                let Some(Asking { ask, reply }) = self.hub.web.for_a_device(asking) else {
                    return;
                };
                let port = self.port.as_mut().map(|port| port as &mut dyn Port);
                let (events, answer) =
                    self.hub
                        .web
                        .answer_request(&mut self.session, ask, port, Instant::now());
                self.hub.broadcast(&events);
                let _ = reply.send(answer);
            }
        }
    }

    fn follow_web(&mut self, now: Instant) {
        let (wanted, password) = self.session.web_wanted();
        let api = self.session.home_assistant_wanted();
        let session = &self.session;
        let followed = self
            .hub
            .web
            .follow(wanted, &password, &api, now, || session.snapshot());
        let mut events = self
            .session
            .web_is(followed.addresses.clone(), followed.problem.clone());
        events.extend(self.session.home_assistant_is(&followed));
        self.hub.broadcast(&events);
    }

    fn follow_audio(&mut self) {
        let audio = &self.session.service_settings().audio;
        let wanted = audio.enabled.then(|| audio.clone());
        let same = match (&self.audio, &wanted) {
            (Some((_, running)), Some(wanted)) => running == wanted,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.audio = None;
            self.audio_problem = None;
            self.audio = wanted.map(|audio| (Capture::start(&audio), audio));
        }
    }

    fn do_what_is_due(&mut self) {
        let now = Instant::now();
        self.follow_web(now);
        let changed = self.session.take_rediscover();
        if now >= self.next_look || changed {
            self.next_look = now + LOOK_INTERVAL;
            self.tell_seen();
            self.note_aquaero();
            let layout = crate::host::hwmon_layout(Path::new(HWMON_ROOT));
            if layout != self.hwmon_layout {
                self.hwmon_layout = layout;
                self.layout_settling = true;
            } else if std::mem::take(&mut self.layout_settling) {
                self.rediscover_due = true;
            }
        }
        let work_begins = !std::mem::replace(&mut self.work_begun, true);
        if changed || work_begins {
            self.follow_audio();
            self.rediscover_due = false;
            self.rediscover(!work_begins);
        } else if std::mem::take(&mut self.rediscover_due) {
            self.rediscover(false);
        }
        if let Some((capture, _)) = &self.audio {
            let problem = capture
                .problem
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(problem) =
                problem.filter(|problem| self.audio_problem.as_ref() != Some(problem))
            {
                self.session
                    // i18n: a line of the event log; {0} says what went wrong
                    .note(&trf("The audio analysis cannot listen: {0}", &[&problem]));
                self.audio_problem = Some(problem);
            }
        }
        let (grown, problems) = self.aquaero.check(now);
        for problem in problems {
            self.session.note(&problem);
        }
        if grown {
            self.tell_hardware();
        }
        let shields_changed = self.shields.check(now);
        let pumps_changed = self.pumps.poll(now);
        let aquastreams_changed = self.aquastreams.poll(now);
        let xt_pumps_changed = self.xt_pumps.poll(now);
        let poweradjusts_changed = self.poweradjusts.poll(now);
        let flow_meters_changed = self.flow_meters.poll(now);
        let ampinel_changed = self.ampinel.poll(now);
        let farbwerk_usb_changed = self.farbwerk_usb.poll(now);
        let highflow_next_changed = self.highflow_next.poll(now);
        let farbwerk360_changed = self.farbwerk360.poll(now);
        let aquaero4s_changed = self.aquaero4s.poll(now);
        if self.quadros.check(now)
            || shields_changed
            || pumps_changed
            || aquastreams_changed
            || xt_pumps_changed
            || poweradjusts_changed
            || flow_meters_changed
            || ampinel_changed
            || farbwerk_usb_changed
            || highflow_next_changed
            || farbwerk360_changed
            || aquaero4s_changed
            || self.aquaero.key(self.session.monitor().aquaero) != self.aquaero_shown
        {
            self.tell_seen();
        }
        while let Some(request) = self.hub.web.next_request(now) {
            if !self.route_device(WEB_CLIENT, &request) {
                let message = tr("Manage other devices in the main Coldplate window.");
                self.hub.reply(WEB_CLIENT, &[Event::Failed { message }]);
            }
        }
        for (client, event) in self.quadros.settings_answers() {
            self.write_answered(client, event);
        }
        for (client, event) in self
            .highflow
            .answers()
            .into_iter()
            .chain(self.farbwerk.answers())
            .chain(self.pump_settings.answers())
            .chain(self.aquaero4_names.answers())
            .chain(self.aquaero.answers(self.session.monitor().aquaero))
            .chain(self.xt_settings.answers(now))
        {
            self.write_answered(client, event);
        }
        let Some(port) = &mut self.port else {
            let _ = self.session.tick(None, now);
            return;
        };
        match self.session.tick(Some(port), now) {
            Ok(events) if events.is_empty() => {}
            Ok(events) => self.hub.broadcast(&events),
            Err(error) => {
                self.lose_device(&error);
                return;
            }
        }
        if now >= self.next_refresh {
            self.next_refresh = now + REFRESH_INTERVAL;
            match self.session.refresh_in_pass(port) {
                Ok(events) => self.hub.broadcast(&events),
                Err(error) => self.lose_device(&error),
            }
        }
    }
}

pub struct SocketFile(pub PathBuf);

impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn bulk_silent(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::ResourceBusy
        | io::ErrorKind::PermissionDenied
        | io::ErrorKind::NotFound
        | io::ErrorKind::InvalidData => error,
        kind => io::Error::new(
            kind,
            // i18n: why the OCTO cannot be used; {0} is the system's error message
            trf(
                "its bulk USB interface, which takes software sensor values, does not answer ({0})",
                &[&error],
            ),
        ),
    }
}

fn without_node() -> (String, ProblemKind) {
    let plugged = usbfs::usb_devices(USB_VENDOR_ID).unwrap_or_default();
    match plugged
        .iter()
        .find(|device| device.has_hid() == Some(false))
    {
        Some(device) => (
            // i18n: why no device is used; {0} is a USB ID such as 0c70:f011
            trf(
                "a device from Aqua Computer is plugged in (USB ID {0}) but shows no HID interface",
                &[&format!("{USB_VENDOR_ID:04x}:{:04x}", device.product_id)],
            ),
            ProblemKind::NoHidInterface {
                product: device.product_id,
            },
        ),
        None => ("none is connected".to_string(), ProblemKind::Other),
    }
}
