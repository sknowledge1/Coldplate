mod aquaero4;
mod aquaero4_alarms;
mod aquaero4_controllers;
mod aquaero4_timer;
mod aquaero_feed;
mod aquaero_move;
mod aquaero_software;
mod aquaero_source;
mod aquaero_start;
mod aquastream_xt;
mod controller;
mod d5next;
mod farbwerk;
mod follow;
mod highflow;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coldplate_engine::aquaero::{self, Slot, State};
use coldplate_engine::config::{Automation, Config};
use coldplate_engine::effects::{Delivery, Doer, Errand, Mail, Message, Note};
use coldplate_engine::host::{self, HostSensor};
use coldplate_engine::play::Clock;
use coldplate_engine::quadro;
use coldplate_engine::readings::Source;
use coldplate_engine::server::host_sensor_infos;
use coldplate_engine::session::{Port, Session};
use coldplate_engine::usb_readings;
use coldplate_engine::web::{Asking, Web};
use coldplate_ipc::aquaero::{
    AssignmentChange, AssignmentEdit, ModeChange, PointChange, PointField, PresetChange,
    SharedAssignmentChange, SharedAssignmentEdit, SharedPointChange, SharedPointEdit,
    SharedPresetChange, SharedPresetEdit, SharedTargetChange, SharedTargetEdit,
    Snapshot as AquaeroSettings, TargetChange,
};
use coldplate_ipc::folders::Folders;
use coldplate_ipc::graph::{Block, Graph, Input, Kind};
use coldplate_ipc::i18n::{tr, tr_later, trf};
use coldplate_ipc::{
    Accounts, Action, Category, ControlKind, DeviceInfo, Event, HostSensorInfo, InputControl,
    InputValue, LogSet, MailAccount, MqttAccount, OutputAction, Power, Press, ProblemKind, Request,
    SeenDevice, Unit, VirtualSensor,
};
use coldplate_proto::aquaero::{
    FanReading, PUMP_COUNT, PumpReading, Readings, Status as ReportStatus,
};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::octo::{
    CONTROLLERS_PER_STRIP, CurvePoint, FIRST_STRIP_CHANNEL, Fan, FanMode, FanStatus, LedController,
    LedRecord, NAMES_REPORT_ID, NAMES_REPORT_LEN, NameSlot, Names, OVERRIDE_CHANNELS, Override,
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRIP_COUNT, Setting, Settings, SoftwareSensor,
    SoftwareSensorValue, Status, StripStatus, Temperature, TemperatureSensor, strip_of,
};

use crate::DemoAquaero;
use crate::client::{Backend, Deliver, Incoming};
use crate::firmware::{Firmware, SoftwareSensors};

const HISTORY: u64 = 900;
const SAVE_DELAY: Duration = Duration::from_millis(3800);
const DEMO_PORT: u16 = 3194;
const FULL_SPEED: [f32; 8] = [
    1680.0, 1450.0, 1380.0, 1335.0, 1465.0, 1360.0, 2780.0, 1500.0,
];

pub struct Demo {
    requests: Sender<Asked>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Water {
    #[value(help = "Climb from 25 to 45 °C and back")]
    Ramp,
    #[value(help = "Jump from 30 to 48 °C for one second")]
    Spike,
    #[value(help = "Lose the reading for ten seconds, then return to 30 °C")]
    Missing,
    #[value(help = "Stay at 30 °C")]
    Constant,
}

impl Water {
    fn reading(self, second: u32) -> Option<f32> {
        let phase = second % 20;
        match self {
            Self::Ramp => Some(45.0 - 2.0 * phase.abs_diff(10) as f32),
            Self::Spike if phase == 10 => Some(48.0),
            Self::Missing if phase < 10 => None,
            Self::Spike | Self::Missing | Self::Constant => Some(30.0),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Controllers {
    pub water: Option<Water>,
    pub octo_replacement: bool,
    pub second_octo: bool,
    pub separate: bool,
    pub aquaero: Option<DemoAquaero>,
    pub quadros: u8,
}

impl Controllers {
    fn pair(self) -> bool {
        matches!(self.aquaero, Some(DemoAquaero::Pair))
    }
}

enum Asked {
    Request(Request),
    Stop,
    Start { safe_mode: bool },
    Web(Asking),
}

impl Backend for Demo {
    fn send(&self, request: Request) {
        let _ = self.requests.send(Asked::Request(request));
    }

    fn stop_service(&self) {
        let _ = self.requests.send(Asked::Stop);
    }

    fn start_service(&self, safe_mode: bool) {
        let _ = self.requests.send(Asked::Start { safe_mode });
    }
}

pub fn start(
    deliver: Deliver,
    live: bool,
    seed: Option<Config>,
    problem: Option<ProblemKind>,
    controllers: Controllers,
) -> Demo {
    let live = live && std::env::var("COLDPLATE_STATIC_DEMO").as_deref() != Ok("1");
    let (requests, queue) = mpsc::channel();
    let asks = requests.clone();
    let web = Web::new(Arc::new(move |asking| {
        asks.send(Asked::Web(asking)).is_ok()
    }));
    thread::spawn(move || {
        run(
            &queue,
            &deliver,
            live && problem.is_none(),
            seed,
            problem,
            controllers,
            web,
        );
    });
    Demo { requests }
}

fn pass(web: &Web, deliver: &Deliver, events: Vec<Event>) {
    web.tell(&events);
    for event in events {
        deliver(Incoming::Event(event));
    }
}

fn follow_web(web: &mut Web, device: &mut Device, deliver: &Deliver, running: bool) {
    let (mut wanted, password) = device.session.web_wanted();
    wanted.on &= running;
    let mut api = device.session.home_assistant_wanted();
    api.on &= running;
    let session = &device.session;
    let followed = web.follow(wanted, &password, &api, Instant::now(), || {
        session.snapshot()
    });
    let mut events = device
        .session
        .web_is(followed.addresses.clone(), followed.problem.clone());
    events.extend(device.session.home_assistant_is(&followed));
    pass(web, deliver, events);
}

pub(crate) static DATA: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn run(
    queue: &Receiver<Asked>,
    deliver: &Deliver,
    live: bool,
    seed: Option<Config>,
    problem: Option<ProblemKind>,
    controllers: Controllers,
    mut web: Web,
) {
    let mut device = Device::new(seed, controllers, live);
    let mut next = Instant::now() + Duration::from_secs(1);
    let _ = DATA.set(device.folder.join("data"));
    let connect = |device: &mut Device| {
        deliver(Incoming::Connected(0));
        for event in device.snapshot() {
            deliver(Incoming::Event(event));
        }
        if let Some(kind) = problem {
            deliver(Incoming::Event(Event::Device {
                device: None,
                connection: 0,
            }));
            deliver(Incoming::Event(Event::DeviceProblem {
                message: String::new(),
                kind,
            }));
        }
    };
    connect(&mut device);
    let mut running = true;
    let mut saving: Vec<(Instant, Vec<Event>)> = Vec::new();
    loop {
        while saving
            .first()
            .is_some_and(|(due, _)| Instant::now() >= *due)
        {
            pass(&web, deliver, saving.remove(0).1);
        }
        follow_web(&mut web, &mut device, deliver, running);
        let updates = device.storage_updates();
        if running && !updates.is_empty() {
            pass(&web, deliver, updates);
        }
        while let Some(request) = web.next_request(Instant::now()).filter(|_| running) {
            let events = device.handle(request);
            pass(&web, deliver, web.answered(&events, Instant::now()));
        }
        let due = saving.first().map_or(next, |(due, _)| next.min(*due));
        let mut wait = due.saturating_duration_since(Instant::now());
        if device.session.reads_logs() {
            wait = wait.min(Duration::from_millis(20));
        }
        let incoming = if device.session.changing_log(0) {
            std::thread::sleep(wait);
            Err(RecvTimeoutError::Timeout)
        } else {
            queue.recv_timeout(wait)
        };
        match incoming {
            Ok(Asked::Request(request)) if running => {
                let written = match &request {
                    Request::ApplyQuadroSettings { serial, query, .. }
                    | Request::SetQuadroLed { serial, query, .. }
                    | Request::SwitchQuadroProfile { serial, query, .. }
                        if live =>
                    {
                        Some(Event::QuadroWritten {
                            serial: serial.clone(),
                            query: *query,
                            more: true,
                        })
                    }
                    Request::SetD5NextDisplay { serial, query, .. }
                    | Request::SetD5NextLighting { serial, query, .. }
                    | Request::Farbwerk360Settings {
                        serial,
                        query,
                        edit: Some(_),
                    }
                    | Request::HighFlowSettings {
                        serial,
                        query,
                        edit: Some(_),
                        ..
                    } if live => Some(Event::SettingsWritten {
                        serial: serial.clone(),
                        query: *query,
                    }),
                    _ => None,
                };
                let mut events = device.handle(request);
                if let Some(written) = written
                    && let [
                        _,
                        Event::QuadroSettings { report: Ok(_), .. }
                        | Event::Farbwerk360Settings { result: Ok(_), .. }
                        | Event::HighFlowSettings { result: Ok(_), .. }
                        | Event::D5NextSettings { result: Ok(_), .. },
                    ] = events.as_slice()
                {
                    let answer = events.split_off(1);
                    let mut due = Some(Instant::now() + SAVE_DELAY);
                    if let [Event::QuadroSettings { serial, .. }] = answer.as_slice()
                        && let Some(quadro) =
                            device.quadros.iter_mut().find(|d| d.serial == *serial)
                    {
                        // One save covers all changes that arrive before it.
                        let earlier = saving
                            .extract_if(.., |(_, waiting)| {
                                matches!(waiting.as_slice(),
                                    [Event::QuadroSettings { serial: other, .. }] if other == serial)
                            })
                            .last();
                        if quadro.wrote {
                            quadro.saves_at = due;
                        } else {
                            due = earlier.map(|(due, _)| due);
                        }
                    }
                    if let Some(due) = due {
                        saving.push((due, answer));
                        saving.sort_by_key(|(due, _)| *due);
                        events.push(written);
                    } else {
                        events.extend(answer);
                    }
                }
                pass(&web, deliver, events);
            }
            Ok(Asked::Web(asking)) if running => {
                let Some(Asking { ask, reply }) = web.for_a_device(asking) else {
                    continue;
                };
                let (events, answer) = web.answer_request(
                    &mut device.session,
                    ask,
                    Some(&mut device.hardware),
                    Instant::now(),
                );
                pass(&web, deliver, events);
                let _ = reply.send(answer);
            }
            Ok(Asked::Request(_) | Asked::Web(_)) => {}
            Ok(Asked::Stop) => {
                saving.clear();
                if std::mem::take(&mut running) {
                    deliver(Incoming::Disconnected);
                }
            }
            Ok(Asked::Start { safe_mode }) => {
                if !running {
                    running = true;
                    device.reconnect_quadros();
                    if safe_mode {
                        device.enter_safe_mode();
                    }
                    connect(&mut device);
                }
            }
            Err(RecvTimeoutError::Timeout) if Instant::now() < next => {}
            Err(RecvTimeoutError::Timeout) => {
                next += Duration::from_secs(1);
                if running {
                    pass(&web, deliver, device.follow_aquaero4_profile());
                }
                if live && running {
                    let events = device.sample(now());
                    pass(&web, deliver, events);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32 - 0.5
    }
}

#[derive(Default)]
struct Quiet {
    tests: Vec<Errand>,
}

impl Doer for Quiet {
    fn sound(&mut self, _sound: &str) {}

    fn notify(&mut self, _note: &Note) {}

    fn journal(&mut self, _source: &str, _text: &str, _category: Category) {}

    fn start_unit(&mut self, _unit: &str) {}

    fn command(&mut self, _command: &str) {}

    fn power(&mut self, _what: Power, _action: &str) {}

    fn mail(&mut self, _account: &MailAccount, _mail: &Mail, errand: Errand) {
        if matches!(errand, Errand::Test(..)) {
            self.tests.push(errand);
        }
    }

    fn mqtt(&mut self, _account: &MqttAccount, _message: &Message, errand: Errand) {
        if matches!(errand, Errand::Test(..)) {
            self.tests.push(errand);
        }
    }

    fn delivered(&mut self) -> Vec<Delivery> {
        self.tests
            .drain(..)
            .map(|errand| Delivery {
                errand,
                // i18n: the outcome of the test of an account in the demo, which has no network
                result: Err(tr("the demo sends nothing")),
            })
            .collect()
    }

    fn processes(&mut self) -> HashSet<String> {
        HashSet::new()
    }

    fn clock(&self) -> Clock {
        use chrono::{Datelike as _, Timelike as _};
        let now = chrono::Local::now();
        Clock {
            seconds: now.num_seconds_from_midnight(),
            weekday: now.weekday().num_days_from_monday() as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Spin {
    turns: bool,
    since: u8,
    reading: u16,
    stalled: u8,
}

impl Spin {
    const STOPS: f32 = 0.05;
    const STARTS: f32 = 0.10;

    fn signal(&self) -> bool {
        if self.turns {
            self.since >= 2
        } else {
            self.reading > 0
        }
    }

    fn second(&mut self, power: f32, speed: f32) -> bool {
        if self.turns && power <= Self::STOPS {
            *self = Self {
                turns: false,
                since: 0,
                ..*self
            };
        } else if !self.turns && power >= Self::STARTS {
            *self = Self {
                turns: true,
                since: 0,
                ..*self
            };
        }
        self.since = self.since.saturating_add(1);
        if self.turns {
            self.reading = speed as u16;
        } else if self.since > 3 {
            self.reading = 0;
        }
        self.stalled = if power > 0.0 && self.reading == 0 {
            self.stalled.saturating_add(1)
        } else {
            0
        };
        self.stalled >= 5
    }
}

struct Hardware {
    settings: Settings,
    names: Names,
    fed: SoftwareSensors,
    overrides: [Override; Fan::COUNT],
    strip_scales: [u16; STRIP_COUNT],
    last: Option<Status>,
}

type DeviceError = coldplate_engine::session::DeviceError;

impl Port for Hardware {
    fn read_settings(&mut self) -> Result<Settings, DeviceError> {
        Ok(self.settings.clone())
    }

    fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError> {
        self.settings = settings.clone();
        Ok(())
    }

    fn read_names(&mut self) -> Result<Names, DeviceError> {
        Ok(self.names.clone())
    }

    fn query(&mut self) -> Result<u8, DeviceError> {
        Ok(self.settings.get(Setting::ActiveProfile) as u8)
    }

    fn write_names(&mut self, names: &Names) -> Result<(), DeviceError> {
        self.names = names.clone();
        Ok(())
    }

    fn save(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }

    fn send_software_sensors(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> Result<(), DeviceError> {
        self.fed.supply(values);
        Ok(())
    }

    fn send_overrides(
        &mut self,
        overrides: &[Override; OVERRIDE_CHANNELS],
    ) -> Result<(), DeviceError> {
        self.overrides
            .copy_from_slice(&overrides[..FIRST_STRIP_CHANNEL]);
        for (scale, strip) in self
            .strip_scales
            .iter_mut()
            .zip(&overrides[FIRST_STRIP_CHANNEL..])
        {
            *scale = strip.output_scale as u16;
        }
        Ok(())
    }

    fn send_screen(
        &mut self,
        _: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
        _: std::time::Duration,
    ) -> Result<(), DeviceError> {
        Ok(())
    }
    fn send_sound(&mut self, _: &[[u8; 4]; LedController::COUNT]) -> Result<(), DeviceError> {
        Ok(())
    }

    fn read_status(&mut self, _: Duration) -> Result<Option<Status>, DeviceError> {
        let Some(last) = &mut self.last else {
            return Err(DeviceError::NoStatus);
        };
        last.uptime_deciseconds = last.uptime_deciseconds.saturating_add(10);
        for (fan, held) in last.fans.iter_mut().zip(&self.overrides) {
            fan.input_offset = held.input_offset;
            fan.output_offset = held.output_offset;
            fan.output_scale = held.output_scale as u16;
        }
        for (strip, scale) in last.strips.iter_mut().zip(self.strip_scales) {
            strip.output_scale = scale;
        }
        Ok(Some(last.clone()))
    }
}

enum Assignment {
    Single(AssignmentChange),
    Shared(SharedAssignmentChange),
}

pub struct Device {
    session: Session,
    hardware: Hardware,
    serial: (u16, u16),
    noise: Noise,
    firmware: Firmware,
    water: f32,
    cpu: f32,
    speeds: [f32; 8],
    fans: [Spin; 8],
    uptime: u32,
    clock: Vec<HostSensor>,
    speed_slots: Vec<(usize, String)>,
    aquaero4: aquaero4::Unit,
    aquaero_noise: Noise,
    aquaero_drift: f32,
    aquaero_fed: aquaero_feed::Fed,
    aquaero_setup: AquaeroSettings,
    aquaero_5_setup: Option<AquaeroSettings>,
    aquaero_mode: Option<(AquaeroSettings, ModeChange)>,
    aquaero_assignment: Option<(AquaeroSettings, Assignment)>,
    aquaero_move: Option<(AquaeroSettings, coldplate_ipc::aquaero::ControllerChange)>,
    aquaero_software: Option<(AquaeroSettings, coldplate_ipc::aquaero::SoftwareChange)>,
    aquaero_start: Option<(AquaeroSettings, coldplate_ipc::aquaero::StartChange)>,
    aquaero_source: Option<(AquaeroSettings, coldplate_ipc::aquaero::SourceChange)>,
    aquaero_preset: Option<(AquaeroSettings, PresetChange)>,
    aquaero_shared_preset: Option<(AquaeroSettings, SharedPresetChange)>,
    aquaero_target: Option<(AquaeroSettings, TargetChange)>,
    aquaero_shared_target: Option<(AquaeroSettings, SharedTargetChange)>,
    aquaero_point: Option<(AquaeroSettings, (PointField, PointChange))>,
    aquaero_shared_point: Option<(AquaeroSettings, (PointField, SharedPointChange))>,
    aquaero_temperatures: [Option<i16>; coldplate_proto::aquaero::SOURCE_COUNT],
    aquaero_read: Option<u32>,
    controllers: Controllers,
    folder: PathBuf,
    quadros: Vec<controller::Quadro>,
    farbwerk: farbwerk::Device,
    pump: coldplate_ipc::d5next::Snapshot,
    pump_read: d5next::Read,
    highflow: highflow::Meter,
    xt: aquastream_xt::Pump,
    leak_feed: coldplate_engine::leakshield::Feeder,
    shield: coldplate_proto::leakshield::Status,
    leak_expiry: [Option<u64>; 2],
    reversed: bool,
}

const AQUAERO_SERIAL: &str = "00000-00003";
const AQUAERO_5_SERIAL: &str = "00000-00023";
const AQUAERO_STATUS: ReportStatus = ReportStatus {
    structure: coldplate_proto::aquaero::STRUCTURE_VERSION,
    firmware: 2009,
    hardware: 6000,
};

const AQUAERO_5_FALLBACK: i16 = 4700;
const AQUABUS_POWER: [u16; 4] = [10000, 10000, 6800, 5800];
const AQUAERO_5_STATUS: ReportStatus = ReportStatus {
    hardware: 5600,
    ..AQUAERO_STATUS
};

fn aquaero_readings(status: ReportStatus, drift: f32, noise: &mut Noise) -> Readings {
    let mut wobble = |base: f32, spread: f32| base + drift * spread + noise.next() * spread * 0.2;
    let fan = |rpm: f32, power_centipercent, voltage_centivolts, current_milliamps: f32, watts| {
        Some(FanReading {
            rpm: rpm as u16,
            power_centipercent,
            voltage_centivolts,
            current_milliamps: current_milliamps as u16,
            power_centiwatts: watts as u16,
        })
    };
    let mut readings = Readings {
        status,
        temperatures: [None; 8],
        expansion_temperatures: [None; 8],
        software_sensors: [None; 8],
        virtual_sensors: [None; 4],
        aquabus_sensors: [None; 16],
        amplifiers: [None; 12],
        flows: [None; 14],
        fans: [None; 12],
        pumps: [PumpReading::default(); PUMP_COUNT],
        led_channels: [10000, 0, 1577],
        relay: 0,
        power_outputs: [5882, 3200],
    };
    if status == AQUAERO_5_STATUS {
        readings.led_channels = [6400, 2500, 3421];
        readings.relay = 1;
        readings.power_outputs = [4200, 10000];
        readings.temperatures[0] = Some(wobble(2610.0, 35.0) as i16);
        readings.temperatures[1] = Some(wobble(2840.0, 30.0) as i16);
        readings.software_sensors[0] = Some(AQUAERO_5_FALLBACK);
        readings.amplifiers[0] = Some(wobble(4100.0, 40.0) as i16);
        readings.flows[0] = Some(wobble(815.0, 12.0) as u16);
        readings.fans[0] = fan(wobble(730.0, 20.0), 4000, 480, 210.0, 101.0);
        readings.fans[1] = fan(wobble(1420.0, 20.0), 8000, 960, 270.0, 259.0);
        readings.pumps[1] = PumpReading {
            rpm: Some(wobble(2290.0, 20.0) as u16),
            voltage_centivolts: Some(1192),
            current_milliamps: None,
        };
        return readings;
    }
    readings.temperatures[0] = Some(wobble(3300.0, 30.0) as i16);
    readings.expansion_temperatures[2] = Some(wobble(2412.0, 25.0) as i16);
    readings.software_sensors[0] = Some(wobble(4520.0, 200.0) as i16);
    readings.software_sensors[1] = Some(5000);
    readings.virtual_sensors[0] = readings.temperatures[0]
        .zip(readings.expansion_temperatures[2])
        .map(|(a, b)| a - b);
    readings.aquabus_sensors[0] = Some(wobble(2780.0, 35.0) as i16);
    let warm = wobble(0.0, 20.0) as i16;
    for (index, centidegrees) in [(0, 2211), (1, 2211), (2, 2091), (3, 2091), (6, 2760)] {
        readings.amplifiers[index] = Some(centidegrees + warm);
    }
    readings.flows[0] = Some(wobble(271.0, 6.0) as u16);
    readings.flows[1] = Some(0);
    readings.flows[4] = Some(wobble(234.0, 5.0) as u16);
    let first = wobble(475.0, 12.0);
    let seventh = wobble(642.0, 15.0);
    readings.fans[0] = fan(wobble(1586.0, 25.0), 7500, 904, first, first * 0.904);
    readings.fans[1] = fan(wobble(922.0, 15.0), 4800, 577, 0.0, 0.0);
    readings.fans[2] = fan(wobble(1978.0, 30.0), 3000, 1183, 0.0, 0.0);
    readings.fans[3] = fan(wobble(1947.0, 30.0), 3000, 1184, 0.0, 0.0);
    readings.fans[6] = fan(wobble(1105.0, 20.0), 6800, 817, seventh, seventh * 0.817);
    readings.fans[7] = fan(wobble(1240.0, 20.0), 5600, 0, 0.0, 0.0);
    readings.fans[8] = fan(wobble(980.0, 15.0), 3000, 0, 0.0, 0.0);
    readings.pumps[0] = PumpReading {
        rpm: Some(wobble(3140.0, 30.0) as u16),
        voltage_centivolts: Some(1201),
        current_milliamps: Some(wobble(583.0, 12.0) as u16),
    };
    readings
}

fn aquaero_settings(demo: Option<DemoAquaero>) -> AquaeroSettings {
    use coldplate_ipc::aquaero::{
        BusFan, Control, Controllers, Curve, Mode, Output, Point, Software, SoftwareUsers, Target,
    };
    use coldplate_proto::aquaero::{FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST};

    let pair = Output {
        mode: Mode::Pwm,
        flags: FLAG_START_BOOST,
        min_rpm: 400,
        max_rpm: 2800,
        min_power: 0,
        max_power: 10000,
        boost_power: 10000,
        boost_seconds: 2,
        fuse_ma: 1000,
        control: Control::Preset {
            number: 3,
            hundredths: 3000,
        },
    };
    let mut targets = [Target {
        source: 0xffff,
        target: Some(3500),
    }; 8];
    targets[0] = Target {
        source: 0x10,
        target: Some(4500),
    };
    let on_virtual = matches!(demo, Some(DemoAquaero::VirtualSource));
    targets[1] = Target {
        source: if on_virtual { 0x18 } else { 0x11 },
        target: Some(if on_virtual { 800 } else { 3500 }),
    };
    let mut two_point = [0xffff; 16];
    two_point[0] = 0x0a;
    let mut aquabus = [Control::None; 8];
    aquabus[2] = Control::Curve {
        number: 2,
        source: 0,
        start: Some(1850),
    };
    aquabus[3] = Control::Pid {
        number: 1,
        source: targets[0].source,
        target: targets[0].target,
    };
    aquabus[4] = pair.control;
    let mut controllers = Controllers {
        aquabus: Some(aquabus),
        aquabus_fans: Some(std::array::from_fn(|slot| BusFan {
            mode: if (2..=4).contains(&slot) { 2 } else { 0 },
            min_power: if (2..=4).contains(&slot) { 2000 } else { 3500 },
            max_power: 10000,
        })),
        curves: std::array::from_fn(|index| {
            let source = [0x0a, 0, 0x18, if on_virtual { 0x18 } else { 0 }][index];
            let low: i16 = [2000, 1500, -1000, if on_virtual { 0 } else { 1500 }][index];
            let first = if index == 3 { 500 } else { 0 };
            let levels = [
                first, 1000, 1450, 1900, 2400, 3100, 3900, 4800, 5800, 6900, 8000, 9000, 9500,
                9800, 10000, 10000,
            ];
            Curve {
                source,
                start: Some(low + if index == 3 { 150 } else { 350 }),
                points: std::array::from_fn(|i| Point {
                    temperature: Some(low + i as i16 * 200),
                    power: if index == 1 || index == 3 {
                        levels[i]
                    } else {
                        1000 + 600 * i as u16
                    },
                }),
            }
        }),
        targets,
        two_point,
        presets: std::array::from_fn(|i| ((i % 10) as u16 + 1) * 1000),
        software: [Software {
            state: 1,
            fallback: Some(5000),
            timeout: 300,
        }; 8],
        software_users: Some(aquaero_software::users(aquabus[3])),
    };
    let preset = Control::Preset {
        number: 13,
        hundredths: controllers.presets[12],
    };
    let pid = Control::Pid {
        number: 2,
        source: targets[1].source,
        target: targets[1].target,
    };
    if !on_virtual && let Some(users) = controllers.software_users.as_mut() {
        users[1] = SoftwareUsers {
            controllers: vec![pid],
            slots: if matches!(demo, Some(DemoAquaero::SharedTarget)) {
                vec![2, 4]
            } else {
                vec![2]
            },
            ..SoftwareUsers::default()
        };
    }
    let curve = Control::Curve {
        number: 4,
        source: controllers.curves[3].source,
        start: controllers.curves[3].start,
    };
    aquaero_setup(
        AQUAERO_STATUS,
        [
            Output {
                mode: Mode::Power,
                flags: FLAG_HOLD_MINIMUM_POWER | FLAG_START_BOOST,
                min_power: 2000,
                control: if matches!(demo, Some(DemoAquaero::SharedPreset)) {
                    preset
                } else {
                    curve
                },
                ..pair
            },
            Output {
                mode: Mode::Power,
                flags: 0,
                min_rpm: 600,
                max_rpm: 1850,
                control: pid,
                ..pair
            },
            pair,
            Output {
                control: match demo {
                    Some(DemoAquaero::SharedTarget) => pid,
                    Some(DemoAquaero::SharedCurve) => curve,
                    _ => preset,
                },
                ..pair
            },
        ],
        controllers,
        true,
    )
}

fn aquaero_5_settings() -> AquaeroSettings {
    use coldplate_ipc::aquaero::{
        BusFan, Control, Controllers, Curve, Mode, Output, Point, Software, Target,
    };
    use coldplate_proto::aquaero::FLAG_START_BOOST;

    let mut targets = [Target {
        source: 0xffff,
        target: Some(3500),
    }; 8];
    targets[0] = Target {
        source: 1,
        target: Some(3200),
    };
    let mut two_point = [0xffff; 16];
    two_point[0] = 0;
    let levels = [
        2500, 3200, 4000, 4000, 4000, 4600, 5200, 5800, 6400, 7000, 7600, 8200, 8800, 9400, 9800,
        10000,
    ];
    let controllers = Controllers {
        aquabus: Some([Control::None; 8]),
        aquabus_fans: Some(
            [BusFan {
                mode: 0,
                min_power: 3500,
                max_power: 10000,
            }; 8],
        ),
        curves: std::array::from_fn(|index| {
            let low = 2000 + index as i16 * 200;
            Curve {
                source: [0, 1, 0xffff, 0xffff][index],
                start: Some(low + 100),
                points: std::array::from_fn(|i| Point {
                    temperature: Some(low + i as i16 * 200),
                    power: levels[i],
                }),
            }
        }),
        targets,
        two_point,
        presets: std::array::from_fn(|i| 8000 - (i % 8) as u16 * 1000),
        software: std::array::from_fn(|i| Software {
            state: 1,
            fallback: (i == 0).then_some(AQUAERO_5_FALLBACK),
            timeout: 90,
        }),
        software_users: Some(Default::default()),
    };
    let fan = Output {
        mode: Mode::Power,
        flags: FLAG_START_BOOST,
        min_rpm: 450,
        max_rpm: 1800,
        min_power: 0,
        max_power: 10000,
        boost_power: 10000,
        boost_seconds: 3,
        fuse_ma: 1000,
        control: Control::Curve {
            number: 1,
            source: controllers.curves[0].source,
            start: controllers.curves[0].start,
        },
    };
    aquaero_setup(
        AQUAERO_5_STATUS,
        [
            fan,
            Output {
                control: Control::Preset {
                    number: 1,
                    hundredths: controllers.presets[0],
                },
                ..fan
            },
            Output {
                control: Control::Pid {
                    number: 1,
                    source: targets[0].source,
                    target: targets[0].target,
                },
                ..fan
            },
            Output {
                mode: Mode::Pwm,
                control: Control::TwoPoint {
                    number: 1,
                    source: two_point[0],
                },
                ..fan
            },
        ],
        controllers,
        false,
    )
}

fn aquaero_setup(
    status: ReportStatus,
    outputs: [coldplate_ipc::aquaero::Output; 4],
    controllers: coldplate_ipc::aquaero::Controllers,
    writable: bool,
) -> AquaeroSettings {
    AquaeroSettings {
        status: status.into(),
        outputs,
        controllers: Some(Box::new(controllers)),
        writable,
        previous: None,
        previous_assignment: None,
        previous_shared_assignment: None,
        previous_preset: None,
        previous_shared_preset: None,
        previous_target: None,
        previous_shared_target: None,
        previous_point: None,
        previous_point_temperature: None,
        previous_shared_point: None,
        previous_shared_point_temperature: None,
        temperatures: None,
        sources: None,
        previous_controller: None,
        previous_software: None,
        previous_start: None,
        previous_source: None,
        virtual_sources: None,
        revision: None,
    }
}

fn aquaero_layout(status: ReportStatus, bus: bool, fed: &aquaero_feed::Fed) -> Vec<Slot> {
    let mut readings = aquaero_readings(status, 0.0, &mut Noise(1));
    fed.list(
        usize::from(status == AQUAERO_5_STATUS),
        &mut readings.software_sensors,
    );
    if bus {
        readings.fans[4..8].fill(Some(FanReading {
            rpm: 0,
            power_centipercent: 0,
            voltage_centivolts: 0,
            current_milliamps: 0,
            power_centiwatts: 0,
        }));
    }
    aquaero::present(&readings)
}

fn aquaero_values(report: &Readings, bus: bool, fed: &aquaero_feed::Fed) -> Vec<Option<i64>> {
    let status = report.status;
    let readings = Readings::from_report(&report.to_report(status.firmware, status.hardware))
        .expect("the made-up aquaero report reads back");
    aquaero_layout(status, bus, fed)
        .into_iter()
        .map(|slot| aquaero::hundredths(&readings, slot))
        .collect()
}

fn aquaero_state(on: bool, demo: Option<DemoAquaero>) -> State {
    if !on {
        return State::Off;
    }
    match demo {
        None
        | Some(
            DemoAquaero::Pair
            | DemoAquaero::SharedPreset
            | DemoAquaero::SharedTarget
            | DemoAquaero::SharedCurve
            | DemoAquaero::VirtualSource,
        ) => State::Reading,
        Some(DemoAquaero::OldFirmware) => {
            let mut report =
                aquaero_readings(AQUAERO_STATUS, 0.0, &mut Noise(1)).to_report(1036, 6000);
            report.truncate(709);
            report[0x05..0x07].copy_from_slice(&1013u16.to_be_bytes());
            match Readings::from_report(&report) {
                Ok(_) => State::Reading,
                Err(error) => State::Failed(error.to_string()),
            }
        }
        Some(DemoAquaero::NoInterface) => State::NoInterface,
        Some(DemoAquaero::Silent) => State::Silent,
    }
}

fn quadro_serial(index: u8) -> String {
    format!("00000-{:05}", index + 4)
}

const LINUX_DEVICES: [(u16, &str, &str); 10] = [
    (
        coldplate_proto::leakshield::USB_PRODUCT_ID,
        "00000-00002",
        "hwmon/leakshield@demo",
    ),
    (
        coldplate_proto::d5next::USB_PRODUCT_ID,
        "00000-00010",
        "hwmon/d5next@demo",
    ),
    (
        coldplate_proto::highflow::USB_PRODUCT_ID,
        "00000-00011",
        "hwmon/highflownext@usb-0C70:F012-snb4d83f28",
    ),
    (
        coldplate_proto::farbwerk360::USB_PRODUCT_ID,
        "00000-00012",
        "hwmon/farbwerk360@usb-0C70:F010-snb7d843e1",
    ),
    (
        coldplate_proto::aquastream::USB_PRODUCT_ID,
        "00000-00013",
        "hwmon/aquastreamultimate@demo",
    ),
    (
        coldplate_proto::aquastream_xt::USB_PRODUCT_ID,
        "00014",
        "hwmon/aquastreamxt@demo",
    ),
    (
        coldplate_proto::poweradjust3::USB_PRODUCT_ID,
        "00015",
        "hwmon/poweradjust3@demo",
    ),
    (
        coldplate_proto::highflow_usb::USB_PRODUCT_ID,
        "00016",
        "hwmon/highflow@usb-0C70:F003-sn4660b99c",
    ),
    (
        coldplate_proto::highflow_usb::USB_PRODUCT_ID,
        "",
        "hwmon/highflow@usb-0C70:F003-port1-7",
    ),
    (
        coldplate_proto::farbwerk_usb::USB_PRODUCT_ID,
        "00000-00017",
        "hwmon/farbwerk@demo",
    ),
];

const AMPINEL_SERIAL: &str = "00000-00018";

fn demo_ampinel() -> coldplate_proto::ampinel::Status {
    coldplate_proto::ampinel::Status {
        serial: (0, 18),
        deciwatts: 3486,
        centiamperes: 2905,
        millivolts: 12000,
        hotspot_centidegrees: Some(4125),
        channel_milliamperes: [4930, 4650, 5090, 5010, 4410, 4960],
    }
}

fn demo_farbwerk_usb() -> coldplate_proto::farbwerk_usb::Status {
    coldplate_proto::farbwerk_usb::Status {
        serial: (0, 17),
        firmware: 1009,
        temperatures_centidegrees: [Some(2480), Some(3165), Some(2810), None],
        rgb_decipercent: [
            [Some(1000), Some(653), Some(0)],
            [Some(90), Some(815), Some(720)],
            [Some(430), Some(240), Some(975)],
            [Some(0); 3],
        ],
    }
}

fn demo_flow_meter() -> coldplate_proto::highflow_usb::Status {
    coldplate_proto::highflow_usb::Status {
        firmware: 1012,
        external_centidegrees: Some(2490),
        internal_centidegrees: Some(2865),
        flow_decilitres_per_hour: Some(1245),
    }
}

fn demo_aquaero4_report() -> [u8; coldplate_proto::aquaero4::STATUS_REPORT_LEN] {
    let mut report = coldplate_proto::aquaero4::made_up(19);
    report[0x08F..0x091].copy_from_slice(&509u16.to_be_bytes());
    if std::env::var("COLDPLATE_DEMO_AQUAERO4").as_deref() == Ok("second-flow") {
        report[0x021..0x02C].copy_from_slice(b"Second loop");
        report[0x02C..0x037].copy_from_slice(b"First meter");
        report[0x08D..0x08F].copy_from_slice(&550u16.to_be_bytes());
        report[0x0C9] = 254;
        report[0x0D3] = 2;
    }
    report[0x179] = 0x29;
    report[0x183] = 37;
    report[0x195..0x197].copy_from_slice(&400u16.to_be_bytes());
    report[0x197..0x199].copy_from_slice(&120u16.to_be_bytes());
    report[0x199..0x19D].copy_from_slice(&48u32.to_be_bytes());
    report[0x0B3] = 0x10;
    report[0x0B4] = 0x02;
    report[0x1B6..0x1B8].copy_from_slice(&287u16.to_be_bytes());
    report[0x1B8..0x1BA].copy_from_slice(&481u16.to_be_bytes());
    match std::env::var("COLDPLATE_DEMO_AQUAERO4").as_deref() {
        Ok("heat-second") => {
            report[0x021..0x02C].copy_from_slice(b"Second loop");
            report[0x08D..0x08F].copy_from_slice(&550u16.to_be_bytes());
            report[0x0B5] = 2;
            report[0x0D3] = 2;
        }
        Ok("heat-missing") => {
            report[0x0B3] = 0x16;
            report[0x0B4] = 0x04;
        }
        _ => {}
    }
    aquaero4_controllers::fill(&mut report);
    aquaero4_alarms::fill(&mut report);
    aquaero4_timer::fill(&mut report);
    report
}

fn demo_poweradjust3() -> coldplate_proto::poweradjust3::Status {
    coldplate_proto::poweradjust3::Status {
        firmware: 1010,
        controller_centidegrees: Some(3940),
        external_centidegrees: Some(2510),
        fan_rpm: 1320,
        fan_centivolts: 1190,
        fan_milliamps: 125,
        flow_centilitres_per_hour: 12856,
        output_raw: 0xFF,
    }
}

fn demo_aquastream_xt() -> coldplate_proto::aquastream_xt::Status {
    coldplate_proto::aquastream_xt::Status {
        firmware: 1017,
        coolant_centidegrees: Some(2300),
        external_centidegrees: Some(1875),
        controller_centidegrees: Some(3852),
        pump_rpm: Some(3846),
        pump_max_rpm: Some(6000),
        pump_millivolts: 12066,
        pump_milliamps: Some(499),
        fan_rpm: Some(0),
        fan_millivolts: 0,
        fan_output_hundredths: 0,
    }
}

fn demo_aquastream() -> coldplate_proto::aquastream::Status {
    use coldplate_proto::aquastream::{ChannelStatus, Status};
    Status {
        serial: (0, 13),
        firmware: 1011,
        coolant_centidegrees: Some(2999),
        external_centidegrees: Some(2310),
        flow_decilitres_per_hour: Some(1045),
        pressure_millibar: 306,
        pump: ChannelStatus {
            rpm: 4795,
            voltage_centivolts: 1223,
            current_milliamps: 683,
            power_centiwatts: 835,
        },
        fan: ChannelStatus {
            rpm: 950,
            voltage_centivolts: 1127,
            current_milliamps: 120,
            power_centiwatts: 135,
        },
        fan_torque_raw: 342,
        fan_output_raw: 4128,
    }
}

fn demo_shield() -> coldplate_proto::leakshield::Status {
    coldplate_proto::leakshield::Status {
        serial: (0, 2),
        firmware: 1018,
        raw_pressure_centimillibar: [33872, 33869],
        pressure_average_decimillibar: 3387,
        air_correction_decimillibar: -112,
        pressure_decimillibar: 3275,
        pressure_min_decimillibar: 2500,
        pressure_target_decimillibar: 3400,
        pressure_max_decimillibar: 4000,
        pressure_change_decimillibar_per_minute: -8,
        volume_change_millilitres_per_hour: 2,
        daily_pump_seconds: 95,
        pump_rpm: Some(2480),
        flow_decilitres_per_hour: Some(1265),
        reservoir_filled_millilitres: 309,
        reservoir_volume_millilitres: 470,
        fill_centipercent: Some(6574),
    }
}

fn linux_readings() -> impl Iterator<Item = (usize, &'static str, &'static str, Unit, Option<i64>)>
{
    [
        (
            0,
            "pressure1",
            tr_later("Pressure"),
            Unit::Millibar,
            Some(32750),
        ),
        (
            0,
            "volume4",
            tr_later("Reservoir Volume"),
            Unit::Number,
            Some(47000),
        ),
        (
            0,
            "filled5",
            tr_later("Reservoir Filled"),
            Unit::Number,
            Some(30900),
        ),
        (
            0,
            "temp1",
            tr_later("Temperature 1"),
            Unit::Celsius,
            Some(2840),
        ),
        (
            0,
            "temp2",
            tr_later("Temperature 2"),
            Unit::Celsius,
            Some(2910),
        ),
        (
            1,
            "temp1",
            tr_later("Coolant Temperature"),
            Unit::Celsius,
            Some(2820),
        ),
        (1, "fan1", tr_later("Pump Speed"), Unit::Rpm, Some(284000)),
        (1, "fan2", tr_later("Fan Speed"), Unit::Rpm, Some(112000)),
        (1, "power1", tr_later("Pump Power"), Unit::Watt, Some(714)),
        (1, "in0", tr_later("Pump Voltage"), Unit::Volt, Some(1202)),
        (1, "curr1", tr_later("Pump Current"), Unit::Ampere, Some(59)),
        (
            2,
            "flow1",
            tr_later("Flow"),
            Unit::LitrePerHour,
            Some(12450),
        ),
        (
            2,
            "quality2",
            tr_later("Water Quality"),
            Unit::Percent,
            Some(8549),
        ),
        (
            2,
            "conductivity3",
            tr_later("Conductivity"),
            Unit::Rational,
            Some(3490),
        ),
        (
            2,
            "temp1",
            tr_later("Coolant Temperature"),
            Unit::Celsius,
            Some(2820),
        ),
        (
            2,
            "temp2",
            tr_later("External Temperature"),
            Unit::Celsius,
            None,
        ),
        (
            3,
            "temp1",
            tr_later("Temperature 1"),
            Unit::Celsius,
            Some(2680),
        ),
        (
            3,
            "temp2",
            tr_later("Temperature 2"),
            Unit::Celsius,
            Some(3130),
        ),
        (3, "temp3", tr_later("Temperature 3"), Unit::Celsius, None),
        (3, "temp4", tr_later("Temperature 4"), Unit::Celsius, None),
        (
            4,
            "temp1",
            tr_later("Coolant Temperature"),
            Unit::Celsius,
            Some(2999),
        ),
        (
            4,
            "temp2",
            tr_later("External Temperature"),
            Unit::Celsius,
            Some(2310),
        ),
        (4, "fan1", tr_later("Fan Speed"), Unit::Rpm, Some(95000)),
        (4, "fan2", tr_later("Pump Speed"), Unit::Rpm, Some(479500)),
        (
            4,
            "pressure3",
            tr_later("Pressure"),
            Unit::Millibar,
            Some(30600),
        ),
        (
            4,
            "flow4",
            tr_later("Flow"),
            Unit::LitrePerHour,
            Some(10450),
        ),
        (
            5,
            "temp1",
            tr_later("Fan controller temperature"),
            Unit::Celsius,
            Some(3852),
        ),
        (
            5,
            "temp2",
            tr_later("External Temperature"),
            Unit::Celsius,
            Some(1875),
        ),
        (
            5,
            "temp3",
            tr_later("Coolant Temperature"),
            Unit::Celsius,
            Some(2300),
        ),
        (5, "fan1", tr_later("Pump Speed"), Unit::Rpm, Some(384600)),
        (5, "fan2", tr_later("Fan Speed"), Unit::Rpm, Some(0)),
        (5, "in0", tr_later("Pump voltage"), Unit::Volt, Some(1207)),
        (5, "in1", tr_later("Fan voltage"), Unit::Volt, Some(0)),
        (
            5,
            "curr1",
            tr_later("Estimated pump current"),
            Unit::Milliampere,
            Some(49900),
        ),
        (
            6,
            "temp1",
            tr_later("Fan controller temperature"),
            Unit::Celsius,
            Some(3940),
        ),
        (
            6,
            "temp2",
            tr_later("External temperature"),
            Unit::Celsius,
            Some(2510),
        ),
        (6, "fan1", tr_later("Fan speed"), Unit::Rpm, Some(132000)),
        (6, "in0", tr_later("Fan voltage"), Unit::Volt, Some(1190)),
        (6, "curr1", tr_later("Fan current"), Unit::Ampere, Some(13)),
        (
            6,
            "flow2",
            tr_later("Flow"),
            Unit::LitrePerHour,
            Some(12860),
        ),
        (
            7,
            "flow1",
            tr_later("Flow"),
            Unit::LitrePerHour,
            Some(12450),
        ),
        (
            7,
            "temp1",
            tr_later("External temperature"),
            Unit::Celsius,
            Some(2490),
        ),
        (
            7,
            "temp2",
            tr_later("Internal temperature"),
            Unit::Celsius,
            Some(2865),
        ),
        (8, "flow1", tr_later("Flow"), Unit::LitrePerHour, Some(3860)),
        (
            8,
            "temp1",
            tr_later("External temperature"),
            Unit::Celsius,
            None,
        ),
        (
            8,
            "temp2",
            tr_later("Internal temperature"),
            Unit::Celsius,
            Some(2770),
        ),
        (
            9,
            "temp1",
            tr_later("Temperature 1"),
            Unit::Celsius,
            Some(2480),
        ),
        (
            9,
            "temp2",
            tr_later("Temperature 2"),
            Unit::Celsius,
            Some(3165),
        ),
        (
            9,
            "temp3",
            tr_later("Temperature 3"),
            Unit::Celsius,
            Some(2810),
        ),
        (9, "temp4", tr_later("Temperature 4"), Unit::Celsius, None),
    ]
    .into_iter()
}

fn host_sensors(
    clock: &[HostSensor],
    controllers: Controllers,
    monitor: coldplate_ipc::Monitor,
    followed: Option<&str>,
    fed: &aquaero_feed::Fed,
    aquaero4: &coldplate_proto::aquaero4::Status,
    units: &[controller::Units],
) -> Vec<HostSensorInfo> {
    let boards = monitor.boards;
    let mut usb = Vec::new();
    if boards {
        use coldplate_proto as proto;
        use usb_readings::sensors;

        usb.extend(sensors::<proto::leakshield::Status>(LINUX_DEVICES[0].1));
        usb.extend(sensors::<proto::d5next::Status>(LINUX_DEVICES[1].1));
        usb.extend(sensors::<proto::aquastream::Status>(LINUX_DEVICES[4].1));
        usb.extend(sensors::<proto::aquastream_xt::Status>(LINUX_DEVICES[5].1));
        usb.extend(sensors::<proto::poweradjust3::Status>(LINUX_DEVICES[6].1));
        usb.extend(sensors::<proto::highflow_usb::Status>(LINUX_DEVICES[7].1));
        usb.extend(sensors::<proto::farbwerk_usb::Status>(LINUX_DEVICES[9].1));
        usb.extend(sensors::<proto::highflow::Status>(LINUX_DEVICES[2].1));
        usb.extend(sensors::<proto::farbwerk360::Status>(LINUX_DEVICES[3].1));
        usb.extend(sensors::<proto::ampinel::Status>(AMPINEL_SERIAL));
        usb.extend(coldplate_engine::aquaero4::sensors(aquaero4));
    }
    let quadros = if monitor.quadro {
        controllers.quadros
    } else {
        0
    };
    let aquaero = if aquaero_state(monitor.aquaero, controllers.aquaero) == State::Reading {
        aquaero_layout(AQUAERO_STATUS, quadros > 0, fed)
    } else {
        Vec::new()
    };
    let second = if monitor.aquaero && controllers.pair() {
        aquaero_layout(AQUAERO_5_STATUS, false, fed)
    } else {
        Vec::new()
    };
    [
        ("demo/cpu", "CPU", Unit::Celsius),
        ("demo/gpu", "Graphics card", Unit::Celsius),
        ("demo/disk", "Disk", Unit::Celsius),
    ]
    .into_iter()
    .map(|(id, name, unit)| HostSensorInfo {
        id: id.into(),
        name: name.into(),
        unit,
        folder: Vec::new(),
    })
    .chain([HostSensorInfo {
        id: "demo/disk-free".into(),
        // i18n: a sensor of the computer: what is free on a drive, in gibibytes
        name: tr("Free Space"),
        unit: Unit::Gigabyte,
        folder: vec![tr("Drives"), "NVMe SSD".into()],
    }])
    .chain(
        follow::shared(followed, &aquaero, &second)
            .iter()
            .copied()
            .map(aquaero::info),
    )
    .chain(aquaero::usb_sensors(
        AQUAERO_SERIAL,
        aquaero.iter().copied(),
    ))
    .chain(aquaero::usb_sensors(
        AQUAERO_5_SERIAL,
        second.iter().copied(),
    ))
    .chain((0..quadros).flat_map(|index| {
        let units = units.get(usize::from(index)).copied();
        quadro::sensors_in(&quadro_serial(index), units.unwrap_or(controller::UNITS))
    }))
    .chain(
        linux_readings()
            .filter(|_| boards)
            .map(|(index, slot, name, unit, _)| {
                let (product, _, chip) = LINUX_DEVICES[index];
                HostSensorInfo {
                    id: format!("{chip}/{slot}"),
                    name: tr(name),
                    unit,
                    folder: vec![
                        tr("Mainboard"),
                        match coldplate_engine::host::chip_code(chip) {
                            Some((_, code)) => format!(
                                "{} {code}",
                                coldplate_proto::devices::shown_name(product, "")
                            ),
                            None => coldplate_proto::devices::shown_name(product, ""),
                        },
                    ],
                }
            }),
    )
    .chain(usb)
    .chain(host_sensor_infos(clock))
    .collect()
}

fn speed_slots(sensors: &[HostSensorInfo]) -> Vec<(usize, String)> {
    sensors
        .iter()
        .enumerate()
        .filter(|(_, sensor)| {
            sensor.unit == Unit::Rpm
                && !sensor.id.ends_with("/max-speed")
                && !sensor.id.starts_with("leakshield/")
                && !sensor.id.starts_with("aquaero/")
        })
        .map(|(index, sensor)| (index, sensor.id.clone()))
        .collect()
}

const REPLACEMENT: &str = "10000-00002";
const FIRST_OCTO: &str = "10000-00001";

fn other_devices(
    aquaero: &State,
    controllers: Controllers,
    monitor: coldplate_ipc::Monitor,
    aquaero4: &coldplate_proto::aquaero4::Status,
) -> Vec<SeenDevice> {
    use coldplate_proto::devices;
    const DEMO_MULTISWITCH_ID: u16 = 0xffff;
    let seen = |product: u16, serial: &str, reading: String| SeenDevice {
        usb_port: String::new(),
        feed_problem: String::new(),
        software_sent: Vec::new(),
        aquaero: None,
        aquaero_monitor: None,
        aquaero_read_only: false,
        aquaero_source: String::new(),
        quadro_target: None,
        leak_feed: None,
        aquaero4: None,
        product,
        name: if product == coldplate_proto::highflow_usb::USB_PRODUCT_ID {
            if serial.is_empty() {
                "MPS"
            } else {
                "high flow USB"
            }
            .to_owned()
        } else {
            coldplate_proto::devices::shown_name(product, "")
        },
        kind: if product == coldplate_proto::highflow_usb::USB_PRODUCT_ID && serial.is_empty() {
            tr("USB device")
        } else {
            coldplate_proto::devices::lookup(product)
                .map_or_else(String::new, |known| tr(known.kind))
        },
        serial: serial.into(),
        supported: false,
        kernel_driver: true,
        hwmon: None,
        unreachable: false,
        reading,
    };
    let linux = |(product, serial, chip): (u16, &str, &str)| SeenDevice {
        hwmon: Some(coldplate_ipc::LinuxSensors {
            port: if serial.is_empty() {
                "1-7".into()
            } else {
                String::new()
            },
            usb_problem: if serial.is_empty() {
                tr(
                    "Coldplate needs a USB name that identifies a high flow USB or mps flow meter. The product ID alone cannot identify the sensor.",
                )
            } else {
                String::new()
            },
            chip: if monitor.boards {
                chip.into()
            } else {
                String::new()
            },
        }),
        ..seen(product, serial, String::new())
    };
    let product = coldplate_proto::aquaero::USB_PRODUCT_ID;
    let mut primary = seen(product, AQUAERO_SERIAL, aquaero.text());
    if *aquaero == State::Reading {
        primary.aquaero = Some(AQUAERO_STATUS.into());
        primary.aquaero_source = Source::aquaero_usb(AQUAERO_SERIAL, "aquaero").prefix;
    }
    let mut devices = vec![linux(LINUX_DEVICES[0]), primary];
    if controllers.pair() {
        let state = if monitor.aquaero {
            State::Monitor
        } else {
            State::Off
        };
        let mut second = seen(product, AQUAERO_5_SERIAL, state.text());
        second.aquaero_monitor = monitor.aquaero.then(|| AQUAERO_5_STATUS.into());
        second.aquaero_read_only = monitor.aquaero;
        devices.push(second);
    }
    for index in 0..controllers.quadros {
        devices.push(seen(
            coldplate_proto::quadro::USB_PRODUCT_ID,
            &quadro_serial(index),
            if monitor.quadro {
                String::new()
            } else {
                quadro::off()
            },
        ));
    }
    devices.extend(LINUX_DEVICES.into_iter().skip(1).map(linux));
    for (product, name, port) in [
        (devices::AQUAERO_4, "aqua computer", "2-1"),
        (devices::AQUADUCT_II_III, "aquaduct", "2-2"),
        (devices::AQUADUCT_IV_V, "aquaduct 360 XT mark IV", "2-3"),
        (devices::TUBEMETER, "aqua computer tubemeter 1.10", "2-4"),
        (DEMO_MULTISWITCH_ID, "multiswitch 1.41", "2-5"),
    ] {
        devices.extend(SeenDevice::legacy(product, name, port));
    }
    if let Some(seen) = devices.iter_mut().find(|d| d.product == devices::AQUAERO_4) {
        coldplate_engine::aquaero4::describe(
            seen,
            aquaero4,
            monitor.boards,
            aquaero4_timer::COMPUTER,
        );
    }
    devices.push(SeenDevice {
        kernel_driver: false,
        hwmon: Some(coldplate_ipc::LinuxSensors {
            port: String::new(),
            chip: String::new(),
            usb_problem: String::new(),
        }),
        ..seen(
            coldplate_proto::ampinel::USB_PRODUCT_ID,
            AMPINEL_SERIAL,
            String::new(),
        )
    });
    if controllers.separate {
        return vec![SeenDevice {
            supported: true,
            ..seen(
                coldplate_proto::octo::USB_PRODUCT_ID,
                REPLACEMENT,
                String::new(),
            )
        }];
    }
    let octos: &[&str] = if controllers.second_octo {
        &[FIRST_OCTO, REPLACEMENT]
    } else if controllers.octo_replacement {
        &[REPLACEMENT]
    } else {
        &[]
    };
    for serial in octos {
        devices.push(SeenDevice {
            supported: true,
            ..seen(coldplate_proto::octo::USB_PRODUCT_ID, serial, String::new())
        });
    }
    devices
}

const FACTORY_LED_RECORDS: [&str; CONTROLLERS_PER_STRIP] = [
    "00000f030000ffff0f19000003e80164000003e801ff0032006400000000000000000000000000000000000000000000ffff0000ffff0000ffff0000ffff0000ffff0000ffff",
    "000f0f080000ffff0f19000003e80164000003e801ff0019002800140000000000000000000000000000000000000000000f03e7ffff00feffff0000ffff0000ffff0000ffff",
    "001e0f0b0000ffff0f19000003e80164000003e801ff001e0028000100060050000000000000000000000000000002ff02ff01fbffff0525ffff00c5ffff03f5ffff05f3ffff",
    "002d0f130000ffff0f19000003e80164000003e801ff0019000a0005000500190000000000000000000000000000000000ff0200ff780000ffff0000ffff0000ffff0000ffff",
    "003c0f040006ffff0f19000003e80164000003e801ff0028000500000000000000000000000000000000000000000000000f0000ffff01fdffff03ffffff00faffff01ce10ff",
    "004b0f0f0000ffff0f19000003e80164000003e801ff00280004001e001e0000000000000000000000000000000000000000007800780000ffff0000ffff0000ffff0000ffff",
];

pub fn factory_led_record(controller: LedController) -> LedRecord {
    let record = FACTORY_LED_RECORDS[controller.index() % CONTROLLERS_PER_STRIP];
    let bytes: Vec<u8> = (0..record.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&record[at..at + 2], 16).expect("hexadecimal"))
        .collect();
    let mut record = LedRecord::parse(&bytes).expect("a whole record");
    record.strip = strip_of(controller) as u8;
    record
}

fn hardware() -> Hardware {
    let mut report = vec![0u8; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&coldplate_proto::octo::STRUCTURE_VERSION.to_be_bytes());
    seal_report(&mut report);
    let mut settings = Settings::from_report(&report).expect("a sealed report is valid");
    let mut set = |setting: Setting, value: i32| {
        settings
            .set(setting, value)
            .expect("sample values are in range");
    };
    for (field, value) in Setting::demo_defaults() {
        set(field, value);
    }
    let leader = Fan::from_number(3).expect("the OCTO has a fan 3");
    for fan in Fan::all() {
        let mode = match fan.number() {
            3 | 7 => FanMode::Curve,
            8 => FanMode::PowerPreset,
            _ => FanMode::Follows(leader),
        };
        set(Setting::Mode(fan), i32::from(mode));
        set(Setting::Source(fan), 0);
        for point in CurvePoint::all() {
            let along = point.index() as f32 / 15.0;
            set(
                Setting::CurveTemperature(fan, point),
                1000 + 233 * point.index() as i32,
            );
            set(
                Setting::CurvePower(fan, point),
                (300.0 + 8700.0 * along.powf(2.2)) as i32,
            );
        }
    }
    set(
        Setting::ChartMaximumSpeed(Fan::new(6).expect("fan 7 exists")),
        3000,
    );
    for sensor in TemperatureSensor::all() {
        set(Setting::TemperatureAlarmLimit(sensor), 5000);
    }
    set(Setting::FlowAlarmLimit, 350);
    set(Setting::SignalOutput, 1);
    set(Setting::ActiveProfile, 1);
    set(Setting::LedBrightness, 255);
    for controller in LedController::all() {
        for (field, value) in factory_led_record(controller).fields() {
            set(Setting::Led(controller, field), value);
        }
    }

    let mut report = vec![0u8; NAMES_REPORT_LEN];
    report[0] = NAMES_REPORT_ID;
    seal_report(&mut report);
    let mut names = Names::from_report(&report).expect("a sealed report is valid");
    let mut name = |slot: NameSlot, text: String| {
        names.set(slot, &text).expect("sample names fit");
    };
    for fan in Fan::all() {
        let text = if fan.number() == 7 {
            "Pump".to_string()
        } else {
            format!("Fan {}", fan.number())
        };
        name(NameSlot::Fan(fan), text);
    }
    for sensor in TemperatureSensor::all() {
        let text = if sensor.number() == 1 {
            "Water Temperature".to_string()
        } else {
            format!("Sensor {}", sensor.number())
        };
        name(NameSlot::TemperatureSensor(sensor), text);
    }
    name(NameSlot::Flow, "Flow".to_string());
    for sensor in SoftwareSensor::all() {
        name(
            NameSlot::SoftwareSensor(sensor),
            format!("Soft. Sensor {}", sensor.number()),
        );
    }
    Hardware {
        settings,
        names,
        fed: SoftwareSensors::default(),
        overrides: [Override::NONE; Fan::COUNT],
        strip_scales: [1000; STRIP_COUNT],
        last: None,
    }
}

fn graph_of(first: Kind, second: Kind, joint: Kind) -> Graph {
    let mut joint = Block::new(4, joint, 330.0, 110.0);
    joint.set_input(0, Input::From { from: 2 });
    joint.set_input(1, Input::From { from: 3 });
    let mut out = Block::new(1, Kind::Out, 600.0, 110.0);
    out.set_input(0, Input::From { from: 4 });
    Graph {
        blocks: vec![
            out,
            Block::new(2, first, 60.0, 50.0),
            Block::new(3, second, 60.0, 190.0),
            joint,
        ],
    }
}

fn accounts() -> Accounts {
    Accounts {
        mail: vec![MailAccount {
            name: "Home mail".into(),
            server: "smtp.example.org".into(),
            port: coldplate_ipc::play::MAIL_PORT,
            user: "me@example.org".into(),
            from: "me@example.org".into(),
            sender_name: "Coldplate".into(),
            ..MailAccount::default()
        }],
        web_password: String::new(),
        home_assistant: std::collections::BTreeMap::new(),
        mqtt: vec![MqttAccount {
            name: "Home broker".into(),
            server: "broker.local".into(),
            port: coldplate_ipc::play::MQTT_PORT,
            ..MqttAccount::default()
        }],
    }
}

fn automation() -> Automation {
    let source = |value: &str| Kind::source(value.to_string());
    Automation {
        inputs: vec![InputValue {
            id: "boost".into(),
            name: "Fan boost".into(),
            active: true,
            unit: Unit::Percent,
            decimals: 0,
            minimum: 0.0,
            maximum: 100.0,
            startup: 25.0,
            restore: false,
            controls: vec![
                InputControl {
                    tray: true,
                    ..InputControl::slider()
                },
                InputControl {
                    id: "button".into(),
                    kind: ControlKind::Button,
                    name: "Step up".into(),
                    press: Press::Loop,
                    value: 25.0,
                    tray: true,
                    icon: "plus".into(),
                },
                InputControl {
                    id: "action".into(),
                    kind: ControlKind::Action,
                    name: "Back to start".into(),
                    press: Press::Reset,
                    value: 0.0,
                    tray: false,
                    icon: "reset".into(),
                },
            ],
            icon: "fan".into(),
        }],
        sensors: vec![VirtualSensor {
            id: "hottest".into(),
            name: "Hottest part".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(
                source("host/demo/cpu"),
                source("host/demo/gpu"),
                Kind::Larger,
            ),
        }],
        actions: vec![OutputAction {
            id: "warm-water".into(),
            name: "Water is warm".into(),
            active: true,
            graph: graph_of(
                source("octo/sensor1"),
                Kind::Constant { value: 45.0 },
                Kind::Greater,
            ),
            action: Action::Notification {
                title: "Coldplate".into(),
                text: "The water is warmer than 45 °C.".into(),
                seconds: coldplate_ipc::play::DISPLAY_SECONDS,
                sound: String::new(),
                data: Vec::new(),
            },
            message: String::new(),
            category: Category::Warning,
            delay: 5,
            limit: 60,
            repeat: 0,
            log: true,
        }],
        ..Automation::default()
    }
}

impl Device {
    pub fn new(seed: Option<Config>, controllers: Controllers, live: bool) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "coldplate-demo-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let config = seed.map(|seed| Config {
            exports: Vec::new(),
            ..seed
        });
        let mut config = config.unwrap_or_else(|| Config {
            logs: vec![LogSet {
                id: "cooling".into(),
                name: "Cooling".into(),
                values: vec!["octo/sensor1".into(), "octo/fan7/speed".into()],
                ..LogSet::default()
            }],
            play: automation(),
            accounts: accounts(),
            ..Config::default()
        });
        if config.service.web.port == coldplate_ipc::WEB_PORT {
            config.service.web.port = DEMO_PORT;
        }
        let settings = folder.join("config").join("engine.toml");
        if controllers.separate {
            config.service.octo = Some(REPLACEMENT.into());
        }
        if controllers.octo_replacement || controllers.second_octo {
            let mut initial = Config::default();
            initial.service.octo = Some(FIRST_OCTO.into());
            if initial.save(&settings).is_ok() {
                config.service.octo = initial.service.octo;
            } else {
                config.service.octo = None;
            }
        }
        if controllers.second_octo {
            let raised = |output_offset| coldplate_ipc::FanOverride {
                output_offset,
                ..coldplate_ipc::FanOverride::default()
            };
            let mut overrides = vec![coldplate_ipc::FanOverride::default(); 7];
            overrides[0] = raised(5.0);
            overrides[6] = raised(10.0);
            config.play.overrides = overrides;
        }
        let mut hardware = hardware();
        let clock = host::time_sensors();
        let monitor = config.service.monitor;
        let aquaero = aquaero_state(monitor.aquaero, controllers.aquaero);
        let aquaero4 = aquaero4::Unit::new(demo_aquaero4_report(), folder.join("before-write"));
        let sensors = host_sensors(
            &clock,
            controllers,
            monitor,
            config.service.aquaero.as_deref(),
            &Default::default(),
            &aquaero4.status(),
            &[],
        );
        let speed_slots = speed_slots(&sensors);
        let mut session = Session::new(
            config,
            Some(settings),
            Folders::apart(&folder.join("config"), &folder.join("data"), &folder),
            sensors,
            Box::new(Quiet::default()),
        );
        session.set_mark(Some("00000000".into()));
        if controllers.separate {
            session
                .fix_octo(REPLACEMENT.into())
                .expect("the sample OCTO has a valid serial");
        }
        if !controllers.octo_replacement {
            session
                .connected(
                    &mut hardware,
                    DeviceInfo {
                        name: "OCTO".into(),
                        serial: if controllers.separate {
                            REPLACEMENT
                        } else if controllers.second_octo {
                            FIRST_OCTO
                        } else {
                            "00000-00000"
                        }
                        .into(),
                        firmware: 1021,
                        hardware: 1000,
                    },
                )
                .expect("the made-up device answers");
        }
        let mut devices = other_devices(&aquaero, controllers, monitor, &aquaero4.status());
        follow::mark(&mut devices, session.followed_aquaero());
        session.set_seen(devices);
        if aquaero == State::Reading {
            session.stamp_aquaero(AQUAERO_SERIAL);
        }
        if matches!(aquaero, State::NoInterface | State::Failed(_)) {
            session.note(&aquaero.text());
        }
        let mut device = Self {
            session,
            hardware,
            serial: if controllers.octo_replacement || controllers.separate {
                (10000, 2)
            } else if controllers.second_octo {
                (10000, 1)
            } else {
                (0, 0)
            },
            noise: Noise(0x2F6E_2B1D),
            firmware: Firmware::default(),
            water: 33.5,
            cpu: 52.0,
            speeds: [0.0; 8],
            fans: [Spin::default(); 8],
            uptime: 0,
            clock,
            speed_slots,
            aquaero4,
            aquaero_noise: Noise(0x5A17_C0DE),
            aquaero_drift: 0.0,
            aquaero_fed: Default::default(),
            aquaero_setup: aquaero_settings(controllers.aquaero),
            aquaero_5_setup: controllers.pair().then(aquaero_5_settings),
            aquaero_mode: None,
            aquaero_assignment: None,
            aquaero_move: None,
            aquaero_software: None,
            aquaero_start: None,
            aquaero_source: None,
            aquaero_preset: None,
            aquaero_shared_preset: None,
            aquaero_target: None,
            aquaero_shared_target: None,
            aquaero_point: None,
            aquaero_shared_point: None,
            aquaero_temperatures: [None; coldplate_proto::aquaero::SOURCE_COUNT],
            aquaero_read: None,
            controllers,
            quadros: (0..controllers.quadros)
                .map(controller::Quadro::new)
                .collect(),
            farbwerk: farbwerk::Device::new(),
            pump: d5next::demo_pump_settings(),
            pump_read: d5next::Read::default(),
            highflow: highflow::Meter::new(),
            xt: aquastream_xt::Pump::new(),
            leak_feed: Default::default(),
            shield: demo_shield(),
            leak_expiry: [None; 2],
            reversed: false,
            folder,
        };
        let start = now() - HISTORY;
        let made_up = |second: &u64| *second < HISTORY || (live && start + second <= now());
        let deadline = Instant::now() + Duration::from_secs(5);
        for second in (0..).take_while(made_up) {
            device.step(start + second, Vec::new());
            if second % 64 == 63 || second + 1 >= HISTORY {
                while device.session.reads_logs() && Instant::now() < deadline {
                    device.storage_updates();
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
        device
    }

    pub fn snapshot(&mut self) -> Vec<Event> {
        self.session.snapshot()
    }

    fn seen(&self) -> Vec<SeenDevice> {
        let mut devices = other_devices(
            &self.aquaero_state(),
            self.controllers,
            self.session.monitor(),
            &self.aquaero4.status(),
        );
        devices[0].leak_feed = self.leak_feed.state();
        self.aquaero_fed.mark(&mut devices);
        follow::mark(&mut devices, self.session.followed_aquaero());
        if self.reversed {
            let start = if self.controllers.pair() { 3 } else { 2 };
            devices[start..start + self.quadros.len()].reverse();
        }
        devices
    }

    fn reconnect_quadros(&mut self) {
        self.leak_feed = Default::default();
        self.reversed = !self.reversed;
        for device in &mut self.quadros {
            device.restart();
        }
        self.aquaero4.service_restarted();
        self.refresh_hardware(false);
        self.session.set_seen(self.seen());
    }

    pub fn enter_safe_mode(&mut self) {
        let settings = self.session.service_settings().clone().in_safe_mode();
        self.handle(Request::SetService { settings });
    }

    fn aquaero_snapshot(&self) -> AquaeroSettings {
        let mut snapshot = self.aquaero_setup.clone();
        snapshot.previous = self
            .aquaero_mode
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo));
        if let Some((after, undo)) = &self.aquaero_assignment
            && after == &self.aquaero_setup
        {
            match undo {
                Assignment::Single(change) => snapshot.previous_assignment = Some(*change),
                Assignment::Shared(change) => snapshot.previous_shared_assignment = Some(*change),
            }
        }
        snapshot.previous_controller = self.previous_aquaero_move();
        snapshot.previous_software = self.previous_aquaero_software();
        snapshot.previous_start = self.previous_aquaero_start();
        snapshot.previous_source = self.previous_aquaero_source();
        snapshot.previous_preset = self
            .aquaero_preset
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo));
        snapshot.previous_shared_preset = self
            .aquaero_shared_preset
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo));
        snapshot.previous_target = self
            .aquaero_target
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo));
        snapshot.previous_shared_target = self
            .aquaero_shared_target
            .as_ref()
            .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo));
        snapshot.set_previous_point(
            self.aquaero_point
                .as_ref()
                .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo)),
        );
        snapshot.set_previous_shared_point(
            self.aquaero_shared_point
                .as_ref()
                .and_then(|(after, undo)| (after == &self.aquaero_setup).then_some(*undo)),
        );
        snapshot.set_sources(self.aquaero_temperatures);
        snapshot
    }

    fn change_aquaero_point(
        &mut self,
        field: PointField,
        edit: coldplate_ipc::aquaero::PointEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        let undo = match field {
            PointField::Output => settings.apply_point(edit)?,
            PointField::Temperature => settings.apply_point_temperature(edit)?,
        };
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        self.aquaero_setup = settings;
        self.aquaero_point = Some((self.aquaero_setup.clone(), (field, undo)));
        self.aquaero_shared_point = None;
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_shared_point(
        &mut self,
        field: PointField,
        edit: SharedPointEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        let undo = settings.apply_shared_point(field, edit)?;
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        self.aquaero_setup = settings;
        self.aquaero_shared_point = Some((self.aquaero_setup.clone(), (field, undo)));
        self.aquaero_point = None;
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_target(
        &mut self,
        edit: coldplate_ipc::aquaero::TargetEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        let undo = settings.apply_target(edit)?;
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        self.aquaero_setup = settings;
        self.aquaero_target = Some((self.aquaero_setup.clone(), undo));
        self.aquaero_shared_target = None;
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_shared_target(
        &mut self,
        edit: SharedTargetEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let mut settings = self.aquaero_setup.clone();
        settings.set_sources(self.aquaero_temperatures);
        let undo = settings.apply_shared_target(edit)?;
        (settings.temperatures, settings.sources) = (None, None);
        settings.virtual_sources = None;
        self.aquaero_setup = settings;
        self.aquaero_shared_target = Some((self.aquaero_setup.clone(), undo));
        self.aquaero_target = None;
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_mode(
        &mut self,
        edit: coldplate_ipc::aquaero::ModeEdit,
    ) -> Result<coldplate_ipc::aquaero::Snapshot, String> {
        use coldplate_ipc::aquaero::Mode;
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let settings = &mut self.aquaero_setup;
        settings.check_mode(edit)?;
        let ModeChange { output, pwm } = edit.change;
        let fan = &mut settings.outputs[usize::from(output) - 1];
        let undo = ModeChange {
            output,
            pwm: fan.mode == Mode::Pwm,
        };
        fan.mode = if pwm { Mode::Pwm } else { Mode::Power };
        self.aquaero_mode = Some((settings.clone(), undo));
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_assignment(
        &mut self,
        edit: AssignmentEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let undo = self.aquaero_setup.apply_assignment(edit)?;
        self.aquaero_assignment = Some((self.aquaero_setup.clone(), Assignment::Single(undo)));
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_shared_assignment(
        &mut self,
        edit: SharedAssignmentEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let undo = self.aquaero_setup.apply_shared_assignment(edit)?;
        self.aquaero_assignment = Some((self.aquaero_setup.clone(), Assignment::Shared(undo)));
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_preset(
        &mut self,
        edit: coldplate_ipc::aquaero::PresetEdit,
    ) -> Result<coldplate_ipc::aquaero::Snapshot, String> {
        use coldplate_ipc::aquaero::Control;
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let settings = &mut self.aquaero_setup;
        settings.check_preset(edit)?;
        let bank = settings.controllers.as_mut().expect("checked preset");
        let change = edit.change;
        let value = &mut bank.presets[usize::from(change.preset) - 1];
        let undo = PresetChange {
            hundredths: *value,
            ..change
        };
        *value = change.hundredths;
        settings.outputs[usize::from(change.output) - 1].control = Control::Preset {
            number: change.preset,
            hundredths: *value,
        };
        self.aquaero_preset = Some((settings.clone(), undo));
        self.aquaero_shared_preset = None;
        Ok(self.aquaero_snapshot())
    }

    fn change_aquaero_shared_preset(
        &mut self,
        edit: SharedPresetEdit,
    ) -> Result<AquaeroSettings, String> {
        if self.aquaero_read != Some(edit.review) {
            return Err(tr("Read the aquaero settings again."));
        }
        let settings = &mut self.aquaero_setup;
        settings.check_shared_preset(edit)?;
        let undo = settings.apply_shared_preset(edit.change)?;
        self.aquaero_shared_preset = Some((settings.clone(), undo));
        self.aquaero_preset = None;
        Ok(self.aquaero_snapshot())
    }

    pub fn handle(&mut self, request: Request) -> Vec<Event> {
        if let Request::ReadAquaeroSettings { ref serial, query }
        | Request::SetAquaeroMode {
            ref serial, query, ..
        }
        | Request::SetAquaeroAssignment {
            ref serial, query, ..
        }
        | Request::SetAquaeroSharedAssignment {
            ref serial, query, ..
        }
        | Request::SetAquaeroController {
            ref serial, query, ..
        }
        | Request::SetAquaeroSharedPointTemperature {
            ref serial, query, ..
        }
        | Request::SetAquaeroSharedPoint {
            ref serial, query, ..
        }
        | Request::SetAquaeroPointTemperature {
            ref serial, query, ..
        }
        | Request::SetAquaeroPoint {
            ref serial, query, ..
        }
        | Request::SetAquaeroTarget {
            ref serial, query, ..
        }
        | Request::SetAquaeroSharedTarget {
            ref serial, query, ..
        }
        | Request::SetAquaeroPreset {
            ref serial, query, ..
        }
        | Request::SetAquaeroSharedPreset {
            ref serial, query, ..
        }
        | Request::SetAquaeroSoftware {
            ref serial, query, ..
        }
        | Request::SetAquaeroStart {
            ref serial, query, ..
        }
        | Request::SetAquaeroSource {
            ref serial, query, ..
        } = request
        {
            let serial = serial.clone();
            let read = matches!(request, Request::ReadAquaeroSettings { .. });
            let followed = self.session.followed_aquaero().map(str::to_owned);
            let result = if let Some(problem) = follow::refused(followed.as_deref(), &serial, read)
            {
                Err(problem)
            } else if serial == AQUAERO_5_SERIAL
                && self.session.monitor().aquaero
                && let Some(settings) = &self.aquaero_5_setup
            {
                if read {
                    Ok(settings.clone())
                } else {
                    Err(tr("Coldplate can only read these aquaero settings."))
                }
            } else if serial != AQUAERO_SERIAL || self.aquaero_state() != State::Reading {
                Err(tr(
                    "Coldplate has no current status report from this aquaero.",
                ))
            } else if let Request::SetAquaeroMode { edit, .. } = request {
                self.change_aquaero_mode(edit)
            } else if let Request::SetAquaeroAssignment { edit, .. } = request {
                self.change_aquaero_assignment(edit)
            } else if let Request::SetAquaeroSharedAssignment { edit, .. } = request {
                self.change_aquaero_shared_assignment(edit)
            } else if let Request::SetAquaeroController { edit, .. } = request {
                self.change_aquaero_controller(edit)
            } else if let Request::SetAquaeroSoftware { edit, .. } = request {
                self.change_aquaero_software(edit)
            } else if let Request::SetAquaeroStart { edit, .. } = request {
                self.change_aquaero_start(edit)
            } else if let Request::SetAquaeroSource { edit, .. } = request {
                self.change_aquaero_source(edit)
            } else if let Request::SetAquaeroPreset { edit, .. } = request {
                self.change_aquaero_preset(edit)
            } else if let Request::SetAquaeroSharedPreset { edit, .. } = request {
                self.change_aquaero_shared_preset(edit)
            } else if let Request::SetAquaeroTarget { edit, .. } = request {
                self.change_aquaero_target(edit)
            } else if let Request::SetAquaeroSharedTarget { edit, .. } = request {
                self.change_aquaero_shared_target(edit)
            } else if let Request::SetAquaeroSharedPoint { edit, .. } = request {
                self.change_aquaero_shared_point(PointField::Output, edit)
            } else if let Request::SetAquaeroSharedPointTemperature { edit, .. } = request {
                self.change_aquaero_shared_point(PointField::Temperature, edit)
            } else if let Request::SetAquaeroPoint { edit, .. } = request {
                self.change_aquaero_point(PointField::Output, edit)
            } else if let Request::SetAquaeroPointTemperature { edit, .. } = request {
                self.change_aquaero_point(PointField::Temperature, edit)
            } else {
                Ok(self.aquaero_snapshot())
            };
            let result = follow::shown(followed.as_deref(), &serial, result);
            if serial == AQUAERO_SERIAL {
                self.aquaero_read = result.is_ok().then_some(query);
            }
            return vec![
                Event::Done,
                Event::AquaeroSettings {
                    serial,
                    query,
                    result: result.map(Box::new),
                },
            ];
        }
        if let Some(events) = self.answer_aquaero4(&request) {
            return events;
        }
        let request = match d5next::asked(request) {
            Ok(asked) => return self.answer_pump(asked),
            Err(other) => *other,
        };
        if let Request::Farbwerk360Settings {
            serial,
            query,
            edit,
        } = request
        {
            let result = if serial == LINUX_DEVICES[3].1 {
                self.farbwerk.answer(query, edit)
            } else {
                Err(trf("No matching {0} is connected.", &[&"farbwerk 360"]))
            };
            return vec![
                Event::Done,
                Event::Farbwerk360Settings {
                    serial,
                    query,
                    result,
                },
            ];
        }
        if let Request::AquastreamXtSettings {
            serial,
            query,
            edit,
        } = request
        {
            return self.xt.answer(serial, query, edit, LINUX_DEVICES[5].1);
        }
        if let Request::HighFlowVolume {
            serial,
            query,
            reset,
        } = request
        {
            let result = if serial == LINUX_DEVICES[2].1 {
                self.highflow.volume(query, reset)
            } else {
                Err(tr("No high flow NEXT is available."))
            };
            return vec![
                Event::Done,
                Event::HighFlowVolume {
                    serial,
                    query,
                    result,
                },
            ];
        }
        if let Request::HighFlowSettings {
            serial,
            query,
            with_names,
            edit,
        } = request
        {
            let result = if serial == LINUX_DEVICES[2].1 {
                self.highflow.answer(query, with_names, edit)
            } else {
                Err(tr("No high flow NEXT is available."))
            };
            return vec![
                Event::Done,
                Event::HighFlowSettings {
                    serial,
                    query,
                    result,
                },
            ];
        }
        if let Request::SetLeakshieldFeed {
            serial,
            revision,
            sources,
        } = request
        {
            if serial != LINUX_DEVICES[0].1 {
                return vec![Event::Failed {
                    message: tr("No LEAKSHIELD is available."),
                }];
            }
            if let Err(message) = self.leak_feed.change(&self.session, revision, sources) {
                return vec![Event::Failed { message }];
            }
            let mut events = self.session.set_seen(self.seen());
            events.push(Event::Done);
            return events;
        }
        if let Request::SetQuadroFeeds {
            target,
            before,
            after,
            wide,
        } = &request
            && coldplate_ipc::quadro::adds_quadro_feed(before, after, wide.as_ref())
            && !self
                .quadros
                .iter()
                .any(|device| device.target().same_device(target))
        {
            return vec![Event::Failed {
                message: tr("No QUADRO is available."),
            }];
        }
        if let Request::SetAquaeroFeeds {
            serial,
            before,
            after,
        } = &request
            && after.iter().any(|slot| !before.contains(slot))
            && !self
                .seen()
                .iter()
                .any(|d| d.serial == *serial && d.aquaero.is_some())
        {
            return vec![Event::Failed {
                message: tr("Wait for live readings from this aquaero and try again."),
            }];
        }
        if request == Request::Subscribe {
            return Vec::new();
        }
        if let Request::ReadQuadroSettings { serial, query }
        | Request::ApplyQuadroSettings { serial, query, .. }
        | Request::SetQuadroLed { serial, query, .. }
        | Request::ReadQuadroProfiles { serial, query }
        | Request::KeepQuadroProfile { serial, query, .. }
        | Request::SwitchQuadroProfile { serial, query, .. }
        | Request::ReadQuadroNames { serial, query }
        | Request::ApplyQuadroNames { serial, query, .. } = &request
        {
            if self.session.monitor().quadro
                && let Some(device) = self.quadros.iter_mut().find(|d| d.serial == *serial)
            {
                return vec![
                    Event::Done,
                    if matches!(
                        request,
                        Request::ReadQuadroProfiles { .. } | Request::KeepQuadroProfile { .. }
                    ) {
                        Event::QuadroProfiles {
                            serial: serial.clone(),
                            query: *query,
                            result: device.answer_profiles(&request),
                        }
                    } else if matches!(
                        request,
                        Request::ReadQuadroNames { .. } | Request::ApplyQuadroNames { .. }
                    ) {
                        Event::QuadroNames {
                            serial: serial.clone(),
                            query: *query,
                            report: device.answer_names(*query, &request),
                            previous: device.previous_names(),
                        }
                    } else {
                        Event::QuadroSettings {
                            serial: serial.clone(),
                            query: *query,
                            report: device.answer(*query, &request),
                            previous: device.previous(),
                        }
                    },
                ];
            }
            return vec![Event::Failed {
                message: tr("No QUADRO is available."),
            }];
        }
        let monitoring_quadro = self.session.monitor().quadro;
        let choosing = matches!(request, Request::RememberOcto { .. });
        let following = matches!(request, Request::FollowAquaero { .. });
        let port = self
            .session
            .has_device()
            .then_some(&mut self.hardware as &mut dyn Port);
        let mut outcome = self.session.handle(request, port, Instant::now());
        if choosing && matches!(outcome.reply.as_slice(), [Event::Done]) {
            self.serial = (10000, 2);
            outcome.broadcast.extend(
                self.session
                    .connected(
                        &mut self.hardware,
                        DeviceInfo {
                            name: "OCTO".into(),
                            serial: REPLACEMENT.into(),
                            firmware: 1021,
                            hardware: 1000,
                        },
                    )
                    .expect("the made-up device answers"),
            );
        }
        if monitoring_quadro && !self.session.monitor().quadro {
            for device in &mut self.quadros {
                device.restart();
            }
        }
        if following && matches!(outcome.reply.as_slice(), [Event::Done]) {
            outcome.broadcast.extend(self.refresh_hardware(true));
            let seen = self.seen();
            outcome.broadcast.extend(self.session.set_seen(seen));
        }
        let mut events = outcome.broadcast;
        events.extend(outcome.reply);
        events
    }

    fn storage_updates(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for (_, outcome) in self.session.storage_updates() {
            events.extend(outcome.broadcast);
            events.extend(outcome.reply);
        }
        let read = self.session.log_answers();
        events.extend(read.into_iter().map(|(_, event)| event));
        events
    }

    fn status(&mut self) -> Status {
        self.water =
            (self.water + self.noise.next() * 0.06 + (33.5 - self.water) * 0.01).clamp(20.0, 45.0);
        let turning: [bool; 8] = std::array::from_fn(|index| self.fans[index].signal());
        self.hardware.fed.pass(1000);
        let water = match self.controllers.water {
            Some(pattern) => pattern.reading(self.uptime / 10),
            None => Some(self.water),
        };
        let fed = self.hardware.fed.values();
        let source = move |number: i32| match usize::try_from(number) {
            Ok(0) => water,
            Ok(index @ 5..=20) => fed[index - 5].map(|value| f32::from(value.held()) / 100.0),
            _ => None,
        };
        let drives = self.firmware.step(
            &self.hardware.settings,
            &source,
            &self.hardware.overrides,
            turning,
        );
        let (alarms_now, alarms_seen) = self.firmware.alarms(
            &self.hardware.settings,
            [water, None, None, None],
            0.0,
            &drives,
            turning,
        );

        let mut fans = [FanStatus::default(); 8];
        let mut total_current = 0u16;
        let mut total_power = 0u16;
        for fan in Fan::all() {
            let index = fan.index();
            let unused = fan.number() == 8;
            let power = drives[index].output / 100.0;
            let spin = &mut self.fans[index];
            let target = if unused || !spin.turns {
                0.0
            } else {
                FULL_SPEED[index] * power
            };
            self.speeds[index] += (target - self.speeds[index]) * 0.3;
            let speed = (self.speeds[index] + self.noise.next() * 6.0).max(0.0);
            let no_speed = if unused {
                let stalled = if power > 0.0 {
                    spin.stalled.saturating_add(1)
                } else {
                    0
                };
                *spin = Spin {
                    stalled,
                    ..Spin::default()
                };
                stalled >= 5
            } else {
                spin.second(power, speed)
            };
            let rpm = spin.reading;
            let current = if unused || power <= 0.0 {
                0.0
            } else {
                20.0 + 380.0 * power * power
            };
            let over = self.hardware.overrides[index];
            fans[index] = FanStatus {
                power_centipercent: (power * 10_000.0).round() as u16,
                voltage_centivolts: if power > 0.0 { 1217 } else { 0 },
                current_milliamps: current as u16,
                power_centiwatts: (current * 12.17 / 10.0) as u16,
                rpm,
                torque_centinewton_cm: if rpm > 1 {
                    (current * 12.17 / 1000.0 / (f32::from(rpm) * std::f32::consts::TAU / 60.0)
                        * 10_000.0) as u16
                } else {
                    0
                },
                controller_centipercent: (drives[index].controller * 100.0).round() as u16,
                no_speed,
                boosting: drives[index].boosting,
                input_offset: over.input_offset,
                output_offset: over.output_offset,
                output_scale: over.output_scale as u16,
            };
            total_current += fans[index].current_milliamps;
            total_power += fans[index].power_centiwatts;
        }
        let mut software_sensors = [None; SoftwareSensor::COUNT];
        for (shown, fed) in software_sensors.iter_mut().zip(&fed) {
            *shown = fed.map(|value| Temperature(value.held()));
        }
        let software_units = fed.map(|value| value.map_or(0, SoftwareSensorValue::unit));
        self.uptime = self.uptime.saturating_add(10);
        Status {
            serial: self.serial,
            hardware: 1000,
            firmware: 1021,
            settings_checksum: self.hardware.settings.checksum(),
            uptime_deciseconds: self.uptime,
            starts: 1,
            operating_seconds: self.uptime / 10 / 1200 * 1200,
            supply_centivolts: 1217,
            total_current_milliamps: total_current,
            total_power_centiwatts: total_power,
            flow_decilitres_per_hour: 0,
            temperatures: [
                water.map(|value| Temperature((value * 100.0) as i16)),
                None,
                None,
                None,
            ],
            software_sensors,
            software_units,
            fans,
            strips: self.hardware.strip_scales.map(|output_scale| StripStatus {
                output_scale,
                output_centipercent: 10_000,
            }),
            alarms_now,
            alarms_seen,
        }
    }

    pub fn sample(&mut self, time: u64) -> Vec<Event> {
        let clock = self.clock.iter().map(|sensor| sensor.read().ok()).collect();
        self.step(time, clock)
    }

    fn aquaero_state(&self) -> State {
        aquaero_state(self.session.monitor().aquaero, self.controllers.aquaero)
    }

    fn aquaero(
        &mut self,
        bus: Option<&mut coldplate_proto::quadro::Status>,
        time: u64,
    ) -> Vec<Option<i64>> {
        if self.aquaero_state() != State::Reading {
            return Vec::new();
        }
        let noise = &mut self.aquaero_noise;
        self.aquaero_drift =
            (self.aquaero_drift + noise.next() * 0.2 - self.aquaero_drift * 0.05).clamp(-1.0, 1.0);
        let mut made_up = aquaero_readings(AQUAERO_STATUS, self.aquaero_drift, noise);
        let fed = &self.aquaero_fed;
        aquaero_software::rest(&self.aquaero_setup, &mut made_up.software_sensors);
        fed.show(0, &self.aquaero_setup, &mut made_up.software_sensors, time);
        self.aquaero_temperatures = made_up.sources();
        for (fan, output) in made_up.fans.iter_mut().zip(self.aquaero_setup.outputs) {
            use coldplate_ipc::aquaero::Control;
            if let Some(fan) = fan {
                let scaled = |demand: i32| {
                    let span = i32::from(output.max_power - output.min_power);
                    output.min_power + (demand * span / 10_000) as u16
                };
                let demand = match output.control {
                    Control::Preset { hundredths, .. } => scaled(i32::from(hundredths)),
                    Control::Curve { number, source, .. } => {
                        let Some(Some(input)) = self.aquaero_temperatures.get(usize::from(source))
                        else {
                            continue;
                        };
                        let curve = &self
                            .aquaero_setup
                            .controllers
                            .as_ref()
                            .expect("demo curves")
                            .curves[usize::from(number - 1)];
                        let demand = curve.points.windows(2).find_map(|pair| {
                            let low = i32::from(pair[0].temperature?);
                            let high = i32::from(pair[1].temperature?);
                            let current = i32::from(*input);
                            if current < low || current > high || high <= low {
                                return None;
                            }
                            let from = i32::from(pair[0].power);
                            let rise = i32::from(pair[1].power) - from;
                            Some(from + (current - low) * rise / (high - low))
                        });
                        let Some(demand) = demand else {
                            continue;
                        };
                        scaled(demand)
                    }
                    Control::Pid {
                        source,
                        target: Some(target),
                        ..
                    } => {
                        let Some(Some(input)) = self.aquaero_temperatures.get(usize::from(source))
                        else {
                            continue;
                        };
                        let error = i32::from(*input) - i32::from(target);
                        (5800 + error * 5).clamp(0, 10000) as u16
                    }
                    _ => continue,
                };
                let start = fan.power_centipercent;
                fan.power_centipercent = demand.clamp(output.min_power, output.max_power);
                let delta = i32::from(fan.power_centipercent) - i32::from(start);
                fan.rpm = if fan.power_centipercent == 0 {
                    0
                } else {
                    (i32::from(fan.rpm) + delta / 9).max(0) as u16
                };
                if output.mode == coldplate_ipc::aquaero::Mode::Power {
                    fan.voltage_centivolts = (u32::from(fan.power_centipercent) * 12 / 100) as u16;
                }
            }
        }
        let linked = bus.is_some();
        if let Some(status) = bus {
            let wobble = noise.next() * 15.0;
            for (fan, power) in made_up.fans[4..8].iter_mut().zip(AQUABUS_POWER) {
                let current = power / 35;
                *fan = Some(FanReading {
                    rpm: (f32::from(power) / 5.0 + wobble) as u16,
                    power_centipercent: power,
                    voltage_centivolts: 1200,
                    current_milliamps: current,
                    power_centiwatts: current * 12 / 10,
                });
            }
            controller::on_aquabus(status, &made_up.fans[4..8]);
        }
        let first = aquaero_values(&made_up, linked, fed);
        let second = if let Some(settings) = &mut self.aquaero_5_setup {
            let mut second = aquaero_readings(AQUAERO_5_STATUS, -self.aquaero_drift, noise);
            fed.show(1, settings, &mut second.software_sensors, time);
            settings.set_sources(second.sources());
            aquaero_values(&second, false, fed)
        } else {
            Vec::new()
        };
        let shared = follow::shared(self.session.followed_aquaero(), &first, &second);
        [shared, &first, &second].concat()
    }

    fn refresh_hardware(&mut self, reset_aquaero: bool) -> Vec<Event> {
        let sensors = host_sensors(
            &self.clock,
            self.controllers,
            self.session.monitor(),
            self.session.followed_aquaero(),
            &self.aquaero_fed,
            &self.aquaero4.status(),
            &self
                .quadros
                .iter()
                .map(|quadro| quadro.units)
                .collect::<Vec<_>>(),
        );
        self.speed_slots = speed_slots(&sensors);
        self.session.replace_hardware(sensors, reset_aquaero)
    }

    fn step(&mut self, time: u64, clock: Vec<Option<i64>>) -> Vec<Event> {
        let mut events = Vec::new();
        let on = self.session.monitor().quadro;
        let quadros = if on { self.controllers.quadros } else { 0 };
        let mut new_units = false;
        for quadro in &mut self.quadros {
            new_units |= std::mem::take(&mut quadro.new_units);
        }
        if new_units | self.aquaero_fed.grew() | self.session.take_rediscover() {
            if self.aquaero_state() != State::Reading {
                self.aquaero_read = None;
            }
            events = self.refresh_hardware(false);
            events.extend(self.session.set_seen(self.seen()));
        }
        self.cpu =
            (self.cpu + self.noise.next() * 2.0 + (52.0 - self.cpu) * 0.05).clamp(30.0, 95.0);
        let mut host = vec![
            Some((self.cpu * 100.0) as i64),
            Some(4100 + (self.noise.next() * 60.0) as i64),
            Some(3800),
            Some(5261),
        ];
        let mut statuses: Vec<_> = self
            .quadros
            .iter_mut()
            .take(usize::from(quadros))
            .map(|device| device.status(time))
            .collect();
        host.extend(self.aquaero(statuses.first_mut(), time));
        for status in &statuses {
            host.extend(quadro::values(Some(status)));
        }
        if self.session.monitor().boards {
            host.extend(linux_readings().map(|(index, slot, _, _, value)| {
                if index == 2 {
                    self.highflow.reading(slot, value)
                } else if index == 3 {
                    self.farbwerk.reading(slot, value)
                } else {
                    value
                }
            }));
            if self.leak_expiry[0].is_some_and(|end| end <= time) {
                self.shield.pump_rpm = None;
            }
            if self.leak_expiry[1].is_some_and(|end| end <= time) {
                self.shield.flow_decilitres_per_hour = None;
            }
            host.extend(usb_readings::values(Some(&self.shield)));
            let pump = self.live_pump();
            host.extend(usb_readings::values(Some(&pump)));
            host.extend(usb_readings::values(Some(&demo_aquastream())));
            host.extend(usb_readings::values(Some(&demo_aquastream_xt())));
            host.extend(usb_readings::values(Some(&demo_poweradjust3())));
            host.extend(usb_readings::values(Some(&demo_flow_meter())));
            host.extend(usb_readings::values(Some(&demo_farbwerk_usb())));
            host.extend(usb_readings::values(Some(&self.highflow.status())));
            host.extend(usb_readings::values(Some(&self.farbwerk.status())));
            host.extend(usb_readings::values(Some(&demo_ampinel())));
            host.extend(coldplate_engine::aquaero4::values(&self.aquaero4.status()));
        }
        host.extend(clock);
        let followed = follow::selected(self.session.followed_aquaero());
        self.session.speed_inputs(
            self.speed_slots
                .iter()
                .map(|(index, id)| {
                    let rpm = host
                        .get(*index)
                        .copied()
                        .flatten()
                        .and_then(|v| u32::try_from(v / 100).ok());
                    follow::speed(followed, id, rpm)
                })
                .collect(),
        );
        let connected = self.session.has_device();
        let report = connected.then(|| {
            let status = self.status();
            self.hardware.last = Some(status.clone());
            status.to_report()
        });
        let port = connected.then_some(&mut self.hardware as &mut dyn Port);
        events.extend(
            self.session
                .sample(time, report.as_ref().map(|bytes| &bytes[..]), host, port)
                .expect("the made-up device answers"),
        );
        let port = connected.then_some(&mut self.hardware as &mut dyn Port);
        events.extend(
            self.session
                .tick(port, Instant::now())
                .expect("the made-up device answers"),
        );
        if self.aquaero_fed.hear(&self.session, time) {
            events.extend(self.session.set_seen(self.seen()));
        }
        for controller in self.quadros.iter_mut().take(usize::from(quadros)) {
            controller.feed(time, &self.session);
            let wanted = self.session.quadro_overrides(&controller.serial);
            controller.override_with(wanted);
        }
        let shown = self.quadros.iter().take(usize::from(quadros));
        let held = shown.map(controller::Quadro::held).collect();
        events.extend(self.session.quadros_hold(held));
        if self.leak_feed.demo(&self.session, &mut self.shield, time) {
            if let Some(sent) = self.leak_feed.state().and_then(|s| s.sent) {
                if sent.values.rpm.is_some() {
                    self.leak_expiry[0] = Some(sent.time + 300);
                }
                if sent.values.flow.is_some() {
                    self.leak_expiry[1] = Some(sent.time + 300);
                }
            }
            events.extend(self.session.set_seen(self.seen()));
        }
        events
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.session.finish(Some(&mut self.hardware));
        self.storage_updates();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
