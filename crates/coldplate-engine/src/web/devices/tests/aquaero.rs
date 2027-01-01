use std::hash::{BuildHasher, RandomState};

use coldplate_ipc::AquaeroStatus;
use coldplate_ipc::aquaero::{ControllerChange, Controllers, Names, Output, Snapshot};
use coldplate_proto::aquaero::{
    self, OUTPUT_COUNT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SOURCE_COUNT, STRUCTURE_VERSION,
    SettingsError,
};

use super::super::aquaero::{Change, Held};
use super::*;

const PRESET_1: u16 = aquaero::CONTROLLER_PRESET;
const PRESET_START: usize = 0x55C;

fn held(controllers: &[(usize, u16)]) -> Held {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
    for index in 0..12 {
        let block = 0x20C + 20 * index;
        report[block + 6..block + 8].copy_from_slice(&10_000_u16.to_be_bytes());
        report[block + 0x10..block + 0x12].fill(0xff);
    }
    report[PRESET_START..PRESET_START + 2].copy_from_slice(&5000_u16.to_be_bytes());
    for &(number, controller) in controllers {
        let block = 0x20C + 20 * (number - 1);
        report[block + 0x0F] = if number > 4 { 2 } else { 0 };
        report[block + 0x10..block + 0x12].copy_from_slice(&controller.to_be_bytes());
    }
    let settings = aquaero::Settings::from_report(&report).unwrap();
    let status = AquaeroStatus {
        structure: STRUCTURE_VERSION,
        firmware: 2104,
        hardware: 6000,
    };
    let mut snapshot = Snapshot::read(status, &settings).unwrap();
    snapshot.writable = true;
    snapshot.temperatures = Some([Some(3100); 8]);
    Held(Some(Box::new(snapshot)))
}

#[test]
fn a_fan_on_the_aquabus_shows_its_controller_and_where_to_change_it() {
    let held = held(&[
        (1, PRESET_1),
        (5, PRESET_1),
        (6, PRESET_1 + 1),
        (7, PRESET_1),
    ]);
    let has = |slot: &str| slot != "fan7/speed";
    let view = held.view(&has, &Names::default());
    let fans = view["fans"].as_array().unwrap();
    let reads: Vec<&str> = fans
        .iter()
        .map(|fan| fan["read"].as_str().unwrap())
        .collect();
    assert_eq!(
        &reads[..6],
        ["fan1", "fan2", "fan3", "fan4", "fan5", "fan6"]
    );
    assert!(!reads.contains(&"fan7"));
    assert_eq!(fans[4]["mode"], Value::Null);
    assert!(fans[4]["locked"].as_str().unwrap().contains("Fan 1"));
    assert!(fans[5]["locked"].as_str().unwrap().contains("Controllers"));
    assert_eq!(fans[5]["number"], 6);
    assert!(fans[5]["control_name"].as_str().unwrap().contains('2'));
}

#[test]
fn a_shared_preset_asks_about_every_fan_it_reaches() {
    let held = held(&[(1, PRESET_1), (5, PRESET_1), (6, PRESET_1)]);
    let edit = held.edit(&power(4000)).unwrap();
    let keys = held.checks(&edit).unwrap().into_iter();
    let keys: Vec<String> = keys.filter_map(|check| check.once).collect();
    assert_eq!(keys, ["fan1", "fan5", "fan6"]);
}

#[test]
fn a_controller_names_the_targets_an_aquaero_takes() {
    let view = held(&[(1, aquaero::CONTROLLER_PID)]).view(&|_| true, &Names::default());
    assert_eq!(view["fans"][0]["target_range"], json!([100, 8000]));
}

#[test]
fn the_web_page_shows_the_own_names_of_the_right_aquaero() {
    let mut names = Names::default();
    for (key, name) in [("fan1", "GPU Fans"), ("temp1", "Water"), ("pid1", "Quiet")] {
        names.set(key, name).unwrap();
    }
    let view = held(&[(1, aquaero::CONTROLLER_PID)]).view(&|_| true, &names);
    let fan = &view["fans"][0];
    assert_eq!(fan["name"], "GPU Fans (Fan 1)");
    assert_eq!(fan["read"], "fan1");
    assert_eq!(fan["source_name"], "Water (Temperature input 1)");
    let control = fan["control_name"].as_str().unwrap();
    assert!(control.starts_with("Quiet · Controller 1: Water (Temperature input 1)"));

    let mut devices = Devices::default();
    devices.named(&[("55555-00001".to_owned(), names)].into());
    let product = aquaero::USB_PRODUCT_ID;
    devices.seen(&[
        seen("55555-00001", product, "aquaero"),
        seen("55555-00002", product, "aquaero"),
    ]);
    let own = |devices: &Devices| -> Vec<String> {
        let names = devices.units.iter().map(|unit| unit.own_names.fan(1));
        names.collect()
    };
    assert_eq!(own(&devices), ["GPU Fans (Fan 1)", "Fan 1"]);
    devices.named(&BTreeMap::new());
    assert_eq!(own(&devices), ["Fan 1", "Fan 1"]);
}

const TARGET: usize = 0x59E;
const POINT_2_POWER: usize = 0x642;
const VIRTUAL_1: usize = 0x15B;

struct Aquaero {
    devices: Devices,
    report: Vec<u8>,
    connection: RandomState,
    sources: [Option<i16>; SOURCE_COUNT],
    previous: Option<ControllerChange>,
    writes: usize,
}

impl Aquaero {
    const SERIAL: &str = "55555-55555";

    fn new(source: u8) -> Self {
        let mut devices = Devices::default();
        devices.seen(&[seen(Self::SERIAL, aquaero::USB_PRODUCT_ID, "aquaero")]);
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let block = 0x20C + 20 * index;
            report[block + 6..block + 8].copy_from_slice(&10_000_u16.to_be_bytes());
            report[block + 0x10..block + 0x12].fill(0xff);
        }
        report[0x21C..0x21E].copy_from_slice(&aquaero::CONTROLLER_PID.to_be_bytes());
        report[0x230..0x232].copy_from_slice(&aquaero::CONTROLLER_CURVE.to_be_bytes());
        report[TARGET..TARGET + 2].copy_from_slice(&3500_u16.to_be_bytes());
        for point in 0..16 {
            let word = (point * 600_u16).to_be_bytes();
            let at = 0x620 + 2 * usize::from(point);
            report[at..at + 2].copy_from_slice(&word);
            report[at + 32..at + 34].copy_from_slice(&word);
        }
        let mut bench = Self {
            devices,
            report,
            connection: RandomState::new(),
            sources: [Some(3100); SOURCE_COUNT],
            previous: None,
            writes: 0,
        };
        bench.read_by(source);
        bench
    }

    fn read_by(&mut self, source: u8) {
        self.report[0x59C..0x59E].copy_from_slice(&[0, source]);
        self.report[0x61C..0x61E].copy_from_slice(&[0, source]);
    }

    fn told(&self, query: u32) -> Event {
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 6000,
        };
        let settings = aquaero::Settings::from_report(&self.report).unwrap();
        let mut snapshot = Snapshot::read(status, &settings).unwrap();
        snapshot.writable = true;
        snapshot.set_sources(self.sources);
        snapshot.previous_controller = self.previous;
        snapshot.revision = Some(self.connection.hash_one(&self.report));
        Event::AquaeroSettings {
            serial: Self::SERIAL.into(),
            query,
            result: Ok(Box::new(snapshot)),
        }
    }

    fn overheard(&mut self) {
        let told = self.told(99);
        assert!(self.devices.overheard(&told));
    }

    fn write(&mut self, at: usize, hundredths: u16) {
        self.report[at..at + 2].copy_from_slice(&hundredths.to_be_bytes());
        self.writes += 1;
    }

    fn ask(&mut self, ask: &Ask) -> Value {
        let now = Instant::now();
        let mut confirm: Vec<String> = Vec::new();
        loop {
            let (reply, answered) = channel();
            let mut asked = PageAsk::from(ask.clone());
            asked.confirm.clone_from(&confirm);
            let id = self.devices.units[0].id.clone();
            self.devices.ask(&id, asked, reply, now);
            while let Some(request) = self.devices.next(now, true) {
                let query = match request {
                    Request::ReadAquaeroSettings { query, .. } => query,
                    Request::SetAquaeroTarget { query, edit, .. } => {
                        self.write(TARGET, edit.change.hundredths.try_into().unwrap());
                        query
                    }
                    Request::SetAquaeroPoint { query, edit, .. } => {
                        assert_eq!(edit.change.point, 2);
                        self.write(POINT_2_POWER, edit.change.hundredths);
                        query
                    }
                    Request::SetAquaeroController { query, edit, .. } => {
                        let block = 0x20C + 20 * usize::from(edit.change.output - 1);
                        self.write(block + 0x10, edit.change.to);
                        self.previous = Some(edit.change.inverse());
                        query
                    }
                    other => panic!("{other:?}"),
                };
                let told = self.told(query);
                self.devices.answered(&[Event::Done, told], now);
            }
            let answer: Value = serde_json::from_str(&answered.try_recv().unwrap()).unwrap();
            let Some(tokens) = answer["confirm"].as_array() else {
                return answer;
            };
            let tokens = tokens.iter().map(|token| token.as_str().unwrap());
            confirm.extend(tokens.map(ToOwned::to_owned));
        }
    }

    fn view(&self) -> Value {
        self.devices.units[0]
            .held
            .view(&|_| true, &Names::default())
    }

    fn controls(&self) -> ([Output; OUTPUT_COUNT], Option<Box<Controllers>>) {
        let super::super::Held::Aquaero(held) = &self.devices.units[0].held else {
            panic!("no aquaero");
        };
        let snapshot = held.0.as_ref().unwrap();
        (snapshot.outputs, snapshot.controllers.clone())
    }
}

fn target(value: i32) -> Ask {
    Ask::Fan {
        fan: 1,
        key: "target-temperature".into(),
        value,
    }
}

fn second_point(power: i32) -> Ask {
    Ask::CurvePoint {
        fan: 2,
        point: 1,
        temperature: 600,
        power,
    }
}

#[test]
fn undo_puts_back_a_target_and_a_point_on_a_virtual_sensor_byte_for_byte() {
    let mut bench = Aquaero::new(0x18);
    let untouched = bench.report.clone();
    let undo = [target(800), second_point(700)].map(|change| {
        let id = bench.ask(&change)["undo"].as_u64().unwrap();
        Ask::Undo { id }
    });
    assert_eq!(bench.writes, 2);
    assert_ne!(bench.report, untouched);
    for change in undo.iter().rev() {
        assert_eq!(bench.ask(change)["ok"], true);
    }
    assert_eq!((bench.report, bench.writes), (untouched, 4));
}

#[test]
fn an_aquabus_fan_leaves_a_shared_controller_for_a_curve_and_undo_brings_it_back() {
    let mut bench = Aquaero::new(0x07);
    for fan in [5, 6] {
        let block = 0x20C + 20 * (fan - 1);
        bench.report[block + 0x10..block + 0x12]
            .copy_from_slice(&aquaero::CONTROLLER_PID.to_be_bytes());
    }
    let untouched = bench.report.clone();
    bench.overheard();
    let fan = &bench.view()["fans"][4];
    assert_eq!(fan["choices"].as_array().unwrap().len(), 1);
    assert_eq!(fan["choices"][0]["raw"], aquaero::CONTROLLER_CURVE);
    let to = aquaero::CONTROLLER_CURVE;
    let id = bench.ask(&Ask::Controller { fan: 5, to })["undo"].as_u64();
    let mut moved = untouched.clone();
    moved[0x26C..0x26E].copy_from_slice(&to.to_be_bytes());
    assert_eq!((&bench.report, bench.writes), (&moved, 1));
    let undo = Ask::Undo { id: id.unwrap() };
    assert_eq!(bench.ask(&undo)["ok"], true);
    assert_eq!((bench.report, bench.writes), (untouched, 2));
}

#[test]
fn undo_is_refused_once_the_controller_reads_another_sensor() {
    for change in [target(800), second_point(700)] {
        let mut bench = Aquaero::new(0x10);
        let id = bench.ask(&change)["undo"].as_u64().unwrap();
        bench.read_by(0x18);
        let left = bench.report.clone();
        bench.overheard();
        assert_eq!(bench.ask(&Ask::Undo { id })["ok"], false);
        assert_eq!((bench.report, bench.writes), (left, 1));
    }
}

#[test]
fn undo_is_refused_once_the_virtual_sensor_calculates_something_else() {
    for change in [target(800), second_point(700)] {
        let mut bench = Aquaero::new(0x18);
        bench.report[VIRTUAL_1..VIRTUAL_1 + 7].copy_from_slice(&[0, 0, 0xff, 0xff, 0xff, 0xff, 2]);
        let id = bench.ask(&change)["undo"].as_u64().unwrap();
        let controls = bench.controls();
        bench.report[VIRTUAL_1..VIRTUAL_1 + 7].copy_from_slice(&[0, 0, 0, 0x0a, 0xff, 0xff, 3]);
        let left = bench.report.clone();
        bench.overheard();
        assert_eq!(bench.controls(), controls);
        assert_eq!(bench.ask(&Ask::Undo { id })["ok"], false);
        assert_eq!((bench.report, bench.writes), (left, 1));
    }
}

#[test]
fn a_fan_alone_on_its_controller_names_the_sensor_as_the_reason() {
    let missing = SettingsError::TargetMissing.to_string();
    for source in 0x18..=0x1B {
        for live in [true, false] {
            let mut bench = Aquaero::new(source);
            if !live {
                bench.sources[usize::from(source)] = None;
            }
            for (fan, change, unconfirmed) in [
                (0, target(800), SettingsError::TargetSource),
                (1, second_point(700), SettingsError::CurveSource),
            ] {
                let expected = match (source, live) {
                    (0x1A.., _) => Some(unconfirmed.to_string()),
                    (_, false) => Some(missing.clone()),
                    _ => None,
                };
                let answer = bench.ask(&change);
                assert_eq!(answer["ok"], expected.is_none());
                assert_eq!(answer["error"], json!(expected));
                assert_eq!(bench.view()["fans"][fan]["locked"], json!(expected));
            }
            assert_eq!(bench.writes, if source < 0x1A && live { 2 } else { 0 });
        }
    }
}

#[test]
fn a_fan_on_a_controller_without_a_source_can_be_changed() {
    let mut bench = Aquaero::new(0);
    for at in [0x59C, 0x61C] {
        bench.report[at..at + 2].fill(0xFF);
    }
    bench.sources = [None; SOURCE_COUNT];
    for change in [target(800), second_point(700)] {
        let answer = bench.ask(&change);
        assert_eq!(
            (&answer["ok"], &answer["error"]),
            (&json!(true), &json!(null))
        );
    }
    assert_eq!(bench.writes, 2);
}

#[test]
fn a_controller_of_several_fans_is_changed_for_all_of_them() {
    let pid = aquaero::CONTROLLER_PID;
    for (fans, keys) in [
        (vec![(1, pid)], vec!["fan1"]),
        (vec![(1, pid), (2, pid)], vec!["fan1", "fan2"]),
        (vec![(1, pid), (5, pid)], vec!["fan1", "fan5"]),
    ] {
        let mut held = held(&fans);
        let snapshot = held.0.as_mut().unwrap();
        let bank = snapshot.controllers.as_mut().unwrap();
        bank.targets[0].target = Some(3500);
        for output in &mut snapshot.outputs {
            if let coldplate_ipc::aquaero::Control::Pid { target, .. } = &mut output.control {
                *target = Some(3500);
            }
        }
        for control in snapshot
            .controllers
            .as_mut()
            .unwrap()
            .aquabus
            .iter_mut()
            .flatten()
        {
            if let coldplate_ipc::aquaero::Control::Pid { target, .. } = control {
                *target = Some(3500);
            }
        }
        let edit = held.edit(&target(800)).unwrap();
        assert_eq!(
            matches!(edit, Edit::Aquaero(Change::SharedTarget(_))),
            fans.len() > 1
        );
        let asked = held.checks(&edit).unwrap().into_iter();
        let asked: Vec<String> = asked.filter_map(|check| check.once).collect();
        assert_eq!(asked, keys);
    }
}
