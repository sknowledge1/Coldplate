use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use coldplate_ipc::SettingChange;
use coldplate_ipc::graph::{Block, Graph, Input, Kind, Missing};
use coldplate_ipc::octo::{Change, Review};
use coldplate_ipc::{Category, MailAccount, MqttAccount, SoundSource};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::octo::{
    Effect, FanMode, LedField, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN, TemperatureSensor,
};

use super::alarms::FORGET_WITHIN;
use super::*;
use crate::play::Clock;
use crate::{curve, fans};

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

struct FakePort {
    settings: Settings,
    names: Names,
    log: Vec<String>,
    looked: Vec<String>,
    sent: Vec<[Option<SoftwareSensorValue>; SoftwareSensor::COUNT]>,
    overrides: Vec<[Override; OVERRIDE_CHANNELS]>,
    screen: Vec<[u8; coldplate_proto::octo::SCREEN_PACKET_LEN]>,
    sound: Vec<[[u8; 4]; LedController::COUNT]>,
    fail_lighting: bool,
    fail_writes: bool,
    lose_answers: bool,
    fail_reads: bool,
    fail_saves: bool,
    fail_names: bool,
    lose_names_reply: bool,
    unplug_after_settings: bool,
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
            fail_lighting: false,
            fail_writes: false,
            lose_answers: false,
            fail_reads: false,
            fail_saves: false,
            fail_names: false,
            lose_names_reply: false,
            unplug_after_settings: false,
        }
    }
}

impl Port for FakePort {
    fn read_settings(&mut self) -> Result<Settings, DeviceError> {
        if self.fail_reads {
            return Err(DeviceError::Io(io::Error::other("the read failed")));
        }
        Ok(self.settings.clone())
    }

    fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError> {
        if self.fail_writes {
            self.log.push("refused settings".into());
            return Err(DeviceError::Io(io::Error::other("the write failed")));
        }
        self.settings = settings.clone();
        self.log.push("write settings".into());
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
        if self.lose_names_reply {
            return Err(DeviceError::Io(io::Error::other("name read-back failed")));
        }
        Ok(())
    }

    fn save(&mut self) -> Result<(), DeviceError> {
        if self.fail_saves {
            return Err(DeviceError::Io(io::Error::other("the save failed")));
        }
        self.log.push("save".into());
        Ok(())
    }

    fn send_software_sensors(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> Result<(), DeviceError> {
        self.sent.push(*values);
        Ok(())
    }

    fn send_overrides(
        &mut self,
        overrides: &[Override; OVERRIDE_CHANNELS],
    ) -> Result<(), DeviceError> {
        self.overrides.push(*overrides);
        Ok(())
    }

    fn send_screen(
        &mut self,
        packet: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
        _timeout: std::time::Duration,
    ) -> Result<(), DeviceError> {
        self.screen.push(*packet);
        if self.fail_lighting {
            return Err(DeviceError::Io(io::Error::other("screen stalled")));
        }
        Ok(())
    }
    fn send_sound(&mut self, levels: &[[u8; 4]; LedController::COUNT]) -> Result<(), DeviceError> {
        self.sound.push(*levels);
        if self.fail_lighting {
            return Err(DeviceError::Io(io::Error::other("sound stalled")));
        }
        Ok(())
    }
}

struct Fixture {
    session: Session,
    port: FakePort,
    start: Instant,
    _dir: tempfile::TempDir,
    config_path: PathBuf,
    done: Rc<RefCell<Vec<String>>>,
}

fn fixture() -> Fixture {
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

fn fan8_power(port: &FakePort) -> i32 {
    port.settings
        .get(Setting::PowerPreset(Fan::from_number(8).unwrap()))
}

fn leak_source(product: u16, serial: &str, name: &str) -> SeenDevice {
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
        aquaero: None,
        quadro_target: None,
        leak_feed: None,
    }
}

#[test]
fn a_leakshield_can_receive_d5_pump_speed_and_flow_but_never_the_fan_or_stale_values() {
    use coldplate_ipc::leakshield::{Sources, Values};
    use coldplate_proto::d5next::{ChannelStatus, Status, USB_PRODUCT_ID};

    let mut f = fixture();
    let serial = "00000-00010";
    f.session
        .seen
        .push(leak_source(USB_PRODUCT_ID, serial, "D5 NEXT"));
    let mut pump = Status {
        pump: ChannelStatus {
            rpm: 2840,
            ..Default::default()
        },
        fan: ChannelStatus {
            rpm: 1820,
            ..Default::default()
        },
        flow_decilitres_per_hour: Some(1245),
        ..Default::default()
    };
    f.session
        .set_hardware(crate::d5next::sensors(serial).collect());
    f.session.reading.1 = crate::d5next::values(Some(&pump)).collect();
    let id = crate::readings::serial_id(serial);
    let mut sources = Sources {
        pump: Some(format!("host/d5next/{id}/pump/speed")),
        flow: Some(format!("host/d5next/{id}/flow")),
    };
    let stale = f.session.leak_inputs(|_, _| false);
    assert!(f.session.leak_values(&sources, &stale).is_err());
    let inputs = f
        .session
        .leak_inputs(|product, s| product == USB_PRODUCT_ID && s == serial);
    assert_eq!(
        f.session.leak_values(&sources, &inputs).unwrap(),
        Values {
            rpm: Some(2840),
            flow: Some(1245)
        }
    );
    pump.flow_decilitres_per_hour = None;
    f.session.reading.1 = crate::d5next::values(Some(&pump)).collect();
    assert!(f.session.leak_values(&sources, &inputs).is_err());
    sources.flow = None;
    sources.pump = Some(format!("host/d5next/{id}/fan/speed"));
    assert!(f.session.leak_values(&sources, &inputs).is_err());
}

#[test]
fn leakshield_uses_only_the_chosen_aquastream_even_if_another_has_the_same_serial() {
    use coldplate_ipc::leakshield::{Sources, Values};
    use coldplate_proto::{aquastream, aquastream_xt};

    let mut f = fixture();
    let serial = "00014-00000";
    let mut xt = leak_source(aquastream_xt::USB_PRODUCT_ID, serial, "aquastream XT");
    xt.hwmon = Some(coldplate_ipc::LinuxSensors {
        chip: "hwmon/xt".into(),
        usb_problem: String::new(),
        port: String::new(),
    });
    f.session.seen = vec![
        xt,
        leak_source(aquastream::USB_PRODUCT_ID, serial, "aquastream ULTIMATE"),
    ];
    let linux =
        [("fan1", Unit::Rpm), ("flow1", Unit::LitrePerHour)].map(|(slot, unit)| HostSensorInfo {
            id: format!("hwmon/xt/{slot}"),
            name: slot.into(),
            unit,
            folder: Vec::new(),
        });
    f.session.set_hardware(
        crate::aquastream::sensors(serial)
            .chain(crate::aquastream_xt::sensors(serial))
            .chain(linux)
            .collect(),
    );
    let mut pump = aquastream::Status::default();
    pump.pump.rpm = 4795;
    pump.fan.rpm = 1873;
    pump.flow_decilitres_per_hour = Some(1045);
    let sample = |pump_rpm| {
        let xt = aquastream_xt::Status {
            pump_rpm,
            fan_rpm: Some(1700),
            ..Default::default()
        };
        crate::aquastream::values(Some(&pump))
            .chain(crate::aquastream_xt::values(Some(&xt)))
            .chain([Some(3100 * 100), Some(100 * 100)])
            .collect::<Vec<_>>()
    };
    f.session.reading.1 = sample(Some(3846));
    let id = crate::readings::serial_id(serial);
    let mut sources = Sources {
        pump: Some(format!("host/aquastreamxt/{id}/pump/speed")),
        flow: Some(format!("host/aquastreamultimate/{id}/flow")),
    };
    let inputs = f.session.leak_inputs(|_, s| s == serial);
    assert!(inputs.iter().any(|i| i.id == "host/hwmon/xt/fan1"));
    assert!(!inputs.iter().any(|i| i.id.ends_with("/fan/speed")
        || i.id.ends_with("/flow1")
        || i.id == format!("host/aquastreamxt/{id}/flow")));
    assert_eq!(
        f.session.leak_values(&sources, &inputs).unwrap(),
        Values {
            rpm: Some(3846),
            flow: Some(1045)
        }
    );
    let stale_xt = f
        .session
        .leak_inputs(|product, _| product == aquastream::USB_PRODUCT_ID);
    assert!(f.session.leak_values(&sources, &stale_xt).is_err());
    for rpm in [None, Some(0), Some(999), Some(32767), Some(45_000_000)] {
        f.session.reading.1 = sample(rpm);
        assert!(f.session.leak_values(&sources, &inputs).is_err());
    }
    sources.pump = Some(format!("host/aquastreamultimate/{id}/pump/speed"));
    assert_eq!(
        f.session.leak_values(&sources, &stale_xt).unwrap().rpm,
        Some(4795)
    );
}

#[test]
fn leakshield_stops_when_the_meter_model_changes_even_with_the_same_serial() {
    use coldplate_ipc::leakshield::Sources;
    use coldplate_proto::highflow_usb::{Status, USB_PRODUCT_ID};

    let mut f = fixture();
    let serial = "00016";
    let mut meter = leak_source(USB_PRODUCT_ID, serial, "MPS");
    meter.hwmon = Some(coldplate_ipc::LinuxSensors {
        chip: "hwmon/highflow".into(),
        usb_problem: String::new(),
        port: String::new(),
    });
    f.session.seen = vec![meter];
    let linux = HostSensorInfo {
        id: "hwmon/highflow/flow1".into(),
        name: "Flow".into(),
        unit: Unit::LitrePerHour,
        folder: Vec::new(),
    };
    f.session.set_hardware(
        crate::highflow_usb::sensors(serial)
            .chain([linux])
            .collect(),
    );
    let sample = |flow| {
        crate::highflow_usb::values(Some(&Status {
            flow_decilitres_per_hour: flow,
            ..Default::default()
        }))
        .chain([Some(7000)])
        .collect::<Vec<_>>()
    };
    let mut feed = crate::leakshield::Feeder::default();
    let mut shield = coldplate_proto::leakshield::Status::default();
    let sources = Sources {
        pump: None,
        flow: Some(format!(
            "host/highflow-usb/{}/flow",
            crate::readings::serial_id(serial)
        )),
    };
    f.session.reading.1 = sample(Some(0));
    feed.demo(&f.session, &mut shield, 100);
    let old = feed.state().unwrap().revision;
    assert!(feed.change(&f.session, old, Some(sources.clone())).is_err());
    let linux = Sources {
        pump: None,
        flow: Some("host/hwmon/highflow/flow1".into()),
    };
    assert_eq!(
        f.session
            .leak_values(&linux, &feed.state().unwrap().inputs)
            .unwrap()
            .flow,
        Some(700)
    );
    for name in ["high flow USB / MPS", "mps pressure"] {
        f.session.seen[0].name = name.into();
        let inputs = f.session.leak_inputs(|_, _| true);
        assert!(f.session.leak_values(&linux, &inputs).is_err());
        assert!(f.session.leak_values(&sources, &inputs).is_err());
    }
    f.session.seen[0].name = "mps flow 100".into();
    feed.demo(&f.session, &mut shield, 101);
    let revision = feed.state().unwrap().revision;
    assert_ne!(old, revision);
    for flow in [None, Some(0x7fff), Some(0xffff)] {
        f.session.reading.1 = sample(flow);
        assert!(
            feed.change(&f.session, revision, Some(sources.clone()))
                .is_err()
        );
    }
    f.session.reading.1 = sample(Some(0));
    feed.change(&f.session, revision, Some(sources)).unwrap();
    feed.demo(&f.session, &mut shield, 102);
    assert_eq!(shield.flow_decilitres_per_hour, Some(0));
    f.session.seen[0].name = "high flow USB".into();
    f.session.reading.1 = sample(Some(5803));
    feed.demo(&f.session, &mut shield, 103);
    assert!(feed.state().unwrap().active.is_none());
    for time in 104..=113 {
        feed.demo(&f.session, &mut shield, time);
    }
    assert_eq!(shield.flow_decilitres_per_hour, Some(0));
}

#[test]
fn a_leakshield_feed_needs_fresh_readings_and_a_new_start_after_sleep() {
    use coldplate_ipc::leakshield::{Sources, Values};

    let mut f = fixture();
    let mut feed = crate::leakshield::Feeder::default();
    let mut shield = coldplate_proto::leakshield::Status {
        firmware: 1018,
        ..Default::default()
    };
    let mut status = Status::parse(&status_report()).unwrap();
    status.serial = (12345, 42);
    status.flow_decilitres_per_hour = 1265;
    f.session.reading.0 = Some(status);
    let sources = Sources {
        flow: Some("octo/flow".into()),
        pump: None,
    };
    feed.demo(&f.session, &mut shield, 100);
    let rev = feed.state().unwrap().revision;
    assert_eq!(shield.flow_decilitres_per_hour, None);
    let bad = Sources {
        pump: Some("host/hwmon/board/fan1".into()),
        ..sources.clone()
    };
    assert!(feed.change(&f.session, rev, Some(bad)).is_err());
    feed.change(&f.session, rev, Some(sources.clone())).unwrap();
    feed.demo(&f.session, &mut shield, 101);
    let sent = feed.state().unwrap().sent.unwrap();
    assert_eq!(
        sent.values,
        Values {
            rpm: None,
            flow: Some(1265)
        }
    );
    assert!(!sent.confirmed);
    assert!(feed.change(&f.session, rev, None).is_err());
    feed.demo(&f.session, &mut shield, 102);
    assert!(feed.state().unwrap().sent.unwrap().confirmed);
    f.session
        .reading
        .0
        .as_mut()
        .unwrap()
        .flow_decilitres_per_hour = 1187;
    for time in 103..=110 {
        feed.demo(&f.session, &mut shield, time);
    }
    assert_eq!(shield.flow_decilitres_per_hour, Some(1265));
    feed.demo(&f.session, &mut shield, 111);
    assert_eq!(shield.flow_decilitres_per_hour, Some(1187));
    f.session.going_to_sleep(None).unwrap();
    feed.demo(&f.session, &mut shield, 112);
    assert!(feed.state().is_none());
    f.session.woke();
    feed.demo(&f.session, &mut shield, 113);
    assert!(feed.state().unwrap().active.is_none());
    assert!(feed.change(&f.session, rev, Some(sources.clone())).is_err());
    let rev = feed.state().unwrap().revision;
    feed.change(&f.session, rev, Some(sources.clone())).unwrap();
    feed.demo(&f.session, &mut shield, 123);
    assert!(feed.state().unwrap().active.is_none());
    let rev = feed.state().unwrap().revision;
    feed.change(&f.session, rev, Some(sources)).unwrap();
    f.session.reading.0 = None;
    feed.demo(&f.session, &mut shield, 124);
    assert!(feed.state().unwrap().active.is_none());
    assert!(feed.state().unwrap().sent.is_none());
}

#[test]
fn quadro_packets_follow_only_the_saved_controller_after_restart_and_drop_missing_values() {
    use coldplate_ipc::quadro::{Feed, Feeds, Target};
    let mut f = fixture();
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1033,
        profile: Some(1),
        demo: false,
    };
    let other = Target {
        serial: "00000-00005".into(),
        ..target
    };
    let source = Feed {
        sensor: 16,
        source: "hwmon/cpu/temp1".into(),
        thousandths: 500,
        offset_hundredths: 500,
    };
    let mut set = Feeds {
        target: target.clone(),
        slots: Vec::new(),
    };
    let add = set.change(16, Some(source.clone()));
    assert_eq!(
        f.session.handle(add.clone(), None, f.start).reply,
        [Event::Done]
    );
    assert!(matches!(
        f.session.handle(add, None, f.start).reply[..],
        [Event::Failed { .. }]
    ));
    set.slots.push(source);
    f.session.config = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(f.session.config.quadro_feeds, [set.clone()]);
    let sample = |session: &mut Session, cpu| {
        session
            .sample(100, None, vec![cpu, Some(4000), None, None], None)
            .unwrap();
    };
    sample(&mut f.session, Some(5303));
    let mut expected = coldplate_proto::quadro::SoftwareValues::default();
    expected[15] = Some(Temperature(3151));
    assert_eq!(f.session.quadro_values(&target), Some(&expected));
    assert!(f.session.quadro_values(&other).is_none());
    for wrong in [
        Target {
            profile: Some(2),
            ..target.clone()
        },
        Target {
            firmware: 1034,
            ..target.clone()
        },
        Target {
            demo: true,
            ..target.clone()
        },
    ] {
        assert!(f.session.quadro_values(&wrong).is_none());
    }
    for lost in [None, Some(i64::MAX)] {
        sample(&mut f.session, lost);
        assert_eq!(f.session.quadro_values(&target), Some(&Default::default()));
    }
    f.session.config.service.monitor.quadro = false;
    sample(&mut f.session, Some(5300));
    assert!(f.session.quadro_values(&target).is_none());
    assert_eq!(
        f.session.handle(set.change(16, None), None, f.start).reply,
        [Event::Done]
    );
    assert!(
        Config::load_or_default(&f.config_path)
            .unwrap()
            .quadro_feeds
            .is_empty()
    );
}

#[test]
fn a_setting_change_is_written_and_saved_once_things_are_quiet() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    assert_eq!(fan8_power(&f.port), 500);
    assert_eq!(f.port.log, ["write settings"]);

    f.session
        .tick(
            Some(&mut f.port),
            f.start + SAVE_DELAY - Duration::from_millis(1),
        )
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_pending_save_stays_with_each_octo_across_disconnects() {
    let mut f = fixture();
    let mut other = FakePort::new();
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    let later = f.start + Duration::from_secs(1);
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.disconnected();
    f.session.connected(&mut other, second.clone()).unwrap();
    f.session
        .handle(set("fan8.power", 700), Some(&mut other), later);
    f.session.disconnected();

    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    f.session.disconnected();
    f.session.connected(&mut other, second).unwrap();
    f.session
        .tick(Some(&mut other), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(other.log, ["write settings"]);
    f.session
        .tick(Some(&mut other), later + SAVE_DELAY)
        .unwrap();
    assert_eq!(other.log, ["write settings", "save"]);
}

#[test]
fn identical_reports_from_another_octo_do_not_release_a_save() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.session.disconnected();
    let mut other = FakePort::new();
    other.settings = f.port.settings.clone();
    other.names = f.port.names.clone();
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    f.session.connected(&mut other, second).unwrap();
    f.session.save_now(&mut other).unwrap();
    assert!(other.log.is_empty());
    f.session.disconnected();

    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
        .unwrap();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_save_still_owed_at_a_disconnect_is_dropped_when_the_device_comes_back_changed() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 700), Some(&mut f.port), f.start);
    f.session.disconnected();
    let mut restarted = FakePort::new();
    f.session.connected(&mut restarted, octo()).unwrap();
    f.session
        .tick(Some(&mut restarted), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(restarted.log.is_empty(), "{:?}", restarted.log);
}

#[test]
fn a_bad_request_is_refused_and_nothing_reaches_the_device() {
    let mut f = fixture();
    for request in [
        set("fan8.power", 10_001),
        Request::SetSettings {
            changes: vec![
                SettingChange {
                    name: "fan8.power".into(),
                    value: 500,
                },
                SettingChange {
                    name: "fan8.mode".into(),
                    value: 99,
                },
            ],
        },
        Request::WriteSettings {
            report: "0300".into(),
        },
        Request::SwitchProfile {
            profile: 5,
            alarm_now: false,
        },
    ] {
        let outcome = f
            .session
            .handle(request.clone(), Some(&mut f.port), f.start);
        assert!(
            matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
            "{request:?} was not refused"
        );
    }
    assert!(f.port.log.is_empty());
    assert_eq!(fan8_power(&f.port), 0);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(
        f.port.log.is_empty(),
        "a refused request must not lead to a save"
    );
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

#[test]
fn an_import_writes_one_names_report_preserving_the_second_flow_and_unknown_bytes() {
    let mut f = fixture();
    let (settings, mut names) = backup(&f);
    let mut raw = names.as_report().to_vec();
    raw[1] = 119;
    seal_report(&mut raw);
    let incoming = Names::from_report(&raw).unwrap();
    assert_eq!(NameSlot::all().len(), 42);
    let request = import(&f, &settings, Some(&incoming));
    let outcome = handle(&mut f, request);
    assert_eq!(outcome.reply, [Event::Done]);
    names.set(NameSlot::SecondFlow, "").unwrap();
    assert_eq!(f.port.names, names);
    assert_eq!(f.port.settings, settings);
    assert_eq!(f.port.log, ["write settings", "write names", "save"]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    f.session.save_now(&mut f.port).unwrap();
    let again = import(&f, &settings, Some(&incoming));
    assert_eq!(handle(&mut f, again).reply, [Event::Done]);
    assert_eq!(f.port.log.len(), 3);
}

#[test]
fn neither_report_is_written_for_a_stale_import_or_a_bad_last_name() {
    let mut f = fixture();
    let (settings, names) = backup(&f);
    let mut changes = vec![("fan8".into(), "Rear".into())];
    changes.push(("flow".into(), "x".repeat(MAX_NAME_LEN + 1)));
    let mut invalid = names.as_report().to_vec();
    invalid[3 + 41 * 24] = 1;
    seal_report(&mut invalid);
    let bad = Names::from_report(&invalid).unwrap();
    for request in [
        import(&f, &settings, Some(&bad)),
        reviewed(&f, Change::Rename { changes }),
    ] {
        assert!(matches!(
            handle(&mut f, request).reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }
    let stale = import(&f, &settings, Some(&names));
    f.port.names.set(NameSlot::Flow, "Changed").unwrap();
    let outcome = handle(&mut f, stale);
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(outcome.broadcast.iter().any(
        |e| matches!(e, Event::Names { report } if report == &hex::encode(f.port.names.as_report()))
    ));
    let mut wrong = import(&f, &settings, Some(&names));
    if let Request::ApplyOcto { review, .. } = &mut wrong {
        review.device.serial.push('1');
    }
    assert!(matches!(
        handle(&mut f, wrong).reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty());
}

#[test]
fn a_bad_setting_or_an_unreviewed_alarm_keeps_both_reports_unchanged() {
    let mut f = fixture();
    let (mut settings, names) = backup(&f);
    let mut bad = settings.as_report().to_vec();
    bad[6..8].copy_from_slice(&1001u16.to_be_bytes());
    seal_report(&mut bad);
    let bad = Settings::from_report(&bad).unwrap();
    settings.set(Setting::SignalOutput, 3).unwrap();
    for candidate in [bad, settings] {
        let request = import(&f, &candidate, Some(&names));
        assert!(matches!(
            handle(&mut f, request).reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }
    assert!(f.port.log.is_empty());
}

#[test]
fn a_restore_rechecks_the_pump_and_its_leader_in_the_service() {
    let mut f = fixture();
    f.port
        .settings
        .set_mode(
            Fan::from_number(7).unwrap(),
            FanMode::Follows(Fan::from_number(8).unwrap()),
        )
        .unwrap();
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(7).unwrap()), "Pump")
        .unwrap();
    connect_again(&mut f);
    let (settings, _) = backup(&f);
    let request = reviewed(
        &f,
        Change::Restore {
            settings: hex::encode(settings.as_report()),
            force: false,
            alarm_now: false,
        },
    );
    assert!(matches!(
        handle(&mut f, request).reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty());
}

#[test]
fn an_import_stops_at_a_refused_or_unconfirmed_settings_write() {
    for refused in [true, false] {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        f.port.fail_writes = refused;
        f.port.lose_answers = !refused;
        let request = import(&f, &settings, Some(&names));
        let outcome = handle(&mut f, request);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert_eq!(f.port.names, FakePort::new().names);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log.len(), 1);
        assert_eq!(f.session.device.as_ref().unwrap().save_held, !refused);
    }
}

#[test]
fn after_a_partial_import_only_an_explicit_reviewed_save_goes_out() {
    for failure in 0..4 {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        f.port.unplug_after_settings = failure == 0;
        f.port.fail_names = failure == 1;
        f.port.lose_names_reply = failure == 2;
        f.port.fail_saves = failure == 3;
        let request = import(&f, &settings, Some(&names));
        let outcome = handle(&mut f, request);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert!(
            outcome
                .broadcast
                .contains(&Event::OctoSaveHeld { held: true })
        );
        f.port.fail_reads = false;
        f.port.fail_names = false;
        f.port.fail_saves = false;
        f.port.unplug_after_settings = false;
        let count = f.port.log.len();
        connect_again(&mut f);
        assert!(matches!(
            handle(&mut f, set("fan8.power", 600)).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log.len(), count);
        let retry = reviewed(&f, Change::RetrySave);
        assert_eq!(handle(&mut f, retry.clone()).reply, [Event::Done]);
        assert!(matches!(
            handle(&mut f, retry).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        assert_eq!(&f.port.log[count..], ["save"]);
    }
}

#[test]
fn a_names_only_change_saves_the_earlier_settings_once() {
    let mut f = fixture();
    let (settings, names) = backup(&f);
    let just_settings = import(&f, &settings, None);
    assert_eq!(handle(&mut f, just_settings).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
    let just_names = import(&f, &settings, Some(&names));
    assert_eq!(handle(&mut f, just_names).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings", "write names", "save"]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log.len(), 3);
    handle(
        &mut f,
        Request::SetSoftwareSensor {
            sensor: 1,
            source: Some("cpu/load".into()),
        },
    );
    assert_eq!(&f.port.log[3..], ["write names", "save"]);
}

#[test]
fn a_new_name_is_saved_before_the_request_finishes() {
    let mut f = fixture();
    let request = Request::SetName {
        slot: "fan8".into(),
        name: "Rear fan".into(),
    };
    f.session.handle(request, Some(&mut f.port), f.start);
    assert_eq!(
        f.port
            .names
            .get(NameSlot::Fan(Fan::from_number(8).unwrap())),
        "Rear fan"
    );
    assert_eq!(f.port.log, ["write names", "save"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write names", "save"]);
}

#[test]
fn an_output_that_was_a_pump_by_its_name_stays_one_when_it_is_renamed() {
    let mut f = fixture();
    let rename = |f: &mut Fixture, name: &str| {
        let request = Request::SetName {
            slot: "fan8".into(),
            name: name.into(),
        };
        f.session.handle(request, Some(&mut f.port), f.start)
    };
    let marked = |outcome: &Outcome| {
        outcome.broadcast.iter().find_map(|event| match event {
            Event::PumpMarks { marks } => Some(marks[7]),
            _ => None,
        })
    };
    let outcome = rename(&mut f, "Loop pump");
    assert_eq!(marked(&outcome), Some(Some(true)));
    let outcome = rename(&mut f, "Loop");
    assert_eq!(marked(&outcome), None, "the mark stays as it is");
}

#[test]
fn choosing_the_profile_the_device_is_in_writes_nothing_and_keeps_unsaved_changes() {
    let mut f = fixture();
    let active = u8::try_from(f.port.settings.get(Setting::ActiveProfile)).unwrap();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    f.port.log.clear();

    f.session.handle(
        Request::SwitchProfile {
            profile: active,
            alarm_now: false,
        },
        Some(&mut f.port),
        f.start + SAVE_DELAY,
    );
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 3)
        .unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(fan8_power(&f.port), 500);
}

fn copy_fan8(f: &mut Fixture, confirmed: bool) -> Outcome {
    handle(f, Request::CopyFanToProfiles { fan: 8, confirmed })
}

fn switch_to(f: &mut Fixture, profile: u8) {
    let outcome = handle(
        f,
        Request::SwitchProfile {
            profile,
            alarm_now: false,
        },
    );
    assert!(
        matches!(outcome.reply.as_slice(), [Event::Done]),
        "switch to profile {profile} did not finish"
    );
}

#[test]
fn a_fan_copied_into_the_other_profiles_is_written_at_the_next_switch_and_nothing_else() {
    let mut f = fixture();
    let mut expected = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 700));
    handle(&mut f, set("fan3.power", 400));
    copy_fan8(&mut f, true);

    switch_to(&mut f, 2);
    expected.set(Setting::ActiveProfile, 2).unwrap();
    expected
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 700)
        .unwrap();
    assert_eq!(f.port.settings, expected);
}

#[test]
fn a_copy_that_lowers_a_pump_stores_nothing_unless_confirmed() {
    let mut f = fixture();
    let fan8 = Fan::from_number(8).unwrap();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(&mut f, set("fan7.mode", i32::from(FanMode::Follows(fan8))));
    handle(&mut f, set("fan8.power", 5000));
    for profile in 2..=4 {
        handle(&mut f, Request::SaveProfile { profile });
    }
    handle(&mut f, set("fan8.power", 2000));

    let outcome = copy_fan8(&mut f, false);
    let Some(Event::FanCopy {
        lowered,
        stored: false,
        ..
    }) = outcome.reply.first()
    else {
        panic!("expected a warning before copying a lower pump speed");
    };
    let first = &lowered[0];
    assert!(first.pump && first.fan == 7, "{lowered:?}");
    assert_eq!((first.lowest, first.kept), (2000, 5000));
    switch_to(&mut f, 2);
    assert_eq!(fan8_power(&f.port), 5000, "nothing was stored");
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

#[test]
fn forgetting_an_alarm_switches_it_off_unsaved_until_the_mark_is_gone() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    handle(&mut f, set("fan8.power", 500));

    let outcome = forget_fan8(&mut f, false, start);
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    assert_eq!(f.port.log, ["write settings", "write settings"]);

    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(
        f.port.log,
        ["write settings", "write settings", "write settings", "save"]
    );
    assert_eq!(fan8_power(&f.port), 500);
}

#[test]
fn a_forgotten_alarm_goes_back_on_after_5_s_after_a_lost_device_and_at_a_stop() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    let long_ago = Instant::now()
        .checked_sub(FORGET_WITHIN * 2)
        .unwrap_or(f.start);
    forget_fan8(&mut f, false, long_ago);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "after the time limit");

    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "after a lost device");

    handle(&mut f, set("fan8.power", 500));
    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.port.log.clear();
    f.session.finish(Some(&mut f.port));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "at a stop");
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_forget_whose_read_back_fails_still_switches_the_alarm_back_on() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    f.port.lose_answers = true;
    let outcome = forget_fan8(&mut f, false, start);
    assert!(
        matches!(outcome.reply.first(), Some(Event::Failed { .. })),
        "expected a failure when the alarm could not be read back"
    );
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.port.lose_answers = false;
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(f.port.log, ["write settings", "write settings"]);
}

#[test]
fn a_forgotten_alarm_goes_back_on_after_a_restart_of_the_service_on_its_own_device_only() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.session.keep_state();
    let mut session = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    let mut other = FakePort::new();
    let stranger = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    session.connected(&mut other, stranger).unwrap();
    assert!(other.log.is_empty(), "{:?}", other.log);
    session.disconnected();

    f.port.log.clear();
    session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_forgotten_alarm_is_left_as_found_when_the_settings_changed_meanwhile() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.session.keep_state();
    let mut session = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    f.port.settings.set(Setting::SignalOutput, 1).unwrap();
    f.port.log.clear();
    session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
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

#[test]
fn an_alarm_left_off_blocks_settings_names_and_saves_until_verified() {
    let mut f = failed_alarm_restore();
    let due = f.start + SAVE_DELAY * 2;
    for second in 3..13 {
        sample_report(&mut f, second, &status_with_alarms(0, 0));
        f.session.tick(Some(&mut f.port), due).unwrap();
    }
    for request in [
        set("fan8.power", 600),
        Request::SetName {
            slot: "fan8".into(),
            name: "New".into(),
        },
        Request::SwitchProfile {
            profile: 2,
            alarm_now: true,
        },
        Request::SaveProfile { profile: 2 },
        Request::CopyFanToProfiles {
            fan: 8,
            confirmed: true,
        },
    ] {
        assert!(matches!(
            handle(&mut f, request).reply.first(),
            Some(Event::Failed { .. })
        ));
    }
    feed(&mut f, 1, "hwmon/cpu/temp1");
    sample_report(&mut f, 13, &status_report());
    assert!(!f.port.sent.is_empty());
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    f.session.woke();
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session.finish(Some(&mut f.port));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    let state = State::load(Some(f.session.folders.state.clone()));
    assert!(state.stored.alarms_off[&octo().serial].failed);
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
        .unwrap();
    f.session.refresh(&mut f.port).unwrap();
    assert!(!f.session.alarms_pending());
    f.session.tick(Some(&mut f.port), due).unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_failed_read_with_an_alarm_off_never_authorises_a_retry_or_save() {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 500));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.log.clear();
    f.port.fail_reads = true;
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    f.port.fail_reads = false;
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.session.alarm_recovery().is_some());
    assert!(f.port.log.is_empty());
}

#[test]
fn an_alarm_is_not_switched_off_without_a_durable_record() {
    let mut f = fan8_alarm_raised_earlier();
    fs::create_dir_all(f.session.folders.state.with_extension("json.tmp")).unwrap();
    let start = f.start;
    let answer = forget_fan8(&mut f, false, start);
    assert!(matches!(answer.reply.first(), Some(Event::Failed { .. })));
    assert!(f.port.log.is_empty());
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
}

#[test]
fn a_lost_reply_on_switching_an_alarm_back_on_needs_only_a_read() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.lose_answers = true;
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    assert!(!f.session.alarms_pending());
    assert_eq!(f.port.log, ["write settings", "write settings"]);
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
}

#[test]
fn only_the_reviewed_alarm_can_be_left_off_or_switched_back_on() {
    for switch_on in [false, true] {
        let mut f = failed_alarm_restore();
        let reviewed = f.session.alarm_recovery().unwrap();
        f.port.settings.set(Setting::SignalOutput, 1).unwrap();
        let stale = handle(
            &mut f,
            Request::ResolveAlarm {
                recovery: reviewed,
                switch_on,
            },
        );
        assert!(matches!(stale.reply.first(), Some(Event::Failed { .. })));
        assert!(f.port.log.is_empty());
        let recovery = f.session.alarm_recovery().unwrap();
        let answer = handle(
            &mut f,
            Request::ResolveAlarm {
                recovery,
                switch_on,
            },
        );
        assert_eq!(answer.reply, [Event::Done]);
        assert!(!f.session.alarms_pending());
        assert_eq!(f.port.settings.get(Setting::SignalOutput), 1);
        assert_eq!(alarm_flags(&f.port), [0, if switch_on { 0x80 } else { 0 }]);
        f.session.finish(Some(&mut f.port));
        assert_eq!(f.port.log.len(), usize::from(switch_on));
    }
}

#[test]
fn a_failed_record_clear_keeps_an_owed_save_blocked() {
    let mut f = failed_alarm_restore();
    let temporary = f.session.folders.state.with_extension("json.tmp");
    fs::create_dir(&temporary).unwrap();
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
        .unwrap();
    f.session.refresh(&mut f.port).unwrap();
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.session.alarms_pending());
    assert!(f.port.log.is_empty());
    fs::remove_dir(temporary).unwrap();
    f.session.refresh(&mut f.port).unwrap();
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_pumps_speed_alarm_is_forgotten_only_when_confirmed() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    handle(
        &mut f,
        Request::MarkPump {
            fan: 8,
            pump: Some(true),
        },
    );

    let outcome = forget_fan8(&mut f, false, start);
    assert!(
        matches!(
            outcome.reply.first(),
            Some(Event::ForgetAlarmRisks { alarms, risks }) if *alarms == FAN8_ALARM && risks.len() == 1
        ),
        "expected one warning before forgetting the pump speed alarm"
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
}

#[test]
fn the_flow_alarm_is_forgotten_only_when_confirmed() {
    const FLOW_ALARM: u16 = 1 << 12;
    let mut f = fixture();
    handle(&mut f, set("alarm.flow", 1));
    f.session.save_now(&mut f.port).unwrap();
    sample_report(&mut f, 1, &status_with_alarms(0, FLOW_ALARM));
    let flow_on = |f: &Fixture| f.port.settings.get(Setting::FlowAlarm);
    assert_eq!(flow_on(&f), 1);
    f.port.log.clear();
    let forget = |f: &mut Fixture, confirmed: bool| {
        let request = Request::ForgetAlarms {
            alarms: FLOW_ALARM,
            confirmed,
        };
        f.session.handle(request, Some(&mut f.port), f.start)
    };

    let outcome = forget(&mut f, false);
    assert!(
        matches!(
            outcome.reply.first(),
            Some(Event::ForgetAlarmRisks { alarms, risks }) if *alarms == FLOW_ALARM && risks.len() == 1
        ),
        "expected one warning before forgetting the flow alarm"
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(flow_on(&f), 1);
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
    };
    f.session.handle(request, Some(&mut f.port), f.start)
}

#[test]
fn a_virtual_sensor_on_a_source_set_to_no_value_sends_nothing_while_it_is_missing() {
    let celsius = |hundredths: i16| Some(SoftwareSensorValue::Temperature(Temperature(hundredths)));
    for (missing, gone) in [
        (Missing::Fallback, celsius(10_000)),
        (Missing::NoValue, None),
    ] {
        let mut f = fixture();
        let mut source = reading(2, "host/hwmon/cpu/temp1");
        if let Kind::Source {
            missing: mode,
            fallback_seconds,
            ..
        } = &mut source.kind
        {
            *mode = missing;
            *fallback_seconds = 2;
        }
        let sensor = VirtualSensor {
            id: "water".into(),
            name: "Water".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(vec![source]),
        };
        handle(
            &mut f,
            Request::SetVirtualSensors {
                sensors: vec![sensor],
            },
        );
        feed(&mut f, 1, "virtual/water");
        let send = |f: &mut Fixture, time: u64, cpu: Option<i64>| {
            f.session
                .sample(
                    time,
                    Some(&status_report()),
                    vec![cpu, None, None, None],
                    Some(&mut f.port),
                )
                .unwrap();
            f.port.sent.last().unwrap()[0]
        };
        assert_eq!(send(&mut f, 1, None), gone, "{missing:?}");
        assert_eq!(send(&mut f, 2, Some(4550)), celsius(4550), "{missing:?}");
        assert_eq!(send(&mut f, 3, None), celsius(4550), "{missing:?}");
        assert_eq!(send(&mut f, 4, None), gone, "{missing:?}");
    }

    let mut f = fixture();
    let mut source = reading(2, "host/hwmon/cpu/temp1");
    if let Kind::Source { missing, .. } = &mut source.kind {
        *missing = Missing::NoValue;
    }
    let mut rate = Block::new(
        3,
        Kind::Rate {
            rise: 1.0,
            fall: 1.0,
        },
        0.0,
        0.0,
    );
    rate.set_input(0, Input::From { from: 2 });
    let sensor = VirtualSensor {
        id: "water".into(),
        name: "Water".into(),
        active: true,
        unit: Unit::Celsius,
        keep: false,
        graph: graph_of(vec![rate, source]),
    };
    handle(
        &mut f,
        Request::SetVirtualSensors {
            sensors: vec![sensor],
        },
    );
    feed(&mut f, 1, "virtual/water");
    let mut send = |time: u64, cpu: Option<i64>| {
        f.session
            .sample(
                time,
                Some(&status_report()),
                vec![cpu, None, None, None],
                Some(&mut f.port),
            )
            .unwrap();
        f.port.sent.last().unwrap()[0]
    };
    assert_eq!(send(1, None), None);
    assert_eq!(
        send(2, Some(4000)),
        celsius(4000),
        "taken whole, not from 0"
    );
    assert_eq!(send(3, Some(4500)), celsius(4100));
}

#[test]
fn a_sensor_a_controller_follows_gets_no_value_while_fed_with_no_temperature() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    feed(&mut f, 2, "hwmon/board/fan1");
    feed(&mut f, 3, "cpu/load");
    let host = || vec![Some(4550), Some(4000), Some(1234), Some(90_000)];
    let send = |f: &mut Fixture| {
        f.session
            .sample(1, Some(&status_report()), host(), Some(&mut f.port))
            .unwrap();
        *f.port.sent.last().unwrap()
    };
    let celsius = Some(SoftwareSensorValue::Temperature(Temperature(4550)));
    let rpm = Some(SoftwareSensorValue::Rpm(900));
    let percent = Some(SoftwareSensorValue::Percent(1234));
    assert_eq!(send(&mut f)[..3], [celsius, rpm, percent]);

    f.session
        .handle(set("fan7.source", 6), Some(&mut f.port), f.start);
    assert_eq!(send(&mut f)[..3], [celsius, None, percent]);
}

#[test]
fn software_sensors_get_value_times_scale_plus_offset_as_measured() {
    let scaled = |hundredths: i64, unit: Unit, scale: f64, offset: f64| {
        software_sensor_value(hundredths, unit, SensorScaling { scale, offset }).unwrap()
    };
    let celsius = |raw: i16| SoftwareSensorValue::Temperature(Temperature(raw));
    assert_eq!(scaled(0, Unit::Celsius, 2.0, 25.5), celsius(2550));
    assert_eq!(scaled(0, Unit::Celsius, 1.0, 400.0), celsius(32766));
    assert_eq!(scaled(0, Unit::Celsius, 1.0, -400.0), celsius(-32766));
    assert_eq!(scaled(0, Unit::Celsius, 1.0, 1.235), celsius(123));
    assert_eq!(scaled(29, Unit::Celsius, 1.0, 0.0), celsius(29));
    assert_eq!(scaled(-4525, Unit::Celsius, 1.0, 0.0), celsius(-4525));
    assert_eq!(
        scaled(3538, Unit::Percent, 1.0, 0.0),
        SoftwareSensorValue::Percent(3538)
    );
    assert_eq!(
        scaled(1234, Unit::Watt, 1.0, 0.0),
        SoftwareSensorValue::Watts(12)
    );
    assert_eq!(
        scaled(2600, Unit::Number, 1.0, 0.0),
        SoftwareSensorValue::Number(26)
    );
    let flow = SoftwareSensorValue::Flow;
    assert_eq!(scaled(1234, Unit::LitrePerHour, 1.0, 0.0), flow(123));
    assert_eq!(scaled(1234, Unit::LitrePerMinute, 1.0, 0.0), flow(7404));
    assert_eq!(scaled(1234, Unit::GallonPerHour, 1.0, 0.0), flow(467));
    assert_eq!(scaled(1234, Unit::GallonPerMinute, 1.0, 0.0), flow(28027));
    assert_eq!(scaled(10_000, Unit::Fahrenheit, 1.0, 0.0), celsius(3777));
    assert_eq!(scaled(10_000, Unit::Fahrenheit, 1.0, 12.0), celsius(4444));
    assert_eq!(scaled(30_000, Unit::Kelvin, 1.0, 0.0), celsius(2685));
}

#[test]
fn a_software_sensor_scaled_into_no_number_sends_no_value() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    feed(&mut f, 2, "hwmon/board/fan1");
    feed(&mut f, 3, "cpu/load");
    f.session.config.software_scaling[0] = SensorScaling {
        scale: f64::NAN,
        offset: 0.0,
    };
    f.session.config.software_scaling[1] = SensorScaling {
        scale: 1.0,
        offset: f64::NAN,
    };
    f.session
        .sample(
            1,
            Some(&status_report()),
            vec![Some(0), Some(4000), Some(1234), Some(90_000)],
            Some(&mut f.port),
        )
        .unwrap();
    let percent = Some(SoftwareSensorValue::Percent(1234));
    assert_eq!(f.port.sent.last().unwrap()[..3], [None, None, percent]);
}

#[test]
fn a_kernel_flow_in_tenths_is_sent_as_flow_and_its_rpm_value_stays() {
    let dir = tempfile::tempdir().unwrap();
    let chip = dir.path().join("hwmon0");
    fs::create_dir_all(&chip).unwrap();
    for (file, text) in [
        ("name", "quadro\n"),
        ("fan5_input", "1500\n"),
        ("fan5_label", "Flow speed [dL/h]\n"),
        ("power1_input", "4294967235\n"),
    ] {
        fs::write(chip.join(file), text).unwrap();
    }
    let roots = crate::host::Roots {
        block: dir.path().join("block"),
        net: dir.path().join("net"),
        board: None,
    };
    let sensors = crate::host::discover_in(dir.path(), &roots);
    let sensor = |id: &str| sensors.iter().find(|sensor| sensor.id == id).unwrap();
    let sent = |id: &str| {
        let sensor = sensor(id);
        software_sensor_value(sensor.read().unwrap(), sensor.unit, SensorScaling::NONE).unwrap()
    };
    assert_eq!(sensor("hwmon/quadro/flow5").read().unwrap(), 15_000);
    assert_eq!(sent("hwmon/quadro/flow5"), SoftwareSensorValue::Flow(1500));
    assert!(
        sensor("hwmon/quadro/power1").read().is_err(),
        "an error number read as unsigned feeds nothing"
    );
}

#[test]
fn a_stalled_automatic_export_leaves_sensor_packets_and_the_sleep_save_running() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let (release, wait) = std::sync::mpsc::channel();
    f.session
        .automatic
        .stall(f.session.folders.exports.clone(), wait);
    let path = f._dir.path().join("panel.json");
    let export = ExportSet {
        path: path.display().to_string(),
        interval: 1,
        values: vec!["host/hwmon/cpu/temp1".into()],
        ..Default::default()
    };
    assert!(
        handle(
            &mut f,
            Request::SetExports {
                exports: vec![export]
            }
        )
        .reply
        .contains(&Event::Done)
    );
    assert!(
        handle(&mut f, set("fan8.power", 520))
            .reply
            .contains(&Event::Done)
    );
    for second in 1..=4 {
        let before = f.port.sent.len();
        sample_report(
            &mut f,
            second,
            &later(&status_report(), second as u32, None),
        );
        assert_eq!(f.port.sent.len(), before + 1);
        assert_eq!(
            f.port.sent[before][0],
            Some(SoftwareSensorValue::Temperature(Temperature(4000)))
        );
    }
    assert!(f.session.automatic.writing(&path));
    let before = f.port.log.len();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(&f.port.log[before..], ["save"]);
    assert!(!path.exists());
    drop(release);
    f.session.finish(Some(&mut f.port));
}

#[test]
fn stalled_log_writes_leave_the_sensor_packets_and_sleep_save_running() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let (release, wait) = std::sync::mpsc::channel();
    f.session.logs.stall(wait);
    let log = LogSet {
        interval: 1,
        values: vec!["host/hwmon/cpu/temp1".into()],
        ..Default::default()
    };
    assert!(
        handle(&mut f, Request::SetLogs { logs: vec![log] })
            .reply
            .is_empty()
    );
    assert!(
        handle(&mut f, set("fan8.power", 520))
            .reply
            .contains(&Event::Done)
    );
    for second in 1..=260 {
        let before = f.port.sent.len();
        sample_report(
            &mut f,
            second,
            &later(&status_report(), second as u32, None),
        );
        assert_eq!(f.port.sent.len(), before + 1);
        assert_eq!(
            f.port.sent[before][0],
            Some(SoftwareSensorValue::Temperature(Temperature(4000)))
        );
    }
    assert!(f.session.changing_log(0));
    let before = f.port.log.len();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(&f.port.log[before..], ["save"]);
    drop(release);
    f.session.finish(Some(&mut f.port));
    assert!(
        f.session
            .storage_updates()
            .iter()
            .any(|(_, outcome)| outcome.reply.contains(&Event::Done))
    );
}

#[test]
fn queued_edits_leave_time_for_software_sensor_packets_and_the_sleep_save() {
    use crate::server::{self, Command};
    use crate::sleep::Sleep;

    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let (sender, inbox) = server::channel();
    for edit in 1..=42 {
        assert!(sender.send(Command::Request {
            client: 1,
            request: set("fan8.power", 500 + edit),
        }));
    }

    let mut now = f.start;
    let mut last = now;
    let mut due = now;
    let mut longest = Duration::ZERO;
    let mut edits = 0;
    while edits < 42 {
        if now >= due {
            let seconds = (due - f.start).as_secs();
            let report = later(&status_report(), seconds as u32, None);
            let before = f.port.sent.len();
            sample_report(&mut f, seconds + 1, &report);
            assert_eq!(f.port.sent.len(), before + 1);
            assert_eq!(
                f.port.sent[before][0],
                Some(SoftwareSensorValue::Temperature(Temperature(4000)))
            );
            longest = longest.max(now - last);
            last = now;
            due += Duration::from_secs(1);
        }
        inbox.batch(now, last, |command| {
            let Command::Request { request, .. } = command else {
                panic!()
            };
            let outcome = f.session.handle(request, Some(&mut f.port), now);
            assert!(outcome.reply.contains(&Event::Done));
            edits += 1;
            assert_eq!(fan8_power(&f.port), 500 + edits);
            now += Duration::from_millis(400);
            Some(now)
        });
        assert!(now - last <= Duration::from_secs(2));
        now += Duration::from_millis(20);
    }
    assert!(f.port.sent.len() >= 17);
    assert!(longest <= Duration::from_secs(2));

    assert!(sender.send(Command::Request {
        client: 1,
        request: set("fan8.power", 600)
    }));
    assert!(sender.send(Command::Sleep(Sleep::Going(None))));
    inbox.batch(now, last, |command| {
        assert!(matches!(command, Command::Sleep(Sleep::Going(_))));
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        Some(now)
    });
    assert_eq!(fan8_power(&f.port), 542);
    assert_eq!(f.port.log.last().unwrap(), "save");
    let (reply, _) = std::sync::mpsc::sync_channel(1);
    assert!(sender.send(Command::Quit {
        client: 1,
        sender: reply,
        submitted: 1
    }));
    inbox.batch(now, last, |command| {
        assert!(matches!(command, Command::Quit { .. }));
        f.session.finish(Some(&mut f.port));
        Some(now)
    });
    assert_eq!(fan8_power(&f.port), 542);
}

#[test]
fn nothing_is_sent_while_no_software_sensor_has_a_source() {
    let mut f = fixture();
    f.session
        .sample(
            1,
            Some(&status_report()),
            vec![Some(6550); 4],
            Some(&mut f.port),
        )
        .unwrap();
    assert!(f.port.sent.is_empty());
}

#[test]
fn going_to_sleep_with_a_save_still_owed_sends_it_at_once() {
    let mut f = fixture();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty(), "nothing owed, nothing sent");
    f.session.woke();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"], "saved once only");
}

#[test]
fn a_save_that_fails_before_sleep_is_sent_when_the_device_is_back() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.port.fail_saves = true;
    assert!(f.session.going_to_sleep(Some(&mut f.port)).is_err());
    f.session.disconnected();
    f.port.fail_saves = false;
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_save_stays_owed_when_the_device_comes_back_but_its_profiles_cannot_be_read() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.disconnected();
    let profile = f._dir.path().join("data/profiles/12345-00042/profile1.bin");
    fs::remove_file(&profile).unwrap();
    fs::create_dir(&profile).unwrap();
    assert!(f.session.connected(&mut f.port, octo()).is_err());
    fs::remove_dir(&profile).unwrap();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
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

fn input(id: &str) -> InputValue {
    InputValue {
        id: id.into(),
        name: id.to_uppercase(),
        active: true,
        unit: Unit::Percent,
        decimals: 0,
        minimum: 0.0,
        maximum: 100.0,
        startup: 20.0,
        restore: true,
        controls: vec![InputControl::slider()],
        icon: String::new(),
    }
}

fn device_profile(profile: u8) -> Deed {
    Deed::DeviceProfile {
        profile,
        serial: String::new(),
    }
}

#[test]
fn the_start_profile_writes_once_in_either_connection_order() {
    for host_first in [true, false] {
        let mut f = fixture();
        f.session.config.play.profiles.profiles[0].actions = vec![
            device_profile(3),
            Deed::ShowPage {
                page: "Water".into(),
            },
        ];
        let mut events = Vec::new();
        if host_first {
            f.session.disconnected();
            events.extend(f.session.sample(1, None, vec![None; 4], None).unwrap());
            assert!(f.port.log.is_empty());
            connect_again(&mut f);
        }
        events.extend(sample_report(&mut f, 2, &status_report()));
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
        connect_again(&mut f);
        events.extend(sample_report(&mut f, 3, &status_report()));
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::ShowPage { .. }))
                .count(),
            1
        );
    }
}

fn choose_away(f: &mut Fixture, profile: u8, again: bool) {
    f.session.disconnected();
    let outcome = f.session.handle(
        Request::SwitchGlobalProfile { profile, again },
        None,
        f.start,
    );
    assert_eq!(outcome.reply, [Event::Done]);
}

#[test]
fn only_the_current_choice_reaches_the_matching_octo_when_profiles_resume() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    let target = |profile| Deed::DeviceProfile {
        profile,
        serial: octo().serial,
    };
    profiles.profiles[0].actions = vec![device_profile(2)];
    profiles.profiles[1].actions = vec![target(3)];
    f.session.config.play.profiles = profiles.clone();
    choose_away(&mut f, 1, false);
    choose_away(&mut f, 2, false);
    let other = DeviceInfo {
        serial: "99999-00001".into(),
        ..octo()
    };
    f.session.connected(&mut f.port, other).unwrap();
    sample_report(&mut f, 1, &status_report());
    profiles.profiles[1].actions = vec![target(4)];
    assert_eq!(
        handle(&mut f, Request::SetGlobalProfiles { profiles }).reply,
        [Event::Done]
    );
    connect_again(&mut f);
    f.session.config.service.maintenance = true;
    sample_report(&mut f, 2, &status_report());
    f.session.config.service.maintenance = false;
    f.session.config.service.modules.profiles = false;
    sample_report(&mut f, 3, &status_report());
    assert!(f.port.log.is_empty());
    f.session.config.service.modules.profiles = true;
    sample_report(&mut f, 4, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
}

#[test]
fn a_manual_device_choice_stands_until_the_global_profile_is_loaded_again() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    for again in [false, true] {
        choose_away(&mut f, 1, again);
        connect_again(&mut f);
        if !again {
            handle(
                &mut f,
                Request::SwitchProfile {
                    profile: 2,
                    alarm_now: false,
                },
            );
        }
        sample_report(&mut f, 2, &status_report());
        connect_again(&mut f);
        sample_report(&mut f, 3, &status_report());
        assert_eq!(
            f.port.settings.get(Setting::ActiveProfile),
            if again { 3 } else { 2 }
        );
        assert_eq!(f.port.log, ["write settings"]);
        f.port.log.clear();
    }
}

#[test]
fn the_restart_question_and_the_settings_as_found_come_before_a_waiting_load() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 500)
        .unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 2, &after_restart());
    assert!(f.port.log.is_empty());
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    assert!(notice_in(&events).flatten().is_some());
    let found = fs::read_dir(f.session.folders.found.join(octo().serial))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(found.path()).unwrap(), f.port.settings.as_report());
    handle(&mut f, Request::KeepDeviceSettings);
    sample_report(&mut f, 4, &later(&after_restart(), 2, None));
    assert!(f.port.log.is_empty());
}

#[test]
fn a_waiting_profile_cannot_write_over_an_unresolved_alarm() {
    let mut f = failed_alarm_restore();
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    connect_again(&mut f);
    sample_report(&mut f, 3, &status_report());
    sample_report(&mut f, 4, &status_report());
    assert!(f.session.alarm_recovery().is_some());
    assert!(f.port.log.is_empty());
}

#[test]
fn a_waiting_profile_cannot_replace_a_later_restore_or_import() {
    for restore in [true, false] {
        let mut f = fixture();
        f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
        choose_away(&mut f, 2, false);
        connect_again(&mut f);
        let (settings, _) = backup(&f);
        let request = if restore {
            reviewed(
                &f,
                Change::Restore {
                    settings: hex::encode(settings.as_report()),
                    force: false,
                    alarm_now: false,
                },
            )
        } else {
            import(&f, &settings, None)
        };
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        sample_report(&mut f, 1, &status_report());
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings, settings);
    }
}

#[test]
fn neither_a_removed_profile_nor_a_direct_hotkey_writes_on_connect() {
    let mut f = fixture();
    let profiles = &mut f.session.config.play.profiles.profiles;
    let mut extra = profiles[0].clone();
    extra.actions = vec![device_profile(3)];
    profiles.push(extra);
    choose_away(&mut f, 5, false);
    let removed = f
        .session
        .handle(Request::RemoveGlobalProfile { profile: 5 }, None, f.start);
    assert_eq!(removed.reply, [Event::Done]);
    f.session.config.play.hotkeys.push(Hotkey {
        id: "test".into(),
        name: "Test".into(),
        keys: String::new(),
        actions: vec![device_profile(2)],
    });
    let pressed = f.session.handle(
        Request::PressHotkey {
            hotkey: "test".into(),
        },
        None,
        f.start,
    );
    assert_eq!(pressed.reply, [Event::Done]);
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    assert!(f.port.log.is_empty());
}

#[test]
fn the_latest_rule_runs_before_a_waiting_device_write() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[0].actions = vec![device_profile(4)];
    profiles.profiles[1].actions = vec![device_profile(3)];
    profiles.automatic = true;
    profiles.rules = vec![rule_on_load(2)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    f.session.disconnected();
    for (time, load) in [(1, None), (2, Some(8000))] {
        f.session
            .sample(time, None, vec![None, None, load, None], None)
            .unwrap();
    }
    assert_eq!(f.session.active_profile, 2);
    connect_again(&mut f);
    sample_report(&mut f, 3, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
}

#[test]
fn a_lost_reply_does_not_repeat_the_profile_write_on_reconnect() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    connect_again(&mut f);
    let original = f.port.settings.clone();
    f.port.lose_answers = true;
    sample_report(&mut f, 1, &status_report());
    f.port.lose_answers = false;
    f.port.settings = original;
    connect_again(&mut f);
    sample_report(&mut f, 2, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 1);
}

#[test]
fn a_global_profile_does_nothing_again_and_writes_only_what_differs() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(3)];
    profiles.profiles[2].actions = vec![Deed::DeviceProfile {
        profile: 2,
        serial: "99999-00001".into(),
    }];
    profiles.profiles[3].actions = vec![Deed::DeviceProfile {
        profile: 2,
        serial: "12345-00042".into(),
    }];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    sample_report(&mut f, 1, &status_report());
    let switch = |f: &mut Fixture, profile: u8, again: bool| {
        handle(f, Request::SwitchGlobalProfile { profile, again })
    };
    f.port.log.clear();
    switch(&mut f, 2, false);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert_eq!(f.port.log, ["write settings"]);
    f.port.log.clear();
    f.port.looked.clear();
    switch(&mut f, 2, false);
    assert!(f.port.log.is_empty());
    switch(&mut f, 2, true);
    assert!(f.port.log.is_empty());
    switch(&mut f, 3, false);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert!(f.port.log.is_empty());
    assert!(f.port.looked.is_empty(), "{:?}", f.port.looked);
    switch(&mut f, 4, false);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
    assert_eq!(f.port.log, ["write settings"]);
}

fn shutting_down(name: &str, graph: Graph) -> OutputAction {
    OutputAction {
        name: name.into(),
        active: true,
        graph,
        action: Action::Computer {
            what: Power::ShutDown,
        },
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

fn above_60(id: u32, from: u32) -> Block {
    let mut block = Block::new(id, Kind::Greater, 0.0, 0.0);
    block.set_input(0, Input::From { from });
    block.set_input(1, Input::Fixed(60.0));
    block
}

fn restart_for_state(f: &mut Fixture) {
    let mut config = f.session.config.clone();
    config.service.guard_shutdown = true;
    config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    config.play.actions = vec![shutting_down("Power", Graph::empty())];
    f.session = Session::new(
        config,
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer {
            done: Rc::clone(&f.done),
        }),
    );
    f.session.connected(&mut f.port, octo()).unwrap();
}

#[test]
fn a_damaged_state_survives_restarts_without_a_profile_write_or_shutdown() {
    for bytes in [
        r#"{"shutdowns":3,"devices":"#,
        r#"{"shutdowns":"lost"}"#,
        "[]",
    ] {
        let mut f = fixture();
        let path = f.session.folders.state.clone();
        fs::write(&path, bytes).unwrap();
        for _ in 0..2 {
            restart_for_state(&mut f);
            assert!(f.session.state.blocked());
            feed(&mut f, 1, "hwmon/cpu/temp1");
            sample_report(&mut f, 1, &status_report());
            assert!(!f.port.sent.is_empty());
            let start = f.start;
            assert!(matches!(
                forget_fan8(&mut f, true, start).reply.first(),
                Some(Event::Failed { .. })
            ));
            assert!(matches!(
                handle(&mut f, set("fan8.power", 500)).reply.first(),
                Some(Event::Failed { .. })
            ));
            f.session.run_action(0, 1.0, 2, Some(&mut f.port), start);
            f.session
                .tick(Some(&mut f.port), start + Duration::from_secs(15))
                .unwrap();
            f.session.finish(Some(&mut f.port));
            assert!(f.port.log.is_empty(), "{:?}", f.port.log);
            assert!(
                f.done
                    .borrow()
                    .iter()
                    .all(|item| !item.starts_with("power "))
            );
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
        fs::write(&path, r#"{"shutdowns":3,"inputs":{"old":4.0}}"#).unwrap();
        assert_eq!(handle(&mut f, Request::ReadState).reply, [Event::Done]);
        assert!(f.session.config.service.maintenance);
        assert_eq!(f.session.state.stored.inputs["old"], 4.0);
        assert!(!f.session.state.blocked());
        assert!(f.port.log.is_empty());
    }
}

#[test]
fn resetting_damaged_state_guards_saves_until_the_live_alarms_are_reviewed() {
    let mut f = fixture();
    let path = f.session.folders.state.clone();
    let lost = b"{\"shutdowns\":3,";
    fs::write(&path, lost).unwrap();
    restart_for_state(&mut f);
    let recovery = f.session.state_recovery().unwrap();
    fs::write(&path, b"{").unwrap();
    assert!(matches!(
        handle(
            &mut f,
            Request::ConfirmState {
                recovery: recovery.clone()
            }
        )
        .reply
        .first(),
        Some(Event::Failed { .. })
    ));
    fs::write(&path, lost).unwrap();
    assert_eq!(
        handle(&mut f, Request::ConfirmState { recovery }).reply,
        [Event::Done]
    );
    let copy = path.with_added_extension("damaged-1");
    assert_eq!(fs::read(&copy).unwrap(), lost);
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o077, 0);
    f.session.finish(Some(&mut f.port));
    restart_for_state(&mut f);
    sample_report(&mut f, 1, &status_report());
    assert!(matches!(
        handle(&mut f, set("fan8.power", 500)).reply.first(),
        Some(Event::Failed { .. })
    ));
    let recovery = f.session.state_recovery().unwrap();
    let alarm = Setting::FanSpeedAlarm(Fan::from_number(8).unwrap());
    f.port
        .settings
        .set(alarm, 1 - f.port.settings.get(alarm))
        .unwrap();
    assert!(matches!(
        handle(&mut f, Request::ConfirmState { recovery })
            .reply
            .first(),
        Some(Event::Failed { .. })
    ));
    let recovery = f.session.state_recovery().unwrap();
    assert_eq!(
        handle(&mut f, Request::ConfirmState { recovery }).reply,
        [Event::Done]
    );
    assert!(f.port.log.is_empty());
    assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_reset_cannot_drop_the_shutdown_record_if_its_copy_fails() {
    let mut f = fixture();
    let path = f.session.folders.state.clone();
    let lost = b"{\"shutdowns\":3,";
    fs::write(&path, lost).unwrap();
    restart_for_state(&mut f);
    for index in 1..=3 {
        fs::create_dir(path.with_added_extension(format!("damaged-{index}"))).unwrap();
    }
    let recovery = f.session.state_recovery().unwrap();
    assert!(matches!(
        handle(&mut f, Request::ConfirmState { recovery })
            .reply
            .first(),
        Some(Event::Failed { .. })
    ));
    f.session.finish(Some(&mut f.port));
    assert_eq!(fs::read(&path).unwrap(), lost);
    assert!(f.session.state.blocked());
}

#[test]
fn an_inaccessible_state_never_becomes_a_fresh_start_on_retry() {
    let mut f = fixture();
    let path = f.session.folders.state.clone();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    restart_for_state(&mut f);
    assert!(f.session.state.save_durable().is_err());
    assert_eq!(
        f.session.state_recovery(),
        Some(coldplate_ipc::state::Recovery::Inaccessible)
    );
    fs::remove_dir(&path).unwrap();
    assert!(matches!(
        handle(&mut f, Request::ReadState).reply.first(),
        Some(Event::Failed { .. })
    ));
    f.session.keep_state();
    assert!(!path.exists());
    fs::write(&path, r#"{"shutdowns":1}"#).unwrap();
    assert_eq!(handle(&mut f, Request::ReadState).reply, [Event::Done]);
    assert_eq!(f.session.state.stored.shutdowns, 1);
}

#[test]
fn a_guarded_power_action_requires_a_durable_count_after_an_earlier_snapshot() {
    for what in [Power::ShutDown, Power::Restart] {
        let mut f = fixture();
        restart_for_state(&mut f);
        f.session.config.play.actions[0].action = Action::Computer { what };
        f.session.started = Some(1);
        let path = f.session.folders.state.clone();
        let temp = path.with_added_extension("tmp");
        fs::create_dir(&temp).unwrap();
        f.session.run_action(0, 1.0, 2, None, f.start);
        assert!(
            f.done
                .borrow()
                .iter()
                .all(|item| !item.starts_with("power "))
        );
        assert_eq!(f.session.state.stored.shutdowns, 0);
        fs::remove_dir(&temp).unwrap();
        f.session.state.stored.shutdowns = 2;
        f.session.state.touch(f.start);
        f.session
            .state
            .save_if_due(f.start + Duration::from_secs(10))
            .unwrap();
        f.session.run_action(0, 1.0, 3, None, f.start);
        assert!(
            f.done
                .borrow()
                .iter()
                .any(|item| item.starts_with("power "))
        );
        let stored = State::load(Some(path));
        assert_eq!(stored.stored.shutdowns, 3);
        assert_eq!(stored.stored.shutdown_times, [3]);
        restart_for_state(&mut f);
        assert!(f.session.config.service.maintenance);
    }
}

#[test]
fn a_shutdown_action_waits_the_alert_delay_after_the_service_starts() {
    for resumed in [10_008, 10_008 - 3600, 10_008 + 3600] {
        let mut f = fixture();
        let always = graph_of(vec![Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0)]);
        handle(
            &mut f,
            Request::SetActions {
                actions: vec![shutting_down("Always", always)],
            },
        );
        let hold = u64::from(f.session.config.service.wake_hold);
        for second in 0..8 {
            sample_report(&mut f, 10_000 + second, &status_report());
        }
        let due = resumed + hold - 8;
        for time in resumed..due {
            sample_report(&mut f, time, &status_report());
        }
        assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
        sample_report(&mut f, due, &status_report());
        assert_eq!(*f.done.borrow(), ["power ShutDown"]);
    }
}

#[test]
fn after_maintenance_mode_a_shutdown_action_waits_a_minute_whichever_way_the_clock_steps() {
    let water = |f: &mut Fixture, time: u64, hundredths: i16| {
        f.session
            .sample(
                time,
                Some(&status_with_water(hundredths)),
                vec![None; 4],
                Some(&mut f.port),
            )
            .unwrap();
    };
    for resumed in [20_008, 20_008 - 3600, 20_008 + 3600] {
        for warm_after in [MAINTENANCE_HOLD - 9, MAINTENANCE_HOLD - 8] {
            let mut f = fixture();
            let warm = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
            handle(
                &mut f,
                Request::SetActions {
                    actions: vec![shutting_down("Too warm", warm)],
                },
            );
            for time in 19_970..20_000 {
                water(&mut f, time, 3400);
            }
            let mut service = f.session.config.service.clone();
            service.maintenance = true;
            handle(
                &mut f,
                Request::SetService {
                    settings: service.clone(),
                },
            );
            service.maintenance = false;
            handle(&mut f, Request::SetService { settings: service });
            for time in 20_000..20_008 {
                water(&mut f, time, 3400);
            }
            for time in resumed..resumed + warm_after {
                water(&mut f, time, 3400);
            }
            assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
            water(&mut f, resumed + warm_after, 6500);
            let ran = !f.done.borrow().is_empty();
            assert_eq!(
                ran,
                warm_after == MAINTENANCE_HOLD - 8,
                "{resumed} {warm_after}"
            );
        }
    }
}

#[test]
fn a_shutdown_action_does_not_run_on_a_value_never_read_since_the_service_started() {
    for delay in [0, 20] {
        let mut f = fixture();
        let sensor = VirtualSensor {
            id: "water".into(),
            name: "Water".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(vec![reading(2, "octo/sensor1")]),
        };
        handle(
            &mut f,
            Request::SetVirtualSensors {
                sensors: vec![sensor],
            },
        );
        let direct = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
        let through = graph_of(vec![above_60(3, 2), reading(2, "host/virtual/water")]);
        let mut actions = vec![
            shutting_down("Too warm", direct),
            shutting_down("Too warm by the sensor", through),
        ];
        for action in &mut actions {
            action.delay = delay;
        }
        handle(&mut f, Request::SetActions { actions });
        for second in 0..40 {
            f.session
                .sample(1000 + second, None, vec![None; 4], None)
                .unwrap();
        }
        assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());

        let water = |f: &mut Fixture, time: u64, hundredths: i16| {
            f.session
                .sample(
                    time,
                    Some(&status_with_water(hundredths)),
                    vec![None; 4],
                    Some(&mut f.port),
                )
                .unwrap();
        };
        let mut first = 1040;
        if delay == 0 {
            water(&mut f, first, 3400);
            assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
            first += 1;
        }
        let due = first + u64::from(delay);
        for time in first..due {
            water(&mut f, time, 6500);
        }
        assert!(f.done.borrow().is_empty(), "{delay}: {:?}", f.done.borrow());
        water(&mut f, due, 6500);
        assert_eq!(*f.done.borrow(), ["power ShutDown", "power ShutDown"]);
    }
}

fn rule_on_load(profile: u8) -> coldplate_ipc::AutoRule {
    coldplate_ipc::AutoRule {
        profile,
        conditions: vec![coldplate_ipc::RuleCondition::Compare {
            value: "host/cpu/load".into(),
            test: coldplate_ipc::Compare::Greater,
            than: 50.0,
            to: 0.0,
            delay: 0,
            band: 0.0,
            release: 0,
        }],
    }
}

#[test]
fn at_a_start_the_rules_wait_for_a_value_not_yet_read_before_they_load_a_profile() {
    let start = |f: &mut Fixture| {
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[0].actions = vec![device_profile(4)];
        profiles.profiles[1].actions = vec![device_profile(3)];
        profiles.automatic = true;
        profiles.rules = vec![rule_on_load(2)];
        handle(f, Request::SetGlobalProfiles { profiles });
        f.port.log.clear();
    };
    let load = |percent: Option<i64>| vec![None, None, percent, None];

    let mut f = fixture();
    start(&mut f);
    f.session
        .sample(1000, Some(&status_report()), load(None), Some(&mut f.port))
        .unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session
        .sample(
            1001,
            Some(&status_report()),
            load(Some(8000)),
            Some(&mut f.port),
        )
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);

    let mut f = fixture();
    start(&mut f);
    for second in 0..10 {
        f.session
            .sample(
                1000 + second,
                Some(&status_report()),
                load(None),
                Some(&mut f.port),
            )
            .unwrap();
    }
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session
        .sample(1010, Some(&status_report()), load(None), Some(&mut f.port))
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
}

fn status_holding(overrides: &[Override; OVERRIDE_CHANNELS]) -> Vec<u8> {
    let mut report = status_with_water(3400);
    for (index, one) in overrides.iter().enumerate() {
        let at = 0xE5 + 8 * index;
        report[at..at + 2].copy_from_slice(&one.input_offset.to_be_bytes());
        report[at + 2..at + 4].copy_from_slice(&one.output_offset.to_be_bytes());
        report[at + 4..at + 6].copy_from_slice(&one.output_scale.to_be_bytes());
    }
    report
}

#[test]
fn a_refused_override_is_never_sent_even_after_a_restart() {
    for blocked in ["engine.toml", "accounts.json"] {
        let mut f = fixture();
        let path = f.config_path.with_file_name(blocked);
        let automation = f.config_path.with_file_name("automation.json");
        let original = b"{ \"version\": 5, \"overrides\": [] }\n";
        fs::create_dir_all(&path).unwrap();
        fs::write(&automation, original).unwrap();
        let reply = handle(
            &mut f,
            Request::SetOverride {
                fan: 8,
                settings: FanOverride {
                    input_offset: 1.5,
                    ..FanOverride::default()
                },
            },
        );
        assert!(matches!(&reply.reply[..], [Event::Failed { .. }]));
        assert_eq!(fs::read(&automation).unwrap(), original);
        let neutral = status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
        sample_report(&mut f, 1, &neutral);
        assert!(f.port.overrides.is_empty());
        fs::remove_dir(&path).unwrap();

        f.session = Session::new(
            Config::load_or_default(&f.config_path).unwrap(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            f.session.hardware.clone(),
            Box::new(FakeDoer {
                done: Rc::clone(&f.done),
            }),
        );
        f.session.connected(&mut f.port, octo()).unwrap();
        sample_report(&mut f, 2, &neutral);
        assert!(f.port.overrides.is_empty());
    }
}

#[test]
fn an_override_is_sent_when_the_device_holds_something_else() {
    let mut f = fixture();
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    let sample = |f: &mut Fixture, time: u64, held: &[Override; OVERRIDE_CHANNELS]| {
        f.session
            .sample(
                time,
                Some(&status_holding(held)),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
    };
    sample(&mut f, 1, &neutral);
    assert!(f.port.overrides.is_empty());

    let settings = FanOverride {
        input_offset: 1.5,
        output_offset: -10.0,
        output_scale: 1.2,
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetOverride { fan: 8, settings });
    sample(&mut f, 2, &neutral);
    let mut wanted = neutral;
    wanted[7] = Override {
        input_offset: 150,
        output_offset: -1000,
        output_scale: 1200,
    };
    assert_eq!(f.port.overrides, [wanted]);
    sample(&mut f, 3, &wanted);
    assert_eq!(f.port.overrides.len(), 1);
    sample(&mut f, 4, &neutral);
    assert_eq!(f.port.overrides.len(), 2);

    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings: FanOverride::default(),
        },
    );
    sample(&mut f, 5, &wanted);
    assert_eq!(f.port.overrides.last(), Some(&neutral));

    for settings in [
        FanOverride {
            output_scale: -1.0,
            ..FanOverride::default()
        },
        FanOverride {
            input_offset: f64::NAN,
            ..FanOverride::default()
        },
    ] {
        let refused = handle(&mut f, Request::SetOverride { fan: 8, settings });
        assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
    }
}

fn wanting_an_override_on_fan_8(firmware: u16) -> Fixture {
    let mut f = fixture();
    let settings = FanOverride {
        input_offset: 1.5,
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetOverride { fan: 8, settings });
    f.session.device.as_mut().unwrap().info.firmware = firmware;
    let neutral = status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
    for time in 1..=3 {
        f.session
            .sample(time, Some(&neutral), vec![None; 4], Some(&mut f.port))
            .unwrap();
    }
    f
}

#[test]
fn no_override_packet_goes_to_an_octo_below_firmware_1017() {
    let f = wanting_an_override_on_fan_8(1016);
    assert!(f.port.overrides.is_empty());
    let f = wanting_an_override_on_fan_8(1017);
    assert_eq!(f.port.overrides.len(), 3);
}

fn with_firmware(firmware: u16) -> Vec<u8> {
    let mut report = before_restart();
    report[FIRMWARE_OFFSET..FIRMWARE_OFFSET + 2].copy_from_slice(&firmware.to_be_bytes());
    report
}

fn fed_and_overridden(f: &mut Fixture) {
    feed(f, 1, "hwmon/cpu/temp1");
    let settings = FanOverride {
        input_offset: 1.5,
        ..FanOverride::default()
    };
    handle(f, Request::SetOverride { fan: 8, settings });
    f.port.log.clear();
    f.port.sent.clear();
    f.port.overrides.clear();
}

#[test]
fn buffered_reports_feed_once_and_still_check_each_firmware() {
    let mut f = fixture();
    fed_and_overridden(&mut f);
    let mut latest = None;
    let fresh = later(&before_restart(), 2, None);
    for report in [before_restart(), with_firmware(1), fresh.clone()] {
        f.session.keep_latest_status(&mut latest, report).unwrap();
    }
    assert_eq!(latest.as_ref(), Some(&fresh));
    sample_report(&mut f, 1, &latest.take().unwrap());
    assert_eq!(f.port.sent.len(), 1);
    for _ in 0..3 {
        f.session
            .keep_latest_status(&mut latest, with_firmware(1))
            .unwrap();
    }
    let result = f.session.keep_latest_status(&mut latest, fresh);
    assert!(matches!(result, Err(DeviceError::NotRunning(_))));
    assert_eq!(f.port.sent.len(), 1);
}

#[test]
fn two_status_reports_without_a_running_firmware_send_nothing_and_a_third_lets_go() {
    let mut f = fixture();
    fed_and_overridden(&mut f);
    let odd = with_firmware(1);
    sample_report(&mut f, 1, &odd);
    sample_report(&mut f, 2, &with_firmware(0));
    assert!(f.port.log.is_empty());
    assert!(f.port.sent.is_empty());
    assert!(f.port.overrides.is_empty());
    let third = f
        .session
        .sample(3, Some(&odd), Vec::new(), Some(&mut f.port));
    assert!(matches!(third, Err(DeviceError::NotRunning(_))));
    assert!(f.port.sent.is_empty() && f.port.overrides.is_empty());
    sample_report(&mut f, 4, &before_restart());
    assert!(!f.port.sent.is_empty());
}

#[test]
fn after_one_odd_status_report_no_save_or_setting_goes_out_until_a_running_one() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port.log.clear();
    sample_report(&mut f, 1, &with_firmware(1));
    let due = f.start + SAVE_DELAY;
    f.session.tick(Some(&mut f.port), due).unwrap();
    f.session
        .handle(set("fan8.power", 600), Some(&mut f.port), due);
    f.session.save_now(&mut f.port).unwrap();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty());
    assert_eq!(fan8_power(&f.port), 500);
    sample_report(&mut f, 2, &before_restart());
    f.session.tick(Some(&mut f.port), due).unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_device_whose_query_shows_no_running_firmware_is_not_touched() {
    let mut f = fixture();
    for firmware in [1, 999] {
        let mut port = FakePort::new();
        let info = DeviceInfo { firmware, ..octo() };
        let connected = f.session.connected(&mut port, info);
        assert!(matches!(connected, Err(DeviceError::NotRunning(_))));
        assert!(port.log.is_empty() && port.looked.is_empty());
        assert!(port.sent.is_empty() && port.overrides.is_empty());
    }
}

#[test]
fn a_strip_override_scales_its_brightness_as_recorded() {
    let mut f = fixture();
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    let sample = |f: &mut Fixture, time: u64, held: &[Override; OVERRIDE_CHANNELS]| {
        f.session
            .sample(
                time,
                Some(&status_holding(held)),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
    };
    let mut wanted = neutral;
    let settings = FanOverride {
        input_offset: 5.0,
        output_offset: 5.0,
        output_scale: 0.5,
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetStripOverride { strip: 2, settings });
    sample(&mut f, 1, &neutral);
    wanted[9].output_scale = 500;
    assert_eq!(f.port.overrides.last(), Some(&wanted));

    let refused = handle(
        &mut f,
        Request::SetStripOverride {
            strip: 0,
            settings: FanOverride::default(),
        },
    );
    assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
}

#[test]
fn an_override_from_a_percentage_scales_by_its_share() {
    let mut f = fixture();
    let mut level = input("inv");
    level.decimals = 1;
    handle(
        &mut f,
        Request::SetInputs {
            inputs: vec![level],
        },
    );
    handle(
        &mut f,
        Request::SetInput {
            id: "inv".into(),
            value: 20.8,
        },
    );
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/inv".into(),
        output_source: "host/input/inv".into(),
        scale_source: "host/input/inv".into(),
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetOverride { fan: 8, settings });
    let strip = FanOverride {
        linked: true,
        scale_source: "host/input/inv".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetStripOverride {
            strip: 1,
            settings: strip,
        },
    );
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    f.session
        .sample(
            1,
            Some(&status_holding(&neutral)),
            vec![Some(6550); 4],
            Some(&mut f.port),
        )
        .unwrap();
    let sent = f.port.overrides.last().expect("the override was sent");
    assert_eq!(
        sent[7],
        Override {
            input_offset: 2080,
            output_offset: 2080,
            output_scale: 208
        }
    );
    assert_eq!(
        sent[8],
        Override {
            output_scale: 208,
            ..Override::NONE
        }
    );
}

#[test]
fn a_linked_override_is_held_to_the_typed_ranges() {
    let mut f = fixture();
    let mut big = input("big");
    big.unit = Unit::Number;
    big.minimum = -1000.0;
    big.maximum = 1000.0;
    handle(&mut f, Request::SetInputs { inputs: vec![big] });
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/big".into(),
        output_source: "host/input/big".into(),
        scale_source: "host/input/big".into(),
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetOverride { fan: 8, settings });
    let strip = FanOverride {
        linked: true,
        scale_source: "host/input/big".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetStripOverride {
            strip: 1,
            settings: strip,
        },
    );
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    for (time, value, offset, scale) in [(1, 500.0, 10_000, 10_000), (2, -500.0, -10_000, 0)] {
        handle(
            &mut f,
            Request::SetInput {
                id: "big".into(),
                value,
            },
        );
        f.session
            .sample(
                time,
                Some(&status_holding(&neutral)),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
        let sent = f.port.overrides.last().expect("the override was sent");
        assert_eq!(
            sent[7],
            Override {
                input_offset: offset,
                output_offset: offset,
                output_scale: scale
            }
        );
        assert_eq!(
            sent[8],
            Override {
                output_scale: scale,
                ..Override::NONE
            }
        );
    }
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

fn sample_change(f: &mut Fixture, time: u64, report: &[u8]) -> Vec<Event> {
    let held = sample_report(f, time, report);
    assert_eq!(notice_in(&held), None, "one report is not enough");
    sample_report(f, time, &later(report, 1, None))
}

fn remote_fixture() -> Fixture {
    let mut f = fixture();
    f.session.set_mark(Some("demo".into()));
    let mut settings = coldplate_ipc::HomeAssistantSwitches {
        on: true,
        ..Default::default()
    };
    settings.access.control = true;
    settings.access.values = true;
    settings
        .access
        .sources
        .push(coldplate_ipc::assistant::RemoteValue {
            id: "room".into(),
            name: "Room".into(),
            unit: Unit::Celsius,
            min_hundredths: -2000,
            max_hundredths: 6000,
            age: 10,
        });
    assert_eq!(
        handle(&mut f, Request::SetHomeAssistant { settings }).reply,
        vec![Event::Done]
    );
    f
}

fn assistant_command(f: &mut Fixture, command: serde_json::Value) -> serde_json::Value {
    let (_, reply) = f.session.apply_home_assistant(
        serde_json::from_value(command).unwrap(),
        Some(&mut f.port),
        f.start,
    );
    serde_json::from_str(&reply).unwrap()
}

#[test]
fn a_remote_reading_expires_through_two_virtual_sensors_even_with_fallbacks() {
    let mut f = remote_fixture();
    let sensors = [("one", "host/remote/room"), ("two", "host/virtual/one")]
        .map(|(id, source)| VirtualSensor {
            id: id.into(),
            name: id.into(),
            active: true,
            unit: Unit::Celsius,
            keep: true,
            graph: graph_of(vec![reading(2, source)]),
        })
        .to_vec();
    assert_eq!(
        handle(&mut f, Request::SetVirtualSensors { sensors }).reply,
        vec![Event::Done]
    );
    assert_eq!(feed(&mut f, 1, "virtual/two").reply, vec![Event::Done]);
    let packet = |f: &mut Fixture, time| {
        f.session
            .sample(time, Some(&status_report()), vec![], Some(&mut f.port))
            .unwrap();
        f.port.sent.last().unwrap()[0]
    };
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
    for invalid in [
        serde_json::json!({"value":23,"unit":"percent"}),
        serde_json::json!({"value":1000,"unit":"celsius"}),
    ] {
        let mut bad = value.clone();
        bad["values"]["host/remote/room"] = invalid;
        assert_eq!(assistant_command(&mut f, bad)["ok"], false);
    }
    assert_eq!(assistant_command(&mut f, value.clone())["ok"], true);
    assert_eq!(assistant_command(&mut f, value.clone())["ok"], false);
    assert_eq!(
        packet(&mut f, 1),
        Some(SoftwareSensorValue::Temperature(Temperature(2150)))
    );
    f.session.woke();
    assert_eq!(packet(&mut f, 2), None);
    f.start += Duration::from_secs(2);
    assert_eq!(assistant_command(&mut f, value.clone())["ok"], true);
    assert_eq!(packet(&mut f, 20), None);
    f.start -= Duration::from_secs(20);
    f.session.assistant.last.clear();
    assert_eq!(assistant_command(&mut f, value)["ok"], true);
    assert_eq!(packet(&mut f, 21), None);
}

#[test]
fn no_remote_software_sensor_can_drive_a_pump_or_a_fan_it_follows() {
    let mut f = remote_fixture();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    let fan = Fan::from_number(3).unwrap();
    assert_eq!(feed(&mut f, 1, "remote/room").reply, vec![Event::Done]);
    let mut report = f.port.settings.clone();
    report.set_mode(pump(), FanMode::Follows(fan)).unwrap();
    report.set_mode(fan, FanMode::Curve).unwrap();
    report
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    report.set(Setting::HoldMinimumPower(fan), 1).unwrap();
    report.set(Setting::MinimumPower(fan), 3000).unwrap();
    report.set(Setting::MaximumPower(fan), 10000).unwrap();
    report.set(Setting::FallbackPower(fan), 10000).unwrap();
    let before = f.port.settings.clone();
    let outcome = handle(
        &mut f,
        Request::WriteSettings {
            report: hex::encode(report.as_report()),
        },
    );
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    assert_eq!(before, f.port.settings);
}

#[test]
fn an_external_change_cannot_pass_a_remote_temperature_to_a_pump_even_after_unbinding() {
    let mut f = remote_fixture();
    assert_eq!(feed(&mut f, 1, "remote/room").reply, vec![Event::Done]);
    let fan = Fan::from_number(8).unwrap();
    let mut report = f.port.settings.clone();
    report.set_mode(fan, FanMode::Curve).unwrap();
    report
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    report.set(Setting::MaximumPower(fan), 10000).unwrap();
    report.set(Setting::FallbackPower(fan), 0).unwrap();
    for point in coldplate_proto::octo::CurvePoint::all() {
        let n = point.index() as i32;
        report
            .set(Setting::CurveTemperature(fan, point), 2000 + 100 * n)
            .unwrap();
        report
            .set(Setting::CurvePower(fan, point), 1000 + 600 * n)
            .unwrap();
    }
    let take = |f: &mut Fixture, time| {
        f.session
            .sample(time, Some(&status_report()), vec![], Some(&mut f.port))
            .unwrap();
        f.port.sent.last().unwrap()[0]
    };
    let set = |f: &mut Fixture, s: &Settings| {
        f.port.settings = s.clone();
        f.session.device.as_mut().unwrap().settings = s.clone();
    };
    let holding = Some(SoftwareSensorValue::Temperature(Temperature(3500)));
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, value.clone())["ok"], true);
    set(&mut f, &report);
    assert_eq!(take(&mut f, 1), holding);
    assert_eq!(assistant_command(&mut f, value)["ok"], false);
    assert_eq!(
        handle(
            &mut f,
            Request::MarkPump {
                fan: 8,
                pump: Some(true)
            }
        )
        .reply,
        vec![Event::Done]
    );
    assert_eq!(take(&mut f, 2), holding);
    assert_eq!(
        handle(
            &mut f,
            Request::SetHomeAssistant {
                settings: Default::default()
            }
        )
        .reply,
        vec![Event::Done]
    );
    assert_eq!(
        handle(
            &mut f,
            Request::SetSoftwareSensor {
                sensor: 1,
                source: None
            }
        )
        .reply,
        vec![Event::Done]
    );
    f.session.config.service.safe_mode = true;
    assert_eq!(take(&mut f, 3), holding);
    let other = Fan::from_number(3).unwrap();
    report.set_mode(other, FanMode::TargetTemperature).unwrap();
    report
        .set(Setting::Source(other), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    report.set(Setting::FactorP(other), 1000).unwrap();
    set(&mut f, &report);
    assert_eq!(take(&mut f, 4), None);
    report.set_mode(other, FanMode::PowerPreset).unwrap();
    set(&mut f, &report);
    assert_eq!(take(&mut f, 5), holding);
    report.set_mode(fan, FanMode::PowerPreset).unwrap();
    set(&mut f, &report);
    assert_eq!(take(&mut f, 6), None);
    assert!(!f.session.feeds_software_sensors());
}

#[test]
fn a_remote_profile_cannot_change_a_pump_or_an_alarm_or_keep_the_start_profile() {
    let mut f = remote_fixture();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(&mut f, Request::SaveProfile { profile: 1 });
    let mut target = f.port.settings.clone();
    let fan = Fan::from_number(8).unwrap();
    target.set(Setting::PowerPreset(fan), 2500).unwrap();
    let store = |f: &Fixture, report: &Settings| {
        f.session
            .device
            .as_ref()
            .unwrap()
            .profiles
            .save(2, report.as_report())
            .unwrap()
    };
    store(&f, &target);
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(2)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    let mark = f
        .session
        .config
        .accounts
        .home_assistant
        .get_mut("demo")
        .unwrap();
    mark.access.profiles.insert(2);
    let load = |f: &mut Fixture| {
        assistant_command(
            f,
            serde_json::json!({"do":"load-profile","seen":1,"profile":2}),
        )
    };
    let before = f.port.settings.clone();
    assert_eq!(load(&mut f)["code"], "not-settled");
    f.session
        .sample(1, Some(&status_report()), vec![], Some(&mut f.port))
        .unwrap();
    f.session.reading.0 = Status::parse(&status_with_alarms(1, 1)).ok();
    assert_eq!(load(&mut f)["code"], "not-settled");
    f.session.reading.0 = Status::parse(&status_report()).ok();
    for setting in [Setting::PowerPreset(pump()), Setting::FanSpeedAlarm(fan)] {
        let mut bad = target.clone();
        bad.set(setting, 1).unwrap();
        store(&f, &bad);
        assert_eq!(load(&mut f)["ok"], false);
        assert_eq!(f.port.settings, before);
    }
    store(&f, &target);
    let start = f.session.state.stored.profile;
    let result = load(&mut f);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(f.session.state.stored.profile, start);
    assert_eq!(fan8_power(&f.port), 2500);
}

fn pump() -> Fan {
    Fan::from_number(7).unwrap()
}

fn pump_kept_in_profile_1(f: &mut Fixture) -> Settings {
    handle(
        f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    preset_kept_in_profile_1(f)
}

fn preset_kept_in_profile_1(f: &mut Fixture) -> Settings {
    handle(f, set("fan7.mode", 0));
    handle(f, set("fan7.power", 3000));
    handle(f, Request::SaveProfile { profile: 1 });
    let mut older = f.port.settings.clone();
    let fan = pump();
    older.set_mode(fan, FanMode::Curve).unwrap();
    older.set(Setting::MinimumPower(fan), 300).unwrap();
    older.set(Setting::MaximumPower(fan), 10_000).unwrap();
    older.set(Setting::FallbackPower(fan), 10_000).unwrap();
    for point in coldplate_proto::octo::CurvePoint::all() {
        let at = point.index() as i32;
        older
            .set(Setting::CurvePower(fan, point), 500 + 8500 * at / 15)
            .unwrap();
    }
    older
}

fn notice_in(events: &[Event]) -> Option<Option<ChangedNotice>> {
    events.iter().find_map(|event| match event {
        Event::DeviceChanged { notice } => Some(notice.clone()),
        _ => None,
    })
}

#[test]
fn a_device_that_started_again_with_other_settings_than_its_profile_is_asked_about() {
    let mut f = fixture();
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    assert!(f.done.borrow().is_empty());

    f.port.settings = older;
    let writes = f.port.log.len();
    let events = sample_change(&mut f, 3, &after_restart());
    assert_eq!(f.port.log.len(), writes);
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert!(notice.restarted);
    assert_eq!(notice.profile, 1);
    assert_eq!(
        notice.pumps,
        [coldplate_ipc::PumpFloor {
            fan: 7,
            lowest: 0,
            kept: 3000,
        }]
    );
    let done = f.done.borrow().clone();
    assert_eq!(done.len(), 1, "{done:?}");
    let events = sample_report(&mut f, 4, &later(&after_restart(), 1, None));
    assert_eq!(notice_in(&events), None);
    assert_eq!(f.done.borrow().len(), 1);

    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(notice_in(&outcome.broadcast), Some(None));
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    assert_eq!(f.port.settings.mode(pump()), FanMode::PowerPreset);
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

fn pump_marks_in(events: &[Event]) -> Option<Vec<Option<bool>>> {
    events.iter().find_map(|event| match event {
        Event::PumpMarks { marks } => Some(marks.clone()),
        _ => None,
    })
}

#[test]
fn a_pump_known_by_its_name_stays_one_when_the_device_comes_back_with_other_names() {
    let mut f = fixture();
    f.port
        .names
        .set(NameSlot::Fan(pump()), "Loop pump")
        .unwrap();
    connect_again(&mut f);
    let older = preset_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());

    f.port.settings = older;
    f.port.names.set(NameSlot::Fan(pump()), "Fan 7").unwrap();
    let fan = |number| Fan::from_number(number).unwrap();
    f.port.names.set(NameSlot::Fan(fan(5)), "Pump 2").unwrap();
    let events = sample_change(&mut f, 2, &after_restart());
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert_eq!(
        notice.pumps,
        [coldplate_ipc::PumpFloor {
            fan: 7,
            lowest: 0,
            kept: 3000,
        }]
    );
    assert_eq!(pump_marks_in(&events).unwrap()[4], Some(true));

    f.session.device.as_mut().unwrap().save_at = None;
    f.port.names.set(NameSlot::Fan(fan(3)), "Pump 3").unwrap();
    let events = f.session.refresh(&mut f.port).unwrap();
    assert_eq!(pump_marks_in(&events).unwrap()[2], Some(true));
}

#[test]
fn an_output_switched_off_as_a_pump_stays_off_when_the_device_is_opened_again() {
    let mut f = fixture();
    f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
    connect_again(&mut f);
    handle(
        &mut f,
        Request::MarkPump {
            fan: 7,
            pump: Some(false),
        },
    );

    let outcome = handle(&mut f, Request::MarkPump { fan: 7, pump: None });
    assert_eq!(pump_marks_in(&outcome.broadcast).unwrap()[6], Some(true));
}

#[test]
fn a_restart_puts_no_profile_back_when_the_choice_is_nothing() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::Nothing;
    handle(&mut f, Request::SetService { settings: service });
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.port.settings = older.clone();
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings, older);
}

fn stored(f: &Fixture, profile: u8) -> Settings {
    let device = f.session.device.as_ref().unwrap();
    Settings::from_report(&device.profiles.load(profile).unwrap().unwrap()).unwrap()
}

#[test]
fn a_change_not_saved_by_hand_comes_back_when_the_device_starts_with_older_settings() {
    let mut f = fixture();
    let first = f.port.settings.clone();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(&mut f, set("fan7.mode", 0));
    handle(&mut f, set("fan7.power", 3000));
    assert_eq!(stored(&f, 1), f.port.settings);
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));

    f.port.settings = first;
    let events = sample_change(&mut f, 3, &after_restart());
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert_eq!(notice.profile, 1);
    assert_eq!(
        notice.pumps,
        [coldplate_ipc::PumpFloor {
            fan: 7,
            lowest: 0,
            kept: 3000,
        }]
    );
    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_change_goes_into_the_active_profile_only_while_the_device_holds_it() {
    let mut f = fixture();
    let fan8 = Setting::PowerPreset(Fan::from_number(8).unwrap());
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 500));
    let in_2 = stored(&f, 2);
    assert_eq!(stored(&f, 1).get(fan8), 500);
    assert_eq!(in_2.get(fan8), 0);

    handle(&mut f, set("profile", 3));
    assert_eq!(stored(&f, 1).get(fan8), 500);
    assert_eq!(stored(&f, 3).get(fan8), 0);
    handle(&mut f, set("fan8.power", 600));
    assert_eq!(
        stored(&f, 3).get(fan8),
        0,
        "profile 3 was not on the device"
    );

    handle(
        &mut f,
        Request::SwitchProfile {
            profile: 2,
            alarm_now: false,
        },
    );
    assert_eq!(stored(&f, 2), in_2);
    let mut theirs = f.port.settings.clone();
    theirs.set(Setting::PowerPreset(pump()), 2000).unwrap();
    f.port.settings = theirs.clone();
    sample_change(
        &mut f,
        2,
        &later(&before_restart(), 2, Some(theirs.checksum())),
    );
    handle(&mut f, set("fan8.power", 700));
    assert_eq!(fan8_power(&f.port), 700);
    assert_eq!(stored(&f, 2), in_2, "settings from elsewhere stay out");
}

#[test]
fn an_import_goes_into_the_active_profile_and_a_forgotten_alarm_stays_on_in_it() {
    let mut f = fan8_alarm_raised_earlier();
    let (settings, names) = backup(&f);
    let request = import(&f, &settings, Some(&names));
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(stored(&f, 1), settings);

    let start = f.start;
    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    assert_eq!(stored(&f, 1), settings);
    handle(&mut f, set("fan8.power", 900));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(stored(&f, 1), f.port.settings);
}

#[test]
fn a_profile_put_back_is_written_even_when_it_acts_on_the_signal_output_at_once() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    handle(&mut f, set("alarm.signal-output", 1));
    handle(&mut f, set("alarm.flow.limit", 1000));
    handle(&mut f, set("alarm.flow", 1));
    let mut older = preset_kept_in_profile_1(&mut f);
    older.set(Setting::FlowAlarm, 0).unwrap();
    sample_report(&mut f, 1, &before_restart());
    f.port.settings = older;
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings.get(Setting::FlowAlarm), 1);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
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

fn heard(left: f64, right: f64, both: f64) -> crate::audio::Frame {
    let peak = |decibels: f64| 10f64.powf(decibels / 20.0);
    crate::audio::Frame {
        left: peak(left),
        right: peak(right),
        both: peak(both),
        bands: [-120.0; 24],
    }
}

fn send_sound_at(f: &mut Fixture, frame: &crate::audio::Frame, millis: u64) {
    let now = f.start + Duration::from_millis(millis);
    f.session.send_sound(Some((frame, now)), &mut f.port, now);
}

#[test]
fn each_sound_controller_gets_the_level_of_its_source_in_its_slot_every_32_ms() {
    let mut f = fixture();
    listening(
        &mut f,
        &[
            (1, Effect::SoundBars),
            (2, Effect::SoundFlash),
            (3, Effect::RotatingRainbow),
            (4, Effect::SoundSlider),
            (12, Effect::SoundShift),
        ],
    );
    for (led, source) in [
        (2, SoundSource::Left),
        (4, SoundSource::None),
        (12, SoundSource::Right),
    ] {
        let outcome = handle(&mut f, Request::SetSoundSource { led, source });
        assert_eq!(outcome.reply, [Event::Done]);
    }
    let frame = heard(-5.2034, -12.474, -11.224);
    send_sound_at(&mut f, &frame, 0);
    send_sound_at(&mut f, &frame, 20);
    send_sound_at(&mut f, &frame, 32);
    assert_eq!(f.port.sound.len(), 2);
    for packet in &f.port.sound {
        assert_eq!(packet[0], [191, 0, 0, 0]);
        assert!(packet[1][0] > 0);
        assert_eq!(packet[1][1..], [0; 3]);
        assert_eq!(packet[2..11], [[0; 4]; 9]);
        assert!(packet[11][0] > 0);
        assert_eq!(packet[11][1..], [184, 0, 0]);
    }

    let saved = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(saved.sound_sources, f.session.config.sound_sources);

    let old = std::fs::read_to_string(&f.config_path).unwrap();
    let legacy = old.replace(r#"["left", "none", "none", "none"]"#, r#""left""#);
    assert_ne!(old, legacy);
    std::fs::write(&f.config_path, legacy).unwrap();
    f.session.config = Config::load_or_default(&f.config_path).unwrap();
    send_sound_at(&mut f, &frame, 64);
    assert_eq!(f.port.sound[2][1][1..], [0; 3]);
    assert!(f.port.sound[2][1][0] > 0);
}

#[test]
fn sound_inputs_follow_the_recorded_order_and_hidden_ones_cannot_leak_into_shift_or_bars() {
    let mut f = fixture();
    listening(
        &mut f,
        &[
            (1, Effect::SoundFlash),
            (2, Effect::SoundSlider),
            (3, Effect::SoundShift),
        ],
    );
    use SoundSource::{Filter, Left, Right};
    for (led, slot, source) in [
        (1, 0, Left),
        (1, 1, Right),
        (1, 2, Filter(10)),
        (1, 3, Filter(12)),
        (2, 0, Filter(12)),
        (2, 1, Filter(10)),
        (2, 2, Right),
        (2, 3, Left),
        (3, 0, Right),
        (3, 2, Left),
    ] {
        let outcome = handle(&mut f, Request::SetSoundInput { led, slot, source });
        assert_eq!(outcome.reply, [Event::Done]);
    }
    let saved = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(saved.sound_sources, f.session.config.sound_sources);
    let mut frame = heard(-5.2034, -200.0, -11.224);
    frame.bands[0] = -11.5;
    for n in 0..=100 {
        send_sound_at(&mut f, &frame, 32 * n);
    }
    let first = f.port.sound.first().unwrap();
    assert_eq!(first[0][2], 255);
    assert_eq!(first[1][1], 255);
    let last = f.port.sound.last().unwrap();
    assert_eq!(
        last[..3],
        [[255, 0, 0, 0], [0, 0, 0, 255], [0, 0, 255, 225]]
    );

    listening(&mut f, &[(1, Effect::SoundShift)]);
    frame.right = frame.left;
    send_sound_at(&mut f, &frame, 3232);
    assert_eq!(f.port.sound.last().unwrap()[0], [255, 225, 0, 214]);
    for slot in [1, 3, 255] {
        let outcome = handle(
            &mut f,
            Request::SetSoundInput {
                led: 1,
                slot,
                source: Right,
            },
        );
        assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    }
    listening(&mut f, &[(1, Effect::SoundBars)]);
    send_sound_at(&mut f, &frame, 3264);
    assert_eq!(f.port.sound.last().unwrap()[0], [225, 0, 0, 0]);
}

#[test]
fn silence_sends_49_zero_packets_then_one_every_620_ms_until_sound_returns() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::SoundBars)]);
    let loud = heard(-5.2034, -5.2034, -5.2034);
    let silent = heard(-200.0, -200.0, -200.0);
    send_sound_at(&mut f, &loud, 0);
    for packet in 1..=49 {
        send_sound_at(&mut f, &silent, packet * 32);
    }
    send_sound_at(&mut f, &silent, 50 * 32);
    send_sound_at(&mut f, &silent, 49 * 32 + 619);
    assert_eq!(f.port.sound.len(), 50);
    send_sound_at(&mut f, &silent, 49 * 32 + 620);
    assert_eq!(f.port.sound.len(), 51);
    assert!(
        f.port.sound[1..]
            .iter()
            .all(|levels| *levels == [[0; 4]; 12])
    );

    send_sound_at(&mut f, &loud, 49 * 32 + 700);
    assert_eq!(f.port.sound.len(), 52);
    assert_eq!(f.port.sound[51][0][0], 225);
}

#[test]
fn a_failed_sound_packet_waits_before_retrying_and_does_not_prevent_a_save_at_sleep() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::SoundBars)]);
    let loud = heard(-5.2034, -5.2034, -5.2034);
    f.port.fail_lighting = true;
    send_sound_at(&mut f, &loud, 0);
    send_sound_at(&mut f, &loud, 4999);
    assert_eq!(f.port.sound.len(), 1);
    assert_eq!(
        f.session.sound_due(),
        Some(f.start + Duration::from_secs(5))
    );
    f.port.fail_lighting = false;
    send_sound_at(&mut f, &loud, 5000);
    assert_eq!(f.port.sound.len(), 2);
    assert_eq!(f.port.sound[1][0][0], 225);
    f.port.fail_lighting = true;
    handle(&mut f, set("fan8.power", 500));
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.sound[2], [[0; 4]; LedController::COUNT]);
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn an_import_restore_or_profile_can_select_screen_lighting_but_cannot_start_its_packets() {
    for restore in [false, true] {
        let mut f = fixture();
        let led = LedController::from_number(1).unwrap();
        let mut settings = f.port.settings.clone();
        settings
            .set(Setting::Led(led, LedField::LedCount), 15)
            .unwrap();
        settings
            .set(
                Setting::Led(led, LedField::Effect),
                i32::from(Effect::Ambient.code()),
            )
            .unwrap();
        let request = if restore {
            reviewed(
                &f,
                Change::Restore {
                    settings: hex::encode(settings.as_report()),
                    force: false,
                    alarm_now: false,
                },
            )
        } else {
            import(&f, &settings, None)
        };
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        assert_eq!(f.port.settings, settings);
        assert!(f.session.screen_due().is_none());
        assert_eq!(
            handle(&mut f, Request::ShareScreen { on: true }).reply,
            [Event::Done]
        );
        assert!(f.session.screen_due().is_some());
        switch_to(&mut f, 2);
        assert!(f.session.screen_due().is_none());
        switch_to(&mut f, 1);
        assert_eq!(f.port.settings, settings);
        assert!(f.session.screen_due().is_none());
        assert!(f.port.screen.is_empty());
    }
}

#[test]
fn screen_packets_require_sharing_and_stop_after_a_rejected_packet_or_sleep() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::Ambient), (7, Effect::Ambient)]);
    let now = Instant::now() + Duration::from_secs(2);
    f.session.send_screen(&mut f.port, now);
    assert!(f.port.screen.is_empty());
    handle(&mut f, Request::ShareScreen { on: true });
    let white = vec![255; 240 * 80 * 3];
    f.session.screen.frame(240, 80, &white);
    for step in 0..20 {
        let at = now + Duration::from_millis(32 * step);
        f.session.send_screen(&mut f.port, at);
        f.session
            .send_screen(&mut f.port, at + Duration::from_millis(31));
    }
    assert_eq!(f.port.screen.len(), 40);
    assert!(
        f.port.screen[..2]
            .iter()
            .all(|frame| frame[4..] == [0; 360])
    );
    assert_eq!(&f.port.screen[38][..8], &[11, 0, 15, 0, 0, 216, 254, 160]);
    assert_eq!(f.port.screen[39][1], 6);
    f.port.fail_lighting = true;
    f.session
        .send_screen(&mut f.port, now + Duration::from_secs(1));
    f.session
        .send_screen(&mut f.port, now + Duration::from_secs(2));
    assert_eq!(f.port.screen.len(), 41);
    assert!(f.session.has_device());
    assert!(f.session.screen_due().is_none());
    handle(&mut f, Request::ShareScreen { on: true });
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::ScreenLighting { sharing: false, .. }))
    );
    f.session.woke();
    assert!(f.session.screen_due().is_none());
    assert!(f.port.log.is_empty());
}

#[test]
fn screen_area_maps_an_edge_in_reverse_and_never_writes_settings() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::Ambient)]);
    let area = coldplate_ipc::ScreenArea {
        reverse: true,
        brightness: 500,
        ..Default::default()
    };
    handle(&mut f, Request::SetScreenArea { led: 1, area });
    handle(&mut f, Request::ShareScreen { on: true });
    let mut pixels = vec![0; 120 * 80 * 3];
    for row in pixels.as_chunks_mut::<360>().0.iter_mut().take(8) {
        row[..24].fill(255);
    }
    let now = Instant::now() + Duration::from_secs(2);
    f.session.screen.frame(120, 80, &pixels);
    for step in 0..20 {
        f.session
            .send_screen(&mut f.port, now + Duration::from_millis(step * 32));
    }
    let last = f.port.screen.last().unwrap();
    assert_eq!(&last[4..60], &[0; 56]);
    assert_eq!(&last[60..64], &[0, 54, 58, 46]);
    listening(&mut f, &[(1, Effect::SoundBars)]);
    f.session
        .send_screen(&mut f.port, now + Duration::from_secs(1));
    assert!(f.session.screen_due().is_none());
    assert_eq!(f.port.screen.len(), 20);
    assert!(f.port.log.is_empty());
}

#[test]
fn sound_heard_too_long_ago_sends_silence() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::SoundBars)]);
    let loud = heard(-5.2034, -5.2034, -5.2034);
    let then = f.start;
    let now = then + Duration::from_millis(300);
    f.session.send_sound(Some((&loud, then)), &mut f.port, now);
    assert_eq!(f.port.sound, [[[0; 4]; LedController::COUNT]]);
}

#[test]
fn letting_go_of_sound_sends_one_zero_packet_and_none_without_a_sound_effect() {
    let mut f = fixture();
    let loud = heard(-5.2034, -5.2034, -5.2034);
    listening(&mut f, &[(1, Effect::RotatingRainbow)]);
    send_sound_at(&mut f, &loud, 0);
    assert!(f.port.sound.is_empty());

    listening(&mut f, &[(1, Effect::SoundBars)]);
    send_sound_at(&mut f, &loud, 0);
    let mut service = f.session.config.service.clone();
    service.audio.enabled = false;
    handle(&mut f, Request::SetService { settings: service });
    send_sound_at(&mut f, &loud, 32);
    send_sound_at(&mut f, &loud, 64);
    assert_eq!(f.port.sound.len(), 2);
    assert_eq!(f.port.sound[1], [[0; 4]; LedController::COUNT]);

    listening(&mut f, &[(1, Effect::SoundBars)]);
    send_sound_at(&mut f, &loud, 96);
    f.session.finish(Some(&mut f.port));
    assert_eq!(f.port.sound.len(), 4);
    assert_eq!(f.port.sound[3], [[0; 4]; LedController::COUNT]);
}

#[test]
fn a_profile_put_back_is_kept_when_the_device_is_opened_afresh() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    f.port.settings = older;
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    assert!(f.session.take_reopen());
    let put_back = f.port.settings.checksum();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["save"]);
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, Some(put_back)));
    assert_eq!(notice_in(&events), None);
}

#[test]
fn a_restart_whose_settings_cannot_be_read_is_seen_once_the_device_is_back() {
    let mut f = fixture();
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.port.settings = older;
    f.port.fail_reads = true;
    sample_report(&mut f, 2, &after_restart());
    let failed = f.session.sample(
        2,
        Some(&later(&after_restart(), 1, None)),
        vec![Some(4000); 4],
        Some(&mut f.port),
    );
    assert!(failed.is_err());
    f.session.disconnected();
    f.port.fail_reads = false;
    f.session.connected(&mut f.port, octo()).unwrap();
    let events = sample_change(&mut f, 3, &later(&after_restart(), 2, None));
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert!(notice.restarted);
}

#[test]
fn a_profile_is_put_back_three_times_in_ten_minutes_and_then_asked_about() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    for round in 1..=4u32 {
        let mut theirs = f.port.settings.clone();
        theirs
            .set(Setting::PowerPreset(pump()), 1000 + 100 * round as i32)
            .unwrap();
        f.port.settings = theirs.clone();
        let events = sample_change(
            &mut f,
            u64::from(round) + 1,
            &later(&before_restart(), 2 * round, Some(theirs.checksum())),
        );
        if round <= 3 {
            assert_eq!(
                f.port.settings.get(Setting::PowerPreset(pump())),
                3000,
                "round {round}"
            );
        } else {
            assert_eq!(f.port.settings, theirs, "not written a fourth time");
            assert!(notice_in(&events).flatten().is_some(), "the user is asked");
        }
    }

    for at in &mut f.session.put_backs {
        *at -= PUT_BACK_SPAN + Duration::from_secs(1);
    }
    let round = 5u32;
    let mut theirs = f.port.settings.clone();
    theirs
        .set(Setting::PowerPreset(pump()), 1000 + 100 * round as i32)
        .unwrap();
    f.port.settings = theirs.clone();
    let events = sample_change(
        &mut f,
        u64::from(round) + 1,
        &later(&before_restart(), 2 * round, Some(theirs.checksum())),
    );
    assert_eq!(f.port.settings, theirs, "round {round}: not written");
    assert!(notice_in(&events).flatten().is_some(), "round {round}");
}

#[test]
fn settings_with_the_checksum_of_an_older_write_of_coldplates_are_not_taken_for_its_own() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    let events = sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    assert_eq!(notice_in(&events), None);
    f.port.settings = first.clone();
    let events = sample_change(
        &mut f,
        3,
        &later(&before_restart(), 2, Some(first.checksum())),
    );
    assert!(notice_in(&events).flatten().is_some());
}

#[test]
fn a_device_seen_before_the_service_stopped_is_watched_across_its_restart() {
    let mut f = fixture();
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.session.keep_state();
    let mut session = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    f.port.settings = older;
    let info = DeviceInfo {
        name: "OCTO".into(),
        serial: "12345-00042".into(),
        firmware: 1021,
        hardware: 1000,
    };
    session.connected(&mut f.port, info.clone()).unwrap();
    let held = session
        .sample(2, Some(&after_restart()), Vec::new(), Some(&mut f.port))
        .unwrap();
    assert_eq!(notice_in(&held), None, "one report is not enough");
    let events = session
        .sample(
            2,
            Some(&later(&after_restart(), 1, None)),
            Vec::new(),
            Some(&mut f.port),
        )
        .unwrap();
    assert!(notice_in(&events).flatten().is_some());
    assert!(!session.take_reopen());
    session.keep_state();
    let mut again = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    let events = again.connected(&mut f.port, info).unwrap();
    assert!(notice_in(&events).flatten().is_some());
}

fn ask(f: &mut Fixture, ask: Ask) -> Asked {
    f.session.asked(ask, Some(&mut f.port), f.start)
}

fn web_set(name: &str, value: i32, alarm_now: bool) -> Ask {
    Ask::Set {
        name: name.into(),
        value,
        alarm_now,
    }
}

#[test]
fn the_web_page_writes_a_fan_setting_and_a_curve_point_as_the_window_does() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
    let power = Ask::Fan {
        fan: 8,
        key: "power".into(),
        value: 500,
    };
    ask(&mut f, power);
    assert_eq!(fan8_power(&f.port), 500);

    let before = fans::curve_of(&f.port.settings, fan);
    let point = Ask::CurvePoint {
        fan: 8,
        point: 0,
        temperature: 99_999,
        power: 99_999,
    };
    let asked = ask(&mut f, point);
    let after = fans::curve_of(&f.port.settings, fan);
    let at = asked.point.unwrap();
    assert_eq!(after[at], (curve::HIGHEST, 10_000));
    assert!(after.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(after.len(), before.len());
}

#[test]
fn the_web_page_is_refused_what_is_not_on_its_pages_and_nothing_reaches_the_device() {
    let mut f = fixture();
    for asking in [
        web_set("alarm.signal-output", 1, true),
        web_set("alarm.sensor1.limit", 100, true),
        web_set("fan8.power", 500, true),
        web_set("profile", 2, true),
        Ask::CurvePoint {
            fan: 8,
            point: 16,
            temperature: 3000,
            power: 5000,
        },
        Ask::PutBack,
    ] {
        let asked = ask(&mut f, asking.clone());
        assert!(
            matches!(asked.outcome.reply.as_slice(), [Event::Failed { .. }]),
            "{asking:?} was not refused"
        );
    }
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(
        f.port.log.is_empty(),
        "a refused ask must not lead to a save"
    );
}

#[test]
fn a_web_change_that_would_raise_an_alarm_at_once_waits_for_the_answer() {
    let mut f = fixture();
    let sensor = TemperatureSensor::from_number(2).unwrap();
    let offset = Setting::TemperatureOffset(sensor);
    handle(&mut f, set("alarm.signal-output", 1));
    handle(&mut f, set("alarm.sensor2.limit", 3500));
    handle(&mut f, set("alarm.sensor2", 1));
    let mut report = status_report();
    report[0x3F..0x41].copy_from_slice(&3000_i16.to_be_bytes());
    sample_report(&mut f, 1, &report);
    let writes = f.port.log.len();

    ask(&mut f, web_set("sensor2.offset", 1000, false));
    assert_eq!(f.port.log.len(), writes, "{:?}", f.port.log);
    assert_eq!(f.port.settings.get(offset), 0);

    ask(&mut f, web_set("sensor2.offset", 1000, true));
    assert_eq!(f.port.settings.get(offset), 1000);
}

#[test]
fn a_web_profile_switch_that_would_act_on_the_signal_output_waits_for_the_answer() {
    let mut f = fixture();
    let active = f.port.settings.get(Setting::ActiveProfile);
    let other: u8 = if active == 2 { 3 } else { 2 };
    handle(&mut f, set("alarm.signal-output", 1));
    handle(&mut f, set("alarm.sensor2", 1));
    handle(&mut f, Request::SaveProfile { profile: other });
    handle(&mut f, set("alarm.sensor2", 0));
    let mut report = status_report();
    report[0x3F..0x41].copy_from_slice(&0x7FFFu16.to_be_bytes());
    sample_report(&mut f, 1, &report);
    let writes = f.port.log.len();

    let switch = |alarm_now| Ask::SwitchProfile {
        profile: other,
        alarm_now,
    };
    ask(&mut f, switch(false));
    assert_eq!(f.port.log.len(), writes, "{:?}", f.port.log);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), active);

    ask(&mut f, switch(true));
    assert_eq!(
        f.port.settings.get(Setting::ActiveProfile),
        i32::from(other)
    );
}
