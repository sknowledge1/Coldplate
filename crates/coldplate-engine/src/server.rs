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

use coldplate_device::hidraw;
use coldplate_device::octo::{Error as DeviceError, Octo, OctoBulk};
use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::{Audio, DeviceInfo, Event, HostSensorInfo, Request, SeenDevice, read_message};
use coldplate_proto::devices::{self, USB_VENDOR_ID};
use coldplate_proto::octo::USB_PRODUCT_ID;
use coldplate_proto::octo::{
    Names, OVERRIDE_CHANNELS, Override, STATUS_REPORT_ID, STATUS_REPORT_LEN, Settings,
    SoftwareSensor, SoftwareSensorValue,
};

use crate::audio::Capture;
use crate::desktop::{self, Asked, Desktop};
use crate::host::{HWMON_ROOT, HostSensor, Reader};
use crate::hotkeys::{Keys, Report};
use crate::notify::Notify;
use crate::session::{Port, Session};
use crate::sleep::Sleep;
use crate::tray::Shown;

const POLL: Duration = Duration::from_millis(20);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(3);
const STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const HOST_INTERVAL: Duration = Duration::from_secs(1);
const LOOK_INTERVAL: Duration = Duration::from_secs(5);
const CHOICE_INTERVAL: Duration = Duration::from_secs(1);
const DESKTOP_INTERVAL: Duration = Duration::from_millis(200);
const CLIENT_QUEUE: usize = 1024;

pub enum Command {
    Joined {
        client: u64,
        sender: SyncSender<Arc<str>>,
        stream: UnixStream,
    },
    Request {
        client: u64,
        request: Request,
    },
    Left {
        client: u64,
    },
    Hotkeys(Report),
    Sleep(Sleep),
    Desktop(Asked),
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

pub fn accept_clients(listener: UnixListener, commands: Sender<Command>) {
    thread::spawn(move || {
        let mut next_client = 0u64;
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                continue;
            };
            next_client += 1;
            if let Err(error) = serve_client(next_client, stream, commands.clone()) {
                eprintln!("could not take a client: {error}");
            }
        }
    });
}

fn serve_client(client: u64, stream: UnixStream, commands: Sender<Command>) -> io::Result<()> {
    let (sender, outbox) = mpsc::sync_channel::<Arc<str>>(CLIENT_QUEUE);
    let mut writer = stream.try_clone()?;
    let joined = Command::Joined {
        client,
        sender: sender.clone(),
        stream: stream.try_clone()?,
    };
    if commands.send(joined).is_err() {
        return Ok(());
    }

    thread::spawn(move || {
        for line in outbox {
            if writer.write_all(line.as_bytes()).is_err() {
                break;
            }
        }
        let _ = writer.shutdown(Shutdown::Both);
    });

    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        loop {
            match read_message::<Request>(&mut reader) {
                Ok(Some(request)) => {
                    if commands.send(Command::Request { client, request }).is_err() {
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
                Err(_) => break,
            }
        }
        let _ = commands.send(Command::Left { client });
    });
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
    sender: SyncSender<Arc<str>>,
    stream: UnixStream,
    subscribed: bool,
}

#[derive(Default)]
struct Hub {
    clients: HashMap<u64, Client>,
}

impl Hub {
    fn join(&mut self, client: u64, sender: SyncSender<Arc<str>>, stream: UnixStream) {
        self.clients.insert(
            client,
            Client {
                sender,
                stream,
                subscribed: false,
            },
        );
    }

    fn leave(&mut self, client: u64) {
        if let Some(client) = self.clients.remove(&client) {
            let _ = client.stream.shutdown(Shutdown::Both);
        }
    }

    fn subscribe(&mut self, client: u64) {
        if let Some(client) = self.clients.get_mut(&client) {
            client.subscribed = true;
        }
    }

    fn reply(&mut self, client: u64, events: &[Event]) {
        let Some(entry) = self.clients.get(&client) else {
            return;
        };
        let stalled = events
            .iter()
            .any(|event| entry.sender.try_send(line_of(event)).is_err());
        if stalled {
            self.leave(client);
        }
    }

    fn settle(&self) {
        if self.clients.values().any(|client| client.subscribed) {
            // Lets the clients' writer threads pass on the last events.
            thread::sleep(Duration::from_millis(150));
        }
    }

    fn broadcast(&mut self, events: &[Event]) {
        let mut stalled = Vec::new();
        for event in events {
            let line = line_of(event);
            for (&id, client) in &self.clients {
                if !client.subscribed {
                    continue;
                }
                match client.sender.try_send(Arc::clone(&line)) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => stalled.push(id),
                }
            }
        }
        for client in stalled {
            self.leave(client);
        }
    }
}

struct OctoPort {
    octo: Octo,
    bulk: OctoBulk,
    node: PathBuf,
}

impl OctoPort {
    fn open() -> Result<Option<(Self, DeviceInfo)>, DeviceError> {
        let nodes = Octo::find()?;
        let Some(node) = nodes.first() else {
            return Ok(None);
        };
        let octo = Octo::open_read_write(node)?;
        let bulk = OctoBulk::open(node)?;
        let info = bulk.query()?;
        let carried = hidraw::list(USB_VENDOR_ID)
            .ok()
            .and_then(|found| {
                found
                    .into_iter()
                    .find(|device| device.node.as_ref() == Some(node))
            })
            .map_or_else(String::new, |device| device.name);
        let info = DeviceInfo {
            name: devices::shown_name(USB_PRODUCT_ID, &carried),
            serial: info.serial_text(),
            firmware: info.firmware,
            hardware: info.hardware,
        };
        let node = node.clone();
        Ok(Some((Self { octo, bulk, node }, info)))
    }
}

impl Port for OctoPort {
    fn read_settings(&mut self) -> Result<Settings, DeviceError> {
        self.octo.read_settings()
    }

    fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError> {
        self.octo.write_settings(settings)
    }

    fn read_names(&mut self) -> Result<Names, DeviceError> {
        self.octo.read_names()
    }

    fn query(&mut self) -> Result<u8, DeviceError> {
        Ok(self.bulk.query()?.active_profile)
    }

    fn write_names(&mut self, names: &Names) -> Result<(), DeviceError> {
        self.octo.write_names(names)
    }

    fn save(&mut self) -> Result<(), DeviceError> {
        self.octo.save()
    }

    fn send_software_sensors(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> Result<(), DeviceError> {
        Ok(self.bulk.send_software_sensors(values)?)
    }

    fn send_overrides(
        &mut self,
        overrides: &[Override; OVERRIDE_CHANNELS],
    ) -> Result<(), DeviceError> {
        Ok(self.bulk.send_overrides(overrides)?)
    }

    fn holders(&mut self) -> Vec<String> {
        crate::host::holders_of(&self.node)
    }
}

pub struct Service {
    session: Session,
    hub: Hub,
    commands: Receiver<Command>,
    host: Vec<HostSensor>,
    reader: Reader,
    octo_node: Option<PathBuf>,
    hwmon_layout: Vec<(String, PathBuf)>,
    layout_settling: bool,
    rediscover_due: bool,
    stop: Arc<AtomicBool>,
    port: Option<OctoPort>,
    waiting_for: Option<String>,
    next_connect: Instant,
    next_refresh: Instant,
    next_host_sample: Instant,
    next_look: Instant,
    last_status: Instant,
    keys: Option<Keys>,
    work_from: Instant,
    audio: Option<(Capture, Audio)>,
    audio_problem: Option<String>,
    work_begun: bool,
    discover: Box<dyn Fn(coldplate_ipc::Monitor) -> Vec<HostSensor>>,
    released: Box<dyn FnMut() -> Option<String>>,
    next_choice_check: Instant,
    desktop: Option<Desktop>,
    next_desktop: Instant,
    notify: Notify,
}

fn seen_devices() -> Vec<SeenDevice> {
    hidraw::list(USB_VENDOR_ID)
        .unwrap_or_default()
        .into_iter()
        .map(|found| {
            let known = devices::lookup(found.product_id);
            SeenDevice {
                product: found.product_id,
                name: devices::shown_name(found.product_id, &found.name),
                kind: known.map_or_else(String::new, |known| tr(known.kind)),
                serial: found.serial,
                supported: known.is_some_and(|known| known.support == devices::Support::Full),
                kernel_driver: found.driver == "aquacomputer_d5next",
                unreachable: found.node.is_none(),
            }
        })
        .collect()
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

impl Service {
    pub fn new(
        session: Session,
        host: Vec<HostSensor>,
        commands: Receiver<Command>,
        stop: Arc<AtomicBool>,
    ) -> Self {
        let now = Instant::now();
        let mut reader = Reader::default();
        reader.set(&host);
        Self {
            session,
            hub: Hub::default(),
            commands,
            host,
            reader,
            octo_node: None,
            hwmon_layout: crate::host::hwmon_layout(Path::new(HWMON_ROOT)),
            layout_settling: false,
            rediscover_due: false,
            stop,
            port: None,
            waiting_for: None,
            next_connect: now,
            next_refresh: now,
            next_host_sample: now,
            next_look: now,
            last_status: now,
            keys: None,
            work_from: now,
            audio: None,
            audio_problem: None,
            work_begun: false,
            discover: Box::new(crate::host::discover_all),
            released: Box::new(|| None),
            next_choice_check: now,
            desktop: None,
            next_desktop: now,
            notify: Notify::none(),
        }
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
    pub fn with_release(mut self, released: impl FnMut() -> Option<String> + 'static) -> Self {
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
    pub fn with_notify(mut self, notify: Notify) -> Self {
        self.notify = notify;
        self
    }

    pub fn run(mut self) {
        self.notify.ready();
        // i18n: a line of the event log
        self.session.note(&tr("The service started"));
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
            let events = self.session.waiting(&reason);
            self.hub.broadcast(&events);
        }
        if let Some(keys) = &self.keys {
            keys.want(self.session.hotkeys().to_vec(), false);
        }
        while !self.stop.load(Ordering::Relaxed) && !self.session.quit_requested() {
            let now = Instant::now();
            self.notify.alive(now);
            if now >= self.next_choice_check {
                self.next_choice_check = now + CHOICE_INTERVAL;
                if let Some(why) = (self.released)() {
                    eprintln!("{why}");
                    self.session.note(&why);
                    break;
                }
            }
            for (client, event) in self.session.log_answers(false) {
                self.hub.reply(client, &[event]);
            }
            self.follow_desktop(now);
            if now < self.work_from {
                self.wait_for_work(now);
                continue;
            }
            if self.port.is_none() && now >= self.next_connect {
                self.next_connect = now + RECONNECT_INTERVAL;
                self.connect(now);
            }
            if self.port.is_some() {
                self.read_device();
                while let Ok(command) = self.commands.try_recv() {
                    self.notify.alive(Instant::now());
                    self.handle(command);
                }
            } else {
                self.wait_without_device();
            }
            self.do_what_is_due();
        }

        self.notify.stopping();
        let port = self.port.as_mut().map(|port| port as &mut dyn Port);
        let exported = self.session.finish(port);
        self.hub.broadcast(&exported);
        self.hub.settle();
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

    fn asked(&mut self, asked: Asked) {
        let request = match asked {
            Asked::Stop(why) => {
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
        let port = self.port.as_mut().map(|port| port as &mut dyn Port);
        let outcome = self.session.handle(request, port, Instant::now());
        self.hub.broadcast(&outcome.broadcast);
        self.next_desktop = Instant::now();
    }

    fn connect(&mut self, now: Instant) {
        let opened = OctoPort::open().and_then(|found| match found {
            Some((mut port, info)) => {
                let events = self.session.connected(&mut port, info.clone())?;
                Ok(Some((port, info, events)))
            }
            None => Ok(None),
        });
        let reason = match opened {
            Ok(Some((port, info, events))) => {
                if self.session.stand_by(false) {
                    // i18n: a line of the event log
                    self.session.note(&tr(
                        "The other Coldplate service let go of the device; this one takes over.",
                    ));
                }
                // i18n: a line of the event log; {0} is "…" and the last three digits of a serial number, {1} a version
                self.session.note(&trf(
                    "OCTO {0} connected (firmware {1})",
                    &[&end_of(&info.serial), &info.firmware],
                ));
                if self.octo_node.as_ref() != Some(&port.node) {
                    self.octo_node = Some(port.node.clone());
                    self.rediscover_due = true;
                }
                self.port = Some(port);
                self.waiting_for = None;
                self.last_status = now;
                self.next_refresh = now + REFRESH_INTERVAL;
                self.hub.broadcast(&events);
                return;
            }
            Ok(None) => {
                self.session.stand_by(false);
                "none is connected".to_string()
            }
            Err(DeviceError::Io(error)) if error.kind() == io::ErrorKind::ResourceBusy => {
                let by_coldplate = coldplate_device::hidraw::held_by_coldplate(&error);
                let reason = coldplate_ipc::package::held_elsewhere(by_coldplate);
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
            Err(error) => {
                self.session.stand_by(false);
                error.to_string()
            }
        };
        if self.waiting_for.as_ref() != Some(&reason) {
            eprintln!("waiting for an OCTO: {reason}");
            let events = self.session.waiting(&reason);
            self.hub.broadcast(&events);
            self.waiting_for = Some(reason);
        }
    }

    fn lose_device(&mut self, why: &dyn std::fmt::Display) {
        // i18n: a line of the event log; {0} says why the device is gone
        self.session.note(&trf("Lost the OCTO: {0}", &[why]));
        self.port = None;
        self.next_connect = Instant::now() + RECONNECT_INTERVAL;
        self.next_host_sample = Instant::now() + HOST_INTERVAL;
        let events = self.session.disconnected();
        self.hub.broadcast(&events);
    }

    fn read_device(&mut self) {
        let Some(port) = &mut self.port else {
            return;
        };
        match port.octo.read_status_report(POLL) {
            Ok(report) if report.len() >= STATUS_REPORT_LEN && report[0] == STATUS_REPORT_ID => {
                self.last_status = Instant::now();
                self.sample(Some(&report));
                if self.session.take_reopen() {
                    self.reopen();
                }
            }
            Ok(_) | Err(DeviceError::NoStatus) => {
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

    fn wait_for_work(&mut self, now: Instant) {
        let wait = self
            .work_from
            .saturating_duration_since(now)
            .min(self.longest_wait());
        match self.commands.recv_timeout(wait) {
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
        self.port = None;
        self.connect(Instant::now());
        if self.port.is_none() {
            // i18n: why the device is gone, after "Lost the OCTO:"
            self.lose_device(&tr("it could not be opened again after it started again"));
        }
    }

    fn wait_without_device(&mut self) {
        let due = self.next_connect.min(self.next_host_sample);
        let wait = due
            .saturating_duration_since(Instant::now())
            .min(self.longest_wait());
        match self.commands.recv_timeout(wait) {
            Ok(command) => self.handle(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(wait),
        }
        let now = Instant::now();
        if self.port.is_none() && now >= self.next_host_sample {
            self.next_host_sample = now + HOST_INTERVAL;
            self.sample(None);
        }
    }

    fn sample(&mut self, report: Option<&[u8]>) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let host = self.read_host();
        let port = self.port.as_mut().map(|port| port as &mut dyn Port);
        match self.session.sample(time, report, host, port) {
            Ok(events) => self.hub.broadcast(&events),
            Err(error) => self.lose_device(&error),
        }
    }

    fn read_host(&mut self) -> Vec<Option<i64>> {
        let readings = self.reader.read(&self.host);
        for (chip, seconds) in &readings.stalled {
            // i18n: a line of the event log; {0} is the name of a sensor chip of the computer, such as
            // i18n: drivetemp, {1} a number of seconds
            self.session.note(&trf(
                "The sensor chip {0} took longer than half a second to answer; its values are left out for {1} s.",
                &[chip, seconds],
            ));
        }
        self.rediscover_due |= readings.moved;
        readings.values
    }

    fn rediscover(&mut self, tell: bool) {
        let before = host_sensor_infos(&self.host);
        self.host = (self.discover)(self.session.monitor());
        let own = self
            .port
            .as_ref()
            .map(|port| port.node.clone())
            .or_else(|| Octo::find().ok()?.into_iter().next());
        if let Some(node) = own {
            self.host.retain(|sensor| !sensor.on_hidraw(&node));
        }
        if let Some((capture, audio)) = &self.audio {
            self.host
                .extend(crate::host::audio_sensors(audio, &capture.levels));
        }
        self.reader.set(&self.host);
        let found = host_sensor_infos(&self.host);
        if tell || found != before {
            let events = self.session.set_hardware(found);
            self.hub.broadcast(&events);
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Joined {
                client,
                sender,
                stream,
            } => self.hub.join(client, sender, stream),
            Command::Left { client } => {
                self.hub.leave(client);
                self.session.left(client);
            }
            Command::Request { client, request } => {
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
                let about_hotkeys = match request {
                    Request::SetHotkeys { .. } => Some(false),
                    Request::BindHotkeys => Some(true),
                    _ => None,
                };
                let port = self.port.as_mut().map(|port| port as &mut dyn Port);
                let outcome = self
                    .session
                    .handle_from(client, request, port, Instant::now());
                self.hub.broadcast(&outcome.broadcast);
                self.hub.reply(client, &outcome.reply);
                let done = outcome.reply.contains(&Event::Done);
                if let (Some(ask), true, Some(keys)) = (about_hotkeys, done, &self.keys) {
                    keys.want(self.session.hotkeys().to_vec(), ask);
                }
            }
            Command::Hotkeys(Report::Bound(bound)) => {
                let events = self.session.set_hotkeys_bound(bound);
                self.hub.broadcast(&events);
            }
            Command::Hotkeys(Report::Pressed(hotkey)) => {
                let port = self.port.as_mut().map(|port| port as &mut dyn Port);
                let request = Request::PressHotkey { hotkey };
                let outcome = self.session.handle(request, port, Instant::now());
                self.hub.broadcast(&outcome.broadcast);
            }
            Command::Hotkeys(Report::Note(text)) => self.session.note(&text),
            Command::Sleep(Sleep::Going(lock)) => {
                let port = self.port.as_mut().map(|port| port as &mut dyn Port);
                if let Err(error) = self.session.going_to_sleep(port) {
                    self.lose_device(&error);
                }
                drop(lock);
            }
            Command::Sleep(Sleep::Woke) => {
                self.session.woke();
                self.rediscover_due = true;
            }
            Command::Desktop(asked) => self.asked(asked),
        }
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
        if now >= self.next_look {
            self.next_look = now + LOOK_INTERVAL;
            let events = self.session.set_seen(seen_devices());
            self.hub.broadcast(&events);
            let layout = crate::host::hwmon_layout(Path::new(HWMON_ROOT));
            if layout != self.hwmon_layout {
                self.hwmon_layout = layout;
                self.layout_settling = true;
            } else if std::mem::take(&mut self.layout_settling) {
                self.rediscover_due = true;
            }
        }
        let work_begins = !std::mem::replace(&mut self.work_begun, true);
        if self.session.take_rediscover() || work_begins {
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
        let Some(port) = &mut self.port else {
            let _ = self.session.tick(None, now);
            return;
        };
        if let Err(error) = self.session.tick(Some(port), now) {
            self.lose_device(&error);
            return;
        }
        if now >= self.next_refresh {
            self.next_refresh = now + REFRESH_INTERVAL;
            match self.session.refresh(port) {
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

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
