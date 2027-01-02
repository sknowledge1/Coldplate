use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::RwLockReadGuard;
use std::time::Duration;

use coldplate_device::octo::SAVE_DELAY;
use coldplate_ipc::SettingChange;
use coldplate_ipc::graph::{Block, Graph, Input, Kind, Missing};
use coldplate_ipc::octo::{Change, Review};
use coldplate_ipc::{
    Category, ChangedNotice, ExportFormat, FanOverride, InputControl, MailAccount, MqttAccount,
    OutputAction, PROTOCOL, Power, Request, RestartChoice, SensorScaling, SoundSource,
};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::octo::{
    Effect, FanMode, LedField, MAX_NAME_LEN, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_FIRMWARE_OFFSET as FIRMWARE_OFFSET, STATUS_REPORT_ID,
    STATUS_REPORT_LEN, TemperatureSensor,
};

use super::alarms::FORGET_WITHIN;
use super::profiles::PUT_BACK_SPAN;
use super::sampling::{MAINTENANCE_HOLD, software_sensor_value};
use super::*;
use crate::effects::{Mail, Message};
use crate::play::Clock;
use crate::{curve, fans};

mod actions;
mod alarms;
mod apply;
mod aquaero_names;
mod asks;
mod assistant;
mod copies;
mod feeds;
mod firmware;
mod holds;
mod layouts;
mod loops;
mod older_window;
mod overrides;
mod poweradjust;
mod quadro_overrides;
mod quieter;
mod readings;
mod recovery;
mod removal;
mod renamed_page;
mod requests;
mod restarts;
mod sampling;
mod saves;
mod scheduling;
mod screen;
mod selection;
mod sound;
mod undo;

#[derive(Default)]
struct FakeDoer {
    done: Rc<RefCell<Vec<String>>>,
}

impl Doer for FakeDoer {
    fn sound(&mut self, sound: &str) {
        self.done.borrow_mut().push(format!("sound {sound}"));
    }

    fn notify(&mut self, note: &Note) {
        let kind = if note.marked { "message" } else { "notify" };
        let shown = match note.shown {
            Shown::For(seconds) => format!("for {seconds} s"),
            Shown::Stays => "stays".to_string(),
        };
        self.done.borrow_mut().push(format!(
            "{kind} {:?} {shown} from {}: {}: {}",
            note.category, note.source, note.title, note.text
        ));
    }

    fn journal(&mut self, source: &str, text: &str, category: Category) {
        self.done
            .borrow_mut()
            .push(format!("journal {category:?} {source}: {text}"));
    }

    fn start_unit(&mut self, unit: &str) {
        self.done.borrow_mut().push(format!("unit {unit}"));
    }

    fn command(&mut self, command: &str) {
        self.done.borrow_mut().push(format!("command {command}"));
    }

    fn power(&mut self, what: Power, _action: &str) {
        self.done.borrow_mut().push(format!("power {what:?}"));
    }

    fn mail(&mut self, account: &MailAccount, mail: &Mail, _: Errand) {
        self.done
            .borrow_mut()
            .push(format!("mail via {}: {}", account.server, mail.subject));
    }

    fn mqtt(&mut self, account: &MqttAccount, message: &Message, _: Errand) {
        self.done
            .borrow_mut()
            .push(format!("mqtt via {} {}", account.server, message.topic));
    }

    fn processes(&mut self) -> HashSet<String> {
        HashSet::new()
    }

    fn clock(&self) -> Clock {
        Clock {
            seconds: 12 * 3600,
            weekday: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum DeviceWrite {
    Settings(Settings),
    Names(Names),
    Save,
    SoftwareSensors([Option<SoftwareSensorValue>; SoftwareSensor::COUNT]),
    Overrides([Override; OVERRIDE_CHANNELS]),
    Screen(Box<[u8; coldplate_proto::octo::SCREEN_PACKET_LEN]>),
    Sound([[u8; 4]; LedController::COUNT]),
}

impl DeviceWrite {
    fn kind(&self) -> &'static str {
        match self {
            Self::Settings(_) => "settings",
            Self::Names(_) => "names",
            Self::Save => "save",
            Self::SoftwareSensors(_) => "software sensors",
            Self::Overrides(_) => "overrides",
            Self::Screen(_) => "screen",
            Self::Sound(_) => "sound",
        }
    }
}

struct FakePort {
    settings: Settings,
    names: Names,
    log: Vec<String>,
    looked: Vec<String>,
    sent: Vec<[Option<SoftwareSensorValue>; SoftwareSensor::COUNT]>,
    overrides: Vec<[Override; OVERRIDE_CHANNELS]>,
    screen: Vec<[u8; coldplate_proto::octo::SCREEN_PACKET_LEN]>,
    sound: Vec<[[u8; 4]; LedController::COUNT]>,
    writes: Vec<DeviceWrite>,
    fail_software_sensors: bool,
    fail_overrides: bool,
    fail_lighting: bool,
    fail_writes: bool,
    refuse_write: bool,
    lose_answers: bool,
    fail_reads: bool,
    refuse_reads: bool,
    refuse_names: bool,
    corrupt_names: bool,
    names_delay: Duration,
    refuse_save: bool,
    fail_saves: bool,
    lose_save_reply: bool,
    fail_names: bool,
    lose_names_reply: bool,
    unplug_after_settings: bool,
    opened: Option<(u32, u32)>,
    statuses: VecDeque<Status>,
    echo: Option<Status>,
}

impl FakePort {
    fn new() -> Self {
        let mut settings = vec![0u8; SETTINGS_REPORT_LEN];
        settings[0] = SETTINGS_REPORT_ID;
        settings[2] = 2;
        settings[0x65C] = 1;
        seal_report(&mut settings);
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        Self {
            settings: Settings::from_report(&settings).unwrap(),
            names: Names::from_report(&names).unwrap(),
            log: Vec::new(),
            looked: Vec::new(),
            sent: Vec::new(),
            overrides: Vec::new(),
            screen: Vec::new(),
            sound: Vec::new(),
            writes: Vec::new(),
            fail_software_sensors: false,
            fail_overrides: false,
            fail_lighting: false,
            fail_writes: false,
            refuse_write: false,
            lose_answers: false,
            fail_reads: false,
            refuse_reads: false,
            refuse_names: false,
            corrupt_names: false,
            names_delay: Duration::ZERO,
            refuse_save: false,
            fail_saves: false,
            lose_save_reply: false,
            fail_names: false,
            lose_names_reply: false,
            unplug_after_settings: false,
            opened: None,
            statuses: VecDeque::new(),
            echo: None,
        }
    }
}

fn clock_refusal() -> DeviceError {
    DeviceError::Io(io::Error::new(
        io::ErrorKind::TimedOut,
        coldplate_device::hidraw::Unsent("the clock refused the request".into()),
    ))
}

impl Port for FakePort {
    fn opened_at(&self) -> Option<(u32, u32)> {
        self.opened
    }

    fn read_settings(&mut self) -> Result<Settings, DeviceError> {
        if self.fail_reads {
            return Err(DeviceError::Io(io::Error::other("the read failed")));
        }
        if self.refuse_reads {
            return Err(clock_refusal());
        }
        Ok(self.settings.clone())
    }

    fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError> {
        if self.refuse_write {
            return Err(clock_refusal());
        }
        if self.fail_writes {
            self.log.push("refused settings".into());
            return Err(DeviceError::Io(io::Error::other("the write failed")));
        }
        self.settings = settings.clone();
        self.log.push("write settings".into());
        self.writes.push(DeviceWrite::Settings(settings.clone()));
        if self.unplug_after_settings {
            self.fail_reads = true;
            self.fail_names = true;
        }
        if self.lose_answers {
            return Err(DeviceError::Io(io::Error::other("the read-back failed")));
        }
        Ok(())
    }

    fn read_names(&mut self) -> Result<Names, DeviceError> {
        if self.corrupt_names {
            return Err(DeviceError::Io(io::Error::from(io::ErrorKind::InvalidData)));
        }
        if !self.names_delay.is_zero() {
            std::thread::sleep(self.names_delay);
        }
        if self.refuse_names {
            return Err(clock_refusal());
        }
        self.looked.push("read names".into());
        if self.unplug_after_settings && self.fail_reads {
            return Err(DeviceError::Io(io::Error::other("unplugged")));
        }
        Ok(self.names.clone())
    }

    fn query(&mut self) -> Result<u8, DeviceError> {
        self.looked.push("query".into());
        if self.fail_reads {
            return Err(DeviceError::Io(io::Error::other("the query failed")));
        }
        Ok(self.settings.get(Setting::ActiveProfile) as u8)
    }

    fn write_names(&mut self, names: &Names) -> Result<(), DeviceError> {
        if self.fail_names {
            return Err(DeviceError::Io(io::Error::other("name transfer failed")));
        }
        self.names = names.clone();
        self.log.push("write names".into());
        self.writes.push(DeviceWrite::Names(names.clone()));
        if self.lose_names_reply {
            return Err(DeviceError::Io(io::Error::other("name read-back failed")));
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), DeviceError> {
        if self.refuse_save {
            return Err(clock_refusal());
        }
        if self.fail_saves {
            return Err(DeviceError::Io(io::Error::other("the save failed")));
        }
        self.log.push("save".into());
        self.writes.push(DeviceWrite::Save);
        if self.lose_save_reply {
            return Err(DeviceError::Io(io::ErrorKind::TimedOut.into()));
        }
        Ok(())
    }

    fn send_software_sensors(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> Result<(), DeviceError> {
        if self.fail_software_sensors {
            return Err(DeviceError::Io(io::Error::other(
                "the sensor packet failed",
            )));
        }
        self.sent.push(*values);
        self.writes.push(DeviceWrite::SoftwareSensors(*values));
        Ok(())
    }

    fn send_overrides(
        &mut self,
        overrides: &[Override; OVERRIDE_CHANNELS],
    ) -> Result<(), DeviceError> {
        if self.fail_overrides {
            return Err(DeviceError::Io(io::Error::other(
                "the override packet failed",
            )));
        }
        self.overrides.push(*overrides);
        self.writes.push(DeviceWrite::Overrides(*overrides));
        Ok(())
    }

    fn send_screen(
        &mut self,
        packet: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
        _timeout: std::time::Duration,
    ) -> Result<(), DeviceError> {
        self.screen.push(*packet);
        self.writes.push(DeviceWrite::Screen(Box::new(*packet)));
        if self.fail_lighting {
            return Err(DeviceError::Io(io::Error::other("screen stalled")));
        }
        Ok(())
    }
    fn send_sound(&mut self, levels: &[[u8; 4]; LedController::COUNT]) -> Result<(), DeviceError> {
        self.sound.push(*levels);
        self.writes.push(DeviceWrite::Sound(*levels));
        if self.fail_lighting {
            return Err(DeviceError::Io(io::Error::other("sound stalled")));
        }
        Ok(())
    }
    fn read_status(&mut self, _: Duration) -> Result<Option<Status>, DeviceError> {
        self.looked.push("read status".into());
        if let Some(echo) = &mut self.echo {
            echo.uptime_deciseconds += 10;
            let mut status = echo.clone();
            if let Some(sent) = self.overrides.last() {
                for (fan, held) in status.fans.iter_mut().zip(sent) {
                    fan.input_offset = held.input_offset;
                    fan.output_offset = held.output_offset;
                    fan.output_scale = held.output_scale as u16;
                }
                for (strip, held) in status.strips.iter_mut().zip(&sent[FIRST_STRIP_CHANNEL..]) {
                    strip.output_scale = held.output_scale as u16;
                }
            }
            return Ok(Some(status));
        }
        self.statuses
            .pop_front()
            .map(Some)
            .ok_or(DeviceError::NoStatus)
    }
}

struct Fixture {
    session: Session,
    port: FakePort,
    start: Instant,
    _dir: tempfile::TempDir,
    config_path: PathBuf,
    done: Rc<RefCell<Vec<String>>>,
    _no_program_starts: RwLockReadGuard<'static, ()>,
}

fn fixture() -> Fixture {
    let no_program_starts = crate::PROGRAM_STARTS.read().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config/engine.toml");
    let host_sensors = vec![
        HostSensorInfo {
            id: "hwmon/cpu/temp1".into(),
            name: "cpu Tctl".into(),
            unit: Unit::Celsius,
            folder: Vec::new(),
        },
        HostSensorInfo {
            id: "nvidia/gpu0/temperature".into(),
            name: "NVIDIA GeForce RTX 5090 with a long name".into(),
            unit: Unit::Celsius,
            folder: Vec::new(),
        },
        HostSensorInfo {
            id: "cpu/load".into(),
            name: "CPU load".into(),
            unit: Unit::Percent,
            folder: Vec::new(),
        },
        HostSensorInfo {
            id: "hwmon/board/fan1".into(),
            name: "Board fan".into(),
            unit: Unit::Rpm,
            folder: Vec::new(),
        },
    ];
    let done = Rc::new(RefCell::new(Vec::new()));
    let mut session = Session::new(
        Config::default(),
        Some(config_path.clone()),
        Folders::apart(dir.path(), &dir.path().join("data"), dir.path()),
        host_sensors,
        Box::new(FakeDoer {
            done: Rc::clone(&done),
        }),
    );
    let mut port = FakePort::new();
    session
        .connected(
            &mut port,
            DeviceInfo {
                name: "OCTO".into(),
                serial: "12345-00042".into(),
                firmware: 1021,
                hardware: 1000,
            },
        )
        .unwrap();
    Fixture {
        session,
        port,
        start: Instant::now(),
        _dir: dir,
        config_path,
        done,
        _no_program_starts: no_program_starts,
    }
}

fn set(name: &str, value: i32) -> Request {
    Request::SetSettings {
        changes: vec![SettingChange {
            name: name.into(),
            value,
        }],
    }
}

fn reviewed_edit(f: &Fixture, changes: Vec<SettingChange>) -> Request {
    let device = f.session.device.as_ref().unwrap();
    let after = Session::edited_settings(&device.settings, &changes).unwrap();
    let review = coldplate_ipc::octo::EditReview::new(
        &device.info,
        &device.settings,
        &after,
        &device.names,
        &f.session.pump_mark_list(),
        f.session.reading.0.as_ref(),
    );
    Request::EditOcto {
        changes,
        review: Box::new(review),
    }
}

fn confirmed_set(f: &mut Fixture, name: &str, value: i32) {
    let request = reviewed_edit(
        f,
        vec![SettingChange {
            name: name.into(),
            value,
        }],
    );
    assert_eq!(handle(f, request).reply, [Event::Done]);
}

fn fan8_power(port: &FakePort) -> i32 {
    port.settings
        .get(Setting::PowerPreset(Fan::from_number(8).unwrap()))
}

fn seen_device(product: u16, serial: &str, name: &str) -> SeenDevice {
    SeenDevice {
        usb_port: String::new(),
        product,
        serial: serial.into(),
        name: name.into(),
        kind: String::new(),
        supported: true,
        kernel_driver: false,
        hwmon: None,
        unreachable: false,
        reading: String::new(),
        feed_problem: String::new(),
        software_sent: Vec::new(),
        aquaero_monitor: None,
        aquaero_read_only: false,
        aquaero_source: String::new(),
        aquaero_profile: None,
        aquaero_alarm: None,
        aquaero: None,
        quadro_target: None,
        leak_feed: None,
        aquaero4: None,
    }
}

fn reviewed(f: &Fixture, change: Change) -> Request {
    Request::ApplyOcto {
        review: Box::new(Review::new(&octo(), &f.port.settings, &f.port.names)),
        change,
    }
}

fn import(f: &Fixture, settings: &Settings, names: Option<&Names>) -> Request {
    reviewed(
        f,
        Change::Import {
            settings: hex::encode(settings.as_report()),
            names: names.map(|n| hex::encode(n.as_report())),
            lower: false,
            floors: Vec::new(),
            alarms: Vec::new(),
        },
    )
}

fn backup(f: &Fixture) -> (Settings, Names) {
    let mut settings = f.port.settings.clone();
    settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 500)
        .unwrap();
    let mut names = f.port.names.clone();
    for (index, slot) in NameSlot::all().into_iter().enumerate() {
        names.set(slot, &format!("Slot {index}")).unwrap();
    }
    (settings, names)
}

fn put_back_shown(f: &Fixture, profile: u8) -> Request {
    let notice = f.session.changed_notice().cloned();
    Request::SwitchProfile {
        profile,
        alarm_now: false,
        put_back: notice.map(|notice| coldplate_ipc::ShownNotice {
            serial: octo().serial,
            notice,
        }),
    }
}

fn last_settings(f: &mut Fixture, settings: &Settings) {
    let device = f.session.device.as_mut().unwrap();
    device.last.keep(settings).unwrap();
}

fn switch_to(f: &mut Fixture, profile: u8) {
    let outcome = handle(
        f,
        Request::SwitchProfile {
            profile,
            alarm_now: false,
            put_back: None,
        },
    );
    assert!(
        matches!(outcome.reply.as_slice(), [Event::Done]),
        "switch to profile {profile} did not finish"
    );
}

fn status_with_alarms(now: u16, seen: u16) -> Vec<u8> {
    let mut report = status_report();
    report[0x137..0x139].copy_from_slice(&now.to_be_bytes());
    report[0x13B..0x13D].copy_from_slice(&seen.to_be_bytes());
    report
}

fn alarm_flags(port: &FakePort) -> [u8; 2] {
    let report = port.settings.as_report();
    [report[0x650], report[0x651]]
}

const FAN8_ALARM: u16 = 1 << 7;

fn forget_fan8(f: &mut Fixture, confirmed: bool, now: Instant) -> Outcome {
    let request = Request::ForgetAlarms {
        alarms: FAN8_ALARM,
        confirmed,
    };
    f.session.handle(request, Some(&mut f.port), now)
}

fn fan8_alarm_raised_earlier() -> Fixture {
    let mut f = fixture();
    handle(&mut f, set("alarm.fan8", 1));
    f.session.save_now(&mut f.port).unwrap();
    sample_report(&mut f, 1, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    f.port.log.clear();
    f
}

fn failed_alarm_restore() -> Fixture {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 500));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.fail_writes = true;
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    assert_eq!(f.port.log.last().unwrap(), "refused settings");
    f.port.fail_writes = false;
    f.port.log.clear();
    assert!(f.session.alarm_recovery().is_some());
    assert!(f.session.device.as_ref().unwrap().save_at.is_none());
    f
}

fn status_report() -> Vec<u8> {
    let mut report = vec![0u8; STATUS_REPORT_LEN];
    report[0] = STATUS_REPORT_ID;
    report[FIRMWARE_OFFSET..FIRMWARE_OFFSET + 2].copy_from_slice(&1021u16.to_be_bytes());
    report
}

fn feed(f: &mut Fixture, sensor: u8, source: &str) -> Outcome {
    let request = Request::SetSoftwareSensor {
        sensor,
        source: Some(source.into()),
        confirmed: false,
    };
    f.session.handle(request, Some(&mut f.port), f.start)
}

fn from_client(f: &mut Fixture, client: u64, request: Request) -> Vec<Event> {
    let now = Instant::now();
    f.session
        .handle_from(client, request, Some(&mut f.port), Some(now), now)
        .reply
}

fn status_with_water(hundredths: i16) -> Vec<u8> {
    let mut report = status_report();
    report[0x3D..0x3F].copy_from_slice(&hundredths.to_be_bytes());
    for sensor in 1..4 {
        report[0x3D + 2 * sensor..0x3F + 2 * sensor].copy_from_slice(&[0x7F, 0xFF]);
    }
    report
}

fn handle(f: &mut Fixture, request: Request) -> Outcome {
    f.session.handle(request, Some(&mut f.port), f.start)
}

fn device_profile(profile: u8) -> Deed {
    Deed::DeviceProfile {
        profile,
        serial: String::new(),
    }
}

fn shutting_down(name: &str, graph: Graph) -> OutputAction {
    OutputAction {
        id: String::new(),
        name: name.into(),
        active: true,
        graph,
        action: Action::Computer {
            what: Power::ShutDown,
        },
        message: String::new(),
        category: Category::Information,
        delay: 0,
        limit: 0,
        repeat: 0,
        log: false,
    }
}

fn graph_of(blocks: Vec<Block>) -> Graph {
    let mut graph = Graph::empty();
    let first = blocks.first().map_or(0, |block| block.id);
    graph.blocks.extend(blocks);
    graph.blocks[0].set_input(0, Input::From { from: first });
    graph
}

fn reading(id: u32, value: &str) -> Block {
    Block::new(
        id,
        Kind::Source {
            value: value.into(),
            fallback_seconds: 10,
            fallback: 100.0,
            test_value: 100.0,
            test_seconds: 2,
            missing: Missing::Fallback,
        },
        0.0,
        0.0,
    )
}

fn recorded(text: &str) -> Vec<u8> {
    let digits: String = text.lines().filter(|line| !line.starts_with('#')).collect();
    (0..digits.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
        .collect()
}

fn before_restart() -> Vec<u8> {
    recorded(include_str!(
        "../../../coldplate-proto/testdata/status-firmware-1021.hex"
    ))
}

fn after_restart() -> Vec<u8> {
    recorded(include_str!(
        "../../../coldplate-proto/testdata/status-after-restart.hex"
    ))
}

fn later(report: &[u8], seconds: u32, checksum: Option<u16>) -> Vec<u8> {
    let mut report = report.to_vec();
    let uptime = u32::from_be_bytes(report[0x14..0x18].try_into().unwrap()) + 10 * seconds;
    report[0x14..0x18].copy_from_slice(&uptime.to_be_bytes());
    if let Some(checksum) = checksum {
        report[0x0F..0x11].copy_from_slice(&checksum.to_be_bytes());
    }
    report
}

fn sample_report(f: &mut Fixture, time: u64, report: &[u8]) -> Vec<Event> {
    f.session
        .sample(time, Some(report), vec![Some(4000); 4], Some(&mut f.port))
        .unwrap()
}

fn pump() -> Fan {
    Fan::from_number(7).unwrap()
}

fn notice_in(events: &[Event]) -> Option<Option<ChangedNotice>> {
    events.iter().find_map(|event| match event {
        Event::DeviceChanged { notice } => Some(notice.clone()),
        _ => None,
    })
}

fn connect_again(f: &mut Fixture) -> Vec<Event> {
    f.session.disconnected();
    f.session
        .connected(
            &mut f.port,
            DeviceInfo {
                name: "OCTO".into(),
                serial: "12345-00042".into(),
                firmware: 1021,
                hardware: 1000,
            },
        )
        .unwrap()
}

fn load_waiting_behind_the_restart_question(f: &mut Fixture, found: Settings) -> Settings {
    sample_report(f, 1, &before_restart());
    f.port.log.clear();
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    f.session.disconnected();
    let chosen = Request::SwitchGlobalProfile {
        profile: 2,
        again: false,
        ask: false,
    };
    assert_eq!(f.session.handle(chosen, None, f.start).reply, [Event::Done]);
    let profile_1 = std::mem::replace(&mut f.port.settings, found);
    connect_again(f);
    sample_report(f, 2, &after_restart());
    let events = sample_report(f, 3, &later(&after_restart(), 1, None));
    assert!(notice_in(&events).flatten().is_some());
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    profile_1
}

fn profile_1_comes_back(f: &mut Fixture, settings: Settings) {
    let checksum = settings.checksum();
    f.port.settings = settings;
    for (time, seconds) in [(4, 2), (5, 3)] {
        sample_report(f, time, &later(&after_restart(), seconds, Some(checksum)));
    }
}

fn octo() -> DeviceInfo {
    DeviceInfo {
        name: "OCTO".into(),
        serial: "12345-00042".into(),
        firmware: 1021,
        hardware: 1000,
    }
}

fn listening(f: &mut Fixture, effects: &[(usize, Effect)]) {
    let mut service = f.session.config.service.clone();
    service.audio.enabled = true;
    handle(f, Request::SetService { settings: service });
    let settings = &mut f.session.device.as_mut().unwrap().settings;
    for (number, effect) in effects {
        let controller = LedController::from_number(*number).unwrap();
        settings
            .set(Setting::Led(controller, LedField::LedCount), 15)
            .unwrap();
        settings
            .set(
                Setting::Led(controller, LedField::Effect),
                i32::from(effect.code()),
            )
            .unwrap();
    }
}

fn written(port: &FakePort, kinds: &[&str]) -> Vec<&'static str> {
    port.writes
        .iter()
        .map(DeviceWrite::kind)
        .filter(|kind| kinds.contains(kind))
        .collect()
}

fn boost() -> InputValue {
    let mut high = InputControl::slider();
    high.id = "high".into();
    high.kind = coldplate_ipc::play::ControlKind::Button;
    high.value = 50.0;
    InputValue {
        id: "boost".into(),
        name: "Boost".into(),
        active: true,
        unit: Unit::Percent,
        decimals: 0,
        minimum: 0.0,
        maximum: 100.0,
        startup: 10.0,
        restore: false,
        controls: vec![InputControl::slider(), high],
        icon: String::new(),
    }
}

fn link_fan1_to_boost(f: &mut Fixture) {
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/boost".into(),
        ..FanOverride::default()
    };
    assert_eq!(
        handle(
            f,
            Request::SetOverride {
                fan: 1,
                settings,
                confirmed: false
            }
        )
        .reply,
        [Event::Done]
    );
}

fn fan1_offset_sent(f: &mut Fixture, time: u64, host: Vec<Option<i64>>) -> Option<i16> {
    f.session
        .sample(time, Some(&status_report()), host, Some(&mut f.port))
        .unwrap();
    f.port.overrides.last().map(|sent| sent[0].input_offset)
}
