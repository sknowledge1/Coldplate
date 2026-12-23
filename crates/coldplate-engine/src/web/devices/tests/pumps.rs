use coldplate_ipc::aquastream_xt::Edit as XtEdit;
use coldplate_ipc::d5next::Snapshot;
use coldplate_proto::aquastream_xt;
use coldplate_proto::d5next::{self, Channel};

use super::super::pump::{D5Next, Xt};
use super::*;

const FOLLOWS_COOLANT: [(&str, i32); 4] = [
    ("mode", 1),
    ("target-temperature", 3500),
    ("minimum-power", 4000),
    ("fallback-power", 6000),
];

fn d5next(changes: &[(&str, i32)]) -> D5Next {
    let mut report = [0; d5next::SETTINGS_REPORT_LEN];
    report[0] = d5next::SETTINGS_REPORT_ID;
    for at in [0x32, 0x3b] {
        report[at..at + 2].copy_from_slice(&10_000_u16.to_be_bytes());
    }
    report[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
    for at in 0..16_u16 {
        let place = 0xab + 2 * usize::from(at);
        report[place..place + 2].copy_from_slice(&(2000 + 100 * at).to_be_bytes());
    }
    seal_report(&mut report);
    let settings = d5next::Settings::from_report(&report).unwrap();
    let status = d5next::Status {
        firmware: 1019,
        coolant_centidegrees: Some(3000),
        alarm_word: Some(0),
        ..Default::default()
    };
    let mut snapshot = Snapshot::new(&status, &settings);
    if !changes.is_empty() {
        let changes: Vec<SettingChange> = changes
            .iter()
            .map(|&(name, value)| SettingChange {
                name: name.into(),
                value,
            })
            .collect();
        let settings = snapshot.pump(&changes).unwrap();
        snapshot = Snapshot::new(&status, &settings);
    }
    D5Next(Some(Box::new(snapshot)))
}

fn set(fan: u8, key: &str, value: i32) -> Ask {
    let key = key.into();
    Ask::Fan { fan, key, value }
}

fn questions(pump: &D5Next, ask: &Ask) -> Vec<Option<String>> {
    let checks = pump.checks(&pump.edit(ask).unwrap()).unwrap();
    checks.into_iter().map(|check| check.once).collect()
}

#[test]
fn a_change_that_could_slow_the_d5_next_pump_asks_every_time_and_a_raise_does_not() {
    let preset = d5next(&[]);
    assert_eq!(questions(&preset, &set(1, "power", 7000)), []);
    assert_eq!(questions(&preset, &set(1, "power", 5000)), [None]);
    assert_eq!(questions(&preset, &set(1, "maximum-power", 9000)), [None]);

    let target = d5next(&FOLLOWS_COOLANT);
    assert_eq!(questions(&target, &set(1, "target-temperature", 3000)), []);
    let warmer = questions(&target, &set(1, "target-temperature", 4000));
    assert_eq!(warmer, [None, None]);
}

#[test]
fn a_held_pump_or_fan_of_the_d5_next_remembers_its_controller() {
    let serial = "33333-33333";
    let product = d5next::USB_PRODUCT_ID;
    let mut devices = Devices::default();
    devices.seen(&[seen(serial, product, "D5 NEXT")]);
    let now = Instant::now();
    let mut held = d5next(&FOLLOWS_COOLANT).0.unwrap();
    let mut confirm = Vec::new();
    let answer = loop {
        let (reply, answered) = channel();
        let mut ask = PageAsk::from(Ask::Hold {
            fan: 1,
            power: 7000,
            stay: false,
        });
        ask.confirm.clone_from(&confirm);
        let id = devices.units[0].id.clone();
        devices.ask(&id, ask, reply, now);
        while let Some(request) = devices.next(now, true) {
            let query = match request {
                Request::ReadD5NextSettings { query, .. } => query,
                other => {
                    held = d5next(&[("power", 7000)]).0.unwrap();
                    let text = serde_json::to_value(&other).unwrap().to_string();
                    let query = text.split("\"query\":").nth(1).unwrap();
                    query
                        .split(|c: char| !c.is_ascii_digit())
                        .next()
                        .unwrap()
                        .parse()
                        .unwrap()
                }
            };
            let read = Event::D5NextSettings {
                serial: serial.into(),
                query,
                no_write: false,
                result: Ok(held.clone()),
            };
            devices.answered(&[Event::Done, read], now);
        }
        let answer: Value = serde_json::from_str(&answered.try_recv().unwrap()).unwrap();
        let Some(tokens) = answer["confirm"].as_array() else {
            break answer;
        };
        let tokens = tokens
            .iter()
            .map(|token| token.as_str().unwrap().to_owned());
        confirm.extend(tokens);
    };
    assert_eq!(answer["ok"], true, "{answer}");
    let fans = devices.view(&[], None, true)["devices"][0]["fans"].clone();
    assert_eq!((&fans[0]["mode"], &fans[0]["back"]), (&json!(0), &json!(1)));
    assert_eq!(fans[1]["back"], Value::Null);
}

#[test]
fn a_lower_coolant_offset_asks_only_while_the_pump_follows_the_coolant() {
    let offset = |value| Ask::Set {
        name: "sensor1.offset".into(),
        value,
        alarm_now: false,
    };
    assert_eq!(questions(&d5next(&[]), &offset(-200)), []);
    let follows = d5next(&FOLLOWS_COOLANT);
    assert_eq!(questions(&follows, &offset(200)), []);
    assert!(!questions(&follows, &offset(-200)).is_empty());
}

#[test]
fn a_curve_outside_the_range_of_the_d5_next_is_refused() {
    let pump = d5next(&[]);
    let made = |from, to| Ask::MakeCurve {
        fan: 1,
        from,
        to,
        low: 3000,
        high: i32::MAX,
        shape: 0,
    };
    for (from, to) in [
        (i32::MIN, i32::MAX),
        (4000, 3000),
        (3000, 3050),
        (0, 20_000),
    ] {
        assert!(pump.edit(&made(from, to)).is_err(), "{from} {to}");
    }
    let Edit::Output(Channel::Pump, changes) = pump.edit(&made(2500, 4000)).unwrap() else {
        panic!("another output");
    };
    assert!(changes.iter().all(|change| change.value <= 10_000));
}

#[test]
fn the_aquastream_xt_goes_back_only_from_the_power_the_page_wrote() {
    let held = |percent: u8, undo: Option<u8>| {
        let mut report = [0; 52];
        report[0] = aquastream_xt::SETTINGS_REPORT_ID;
        report[0x1B] = aquastream_xt::fan_power_byte(percent).unwrap();
        Xt(Some((
            aquastream_xt::Settings::parse(&report).unwrap(),
            undo,
        )))
    };
    for percent in 0..=100 {
        let xt = held(percent, Some(7));
        assert!(xt.can_go_back(&Edit::FanPower(percent), 7), "{percent}");
        assert!(!xt.can_go_back(&Edit::FanPower((percent + 1) % 101), 7));
        for undo in [None, Some(8)] {
            assert!(!held(percent, undo).can_go_back(&Edit::FanPower(percent), 7));
        }
    }
}

struct AquastreamXt {
    devices: Devices,
    percent: u8,
    before: Option<u8>,
}

impl AquastreamXt {
    const SERIAL: &str = "44444-44444";

    fn told(&self, query: u32) -> Event {
        let byte = |percent| aquastream_xt::fan_power_byte(percent).unwrap();
        let mut report = [0; 52];
        report[0] = aquastream_xt::SETTINGS_REPORT_ID;
        report[0x1A] = 1;
        report[0x1B] = byte(self.percent);
        Event::AquastreamXtSettings {
            serial: Self::SERIAL.into(),
            query,
            undo: self.before.map(byte),
            original: None,
            report: Ok(coldplate_ipc::hex::encode(&report)),
        }
    }

    fn write(&mut self, edit: XtEdit) {
        let now = self.percent;
        (self.percent, self.before) = match edit {
            XtEdit::FanPower { percent, .. } => (percent, Some(now)),
            _ => (self.before.unwrap(), None),
        };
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
                let Request::AquastreamXtSettings { query, edit, .. } = request else {
                    panic!("{request:?}");
                };
                if let Some(edit) = edit {
                    self.write(edit);
                }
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

    fn power(&mut self, power: i32) -> Ask {
        let answer = self.ask(&set(1, "power", power));
        let id = answer["undo"].as_u64().unwrap();
        Ask::Undo { id }
    }
}

#[test]
fn undo_never_gives_the_aquastream_xt_another_power_than_the_one_before_the_change() {
    let mut devices = Devices::default();
    let product = aquastream_xt::USB_PRODUCT_ID;
    devices.seen(&[seen(AquastreamXt::SERIAL, product, "aquastream XT")]);
    let mut pump = AquastreamXt {
        devices,
        percent: 50,
        before: None,
    };
    let first = pump.power(6000);
    let second = pump.power(7000);
    pump.write(XtEdit::FanPower {
        read: 0,
        percent: 60,
    });
    let told = pump.told(99);
    assert!(pump.devices.overheard(&told));
    for change in [second, first] {
        assert_eq!(pump.ask(&change)["ok"], false);
        assert_eq!(pump.percent, 60);
    }
    let change = pump.power(8000);
    assert_eq!(pump.ask(&change)["ok"], true);
    assert_eq!(pump.percent, 60);
}
