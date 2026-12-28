mod aquaero;
mod pumps;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};

use coldplate_proto::checksum::seal_report;
use coldplate_proto::quadro::{
    CurvePoint, Fan, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    Setting, Settings,
};

use super::*;

struct Quadros {
    devices: Devices,
    settings: HashMap<String, Settings>,
    log: Vec<Request>,
    told: Vec<Event>,
    now: Instant,
    ids: [String; 2],
}

fn seen(serial: &str, product: u16, name: &str) -> SeenDevice {
    serde_json::from_value(json!({
        "product": product,
        "name": name,
        "serial": serial,
        "supported": true,
    }))
    .unwrap()
}

fn quadro(serial: &str) -> SeenDevice {
    seen(serial, coldplate_proto::quadro::USB_PRODUCT_ID, "QUADRO")
}

fn empty(id: u8, len: usize) -> Vec<u8> {
    let mut report = vec![0; len];
    report[0] = id;
    report[2] = 3;
    seal_report(&mut report);
    report
}

fn settings() -> Settings {
    let report = empty(SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN);
    let mut settings = Settings::from_report(&report).unwrap();
    let fan = Fan::from_number(1).unwrap();
    for fan in Fan::all() {
        settings.set(Setting::MaximumPower(fan), 10_000).unwrap();
        for point in CurvePoint::all() {
            let at = i32::try_from(point.index()).unwrap();
            let (warm, power) = (2000 + 200 * at, 3000 + 400 * at);
            settings
                .set(Setting::CurveTemperature(fan, point), warm)
                .unwrap();
            settings
                .set(Setting::CurvePower(fan, point), power)
                .unwrap();
        }
    }
    settings.set(Setting::Mode(fan), 2).unwrap();
    settings.set(Setting::PowerPreset(fan), 4000).unwrap();
    settings
}

impl Quadros {
    fn new() -> Self {
        let serials = ["11111-11111", "22222-22222"];
        let mut devices = Devices::default();
        devices.seen(&serials.map(quadro));
        let ids = [0, 1].map(|at| devices.units[at].id.clone());
        Self {
            devices,
            settings: serials.map(|serial| (serial.to_owned(), settings())).into(),
            log: Vec::new(),
            told: Vec::new(),
            now: Instant::now(),
            ids,
        }
    }

    fn get(&self, at: usize, setting: &str) -> i32 {
        self.settings[&self.devices.units[at].serial].get(setting.parse().unwrap())
    }

    fn carry_out(&mut self, request: &Request) -> Vec<Event> {
        let answer = match request {
            Request::ReadQuadroNames { serial, query } => Event::QuadroNames {
                serial: serial.clone(),
                query: *query,
                report: Ok(coldplate_ipc::hex::encode(&empty(
                    NAMES_REPORT_ID,
                    NAMES_REPORT_LEN,
                ))),
                previous: None,
            },
            Request::ReadQuadroSettings { serial, query } => self.report(serial, *query),
            Request::ApplyQuadroSettings {
                serial,
                query,
                changes,
                ..
            } => {
                let settings = self.settings.get_mut(serial).unwrap();
                for change in changes {
                    settings
                        .set(change.name.parse().unwrap(), change.value)
                        .unwrap();
                }
                self.report(serial, *query)
            }
            other => panic!("{other:?}"),
        };
        vec![Event::Done, answer]
    }

    fn report(&self, serial: &str, query: u32) -> Event {
        Event::QuadroSettings {
            serial: serial.to_owned(),
            query,
            report: Ok(coldplate_ipc::hex::encode(
                self.settings[serial].as_report(),
            )),
            previous: None,
        }
    }

    fn run(&mut self, viewed: bool) {
        while let Some(request) = self.devices.next(self.now, viewed) {
            self.log.push(request.clone());
            let events = self.carry_out(&request);
            self.told.extend(self.devices.answered(&events, self.now));
        }
    }

    fn queue(&mut self, at: usize, ask: Ask, confirm: &[String]) -> Receiver<String> {
        let (reply, answered) = channel();
        let mut ask = PageAsk::from(ask);
        ask.confirm = confirm.to_vec();
        let id = self.ids[at].clone();
        self.devices.ask(&id, ask, reply, self.now);
        answered
    }

    fn ask(&mut self, at: usize, ask: Ask, confirm: &[String]) -> Value {
        let answered = self.queue(at, ask, confirm);
        self.run(true);
        serde_json::from_str(&answered.try_recv().unwrap()).unwrap()
    }

    fn sure(&mut self, at: usize, ask: Ask) -> Value {
        let mut confirm = Vec::new();
        loop {
            let answer = self.ask(at, ask.clone(), &confirm);
            let Some(tokens) = answer["confirm"].as_array() else {
                return answer;
            };
            confirm.extend(
                tokens
                    .iter()
                    .map(|token| token.as_str().unwrap().to_owned()),
            );
        }
    }

    fn writes(&self) -> usize {
        let write = |request: &&Request| matches!(request, Request::ApplyQuadroSettings { .. });
        self.log.iter().filter(write).count()
    }
}

fn power(value: i32) -> Ask {
    Ask::Fan {
        fan: 1,
        key: "power".into(),
        value,
    }
}

#[test]
fn the_first_change_asks_and_writes_nothing_until_the_answer_and_later_ones_do_not_ask() {
    let mut bench = Quadros::new();
    let asked = bench.ask(0, power(7000), &[]);
    assert_eq!(asked["ok"], false);
    assert!(!asked["question"].as_array().unwrap().is_empty());
    assert_eq!((bench.writes(), bench.get(0, "fan1.power")), (0, 4000));

    let tokens: Vec<String> = serde_json::from_value(asked["confirm"].clone()).unwrap();
    assert_eq!(bench.ask(0, power(7000), &tokens)["ok"], true);
    assert_eq!((bench.writes(), bench.get(0, "fan1.power")), (1, 7000));
    assert_eq!(bench.ask(0, power(7500), &tokens)["ok"], true);

    let other = bench.ask(1, power(7000), &tokens);
    assert!(other["confirm"].is_array(), "{other}");
    assert_eq!(bench.get(1, "fan1.power"), 4000);
}

#[test]
fn undo_puts_back_everything_a_hold_changed_once_and_only_on_its_device() {
    let mut bench = Quadros::new();
    let held = bench.sure(
        0,
        Ask::Hold {
            fan: 1,
            power: 5500,
            stay: false,
        },
    );
    assert_eq!(held["ok"], true, "{held}");
    assert_eq!(
        (bench.get(0, "fan1.mode"), bench.get(0, "fan1.power")),
        (0, 5500)
    );
    let id = held["undo"].as_u64().unwrap();
    assert_eq!(bench.sure(1, Ask::Undo { id })["ok"], false);
    assert_eq!(bench.sure(0, Ask::Undo { id })["ok"], true);
    assert_eq!(
        (bench.get(0, "fan1.mode"), bench.get(0, "fan1.power")),
        (2, 4000)
    );
    assert_eq!(bench.sure(0, Ask::Undo { id })["ok"], false);
    assert_eq!(bench.writes(), 2);
}

fn hold(power: i32) -> Ask {
    Ask::Hold {
        fan: 1,
        power,
        stay: false,
    }
}

fn mode(value: i32) -> Ask {
    let key = "mode".into();
    Ask::Fan { fan: 1, key, value }
}

impl Quadros {
    fn back(&self) -> Value {
        self.devices.view(&[], None, true)["devices"][0]["fans"][0]["back"].clone()
    }
}

#[test]
fn a_quadro_pump_slows_down_without_a_question_and_a_fan_below_20_percent_asks_once() {
    use coldplate_proto::quadro::{NameSlot, Names};

    let fan = Fan::from_number(1).unwrap();
    for (name, asked) in [("Pump", 0), ("Rear", 1)] {
        let mut names = Names::from_report(&empty(NAMES_REPORT_ID, NAMES_REPORT_LEN)).unwrap();
        names.set(NameSlot::Fan(fan), name).unwrap();
        let mut settings = settings();
        settings.set(Setting::Mode(fan), 0).unwrap();
        let held = quadro::Held {
            settings: Some(settings),
            names: Some(names),
        };
        for (ask, questions) in [(hold(5000), 0), (power(3000), 0), (power(1000), asked)] {
            let edit = held.edit(&ask).unwrap();
            assert_eq!(held.checks(&edit).unwrap().len(), questions, "{name}");
        }
    }
}

#[test]
fn a_quadro_fan_put_on_its_preset_for_good_offers_no_way_back() {
    let mut bench = Quadros::new();
    let (fan, power, stay) = (1, 5000, true);
    assert_eq!(bench.sure(0, Ask::Hold { fan, power, stay })["ok"], true);
    assert_eq!((bench.back(), bench.get(0, "fan1.mode")), (Value::Null, 0));
}

#[test]
fn a_held_fan_of_a_quadro_remembers_its_controller_until_it_leaves_the_preset() {
    let mut bench = Quadros::new();
    let first = bench.sure(0, hold(5000))["undo"].as_u64().unwrap();
    bench.sure(0, hold(6000));
    assert_eq!(bench.back(), 2);
    let returned = bench.sure(0, mode(2))["undo"].as_u64().unwrap();
    assert_eq!(bench.back(), Value::Null);
    assert_eq!(bench.sure(0, Ask::Undo { id: returned })["ok"], true);
    assert_eq!((bench.back(), bench.get(0, "fan1.power")), (json!(2), 6000));

    let serial = bench.devices.units[0].serial.clone();
    let settings = bench.settings.get_mut(&serial).unwrap();
    let fan = Fan::from_number(1).unwrap();
    settings.set(Setting::Mode(fan), 1).unwrap();
    let event = bench.report(&serial, 99);
    bench.devices.overheard(&event);
    assert_eq!(bench.back(), Value::Null);
    assert_eq!(bench.sure(0, Ask::Undo { id: first })["ok"], false);

    bench.sure(0, hold(7000));
    assert_eq!(bench.back(), 1);
    bench.devices.seen(&[quadro("22222-22222")]);
    bench
        .devices
        .seen(&["11111-11111", "22222-22222"].map(quadro));
    bench.run(true);
    assert_eq!((bench.back(), bench.get(0, "fan1.mode")), (Value::Null, 0));
}

#[test]
fn a_hold_the_quadro_never_got_remembers_nothing() {
    let mut bench = Quadros::new();
    bench.sure(0, power(4500));
    let tokens = [format!("once/{}untested", bench.ids[0])];
    let tokens = [&tokens[..], &[format!("once/{}fan1", bench.ids[0])]].concat();
    let answered = bench.queue(0, hold(5000), &tokens);
    let refused = [Event::Failed {
        message: "Something else uses it.".into(),
    }];
    while let Some(request) = bench.devices.next(bench.now, true) {
        if matches!(request, Request::ApplyQuadroSettings { .. }) {
            bench.devices.answered(&refused, bench.now);
        } else {
            let events = bench.carry_out(&request);
            bench.devices.answered(&events, bench.now);
        }
    }
    assert!(answered.try_recv().unwrap().contains("\"ok\":false"));
    assert_eq!(bench.back(), Value::Null);
}

#[test]
fn the_changes_of_a_quadro_are_undone_one_by_one_from_the_newest() {
    let mut bench = Quadros::new();
    let made: Vec<u64> = (1..=22)
        .map(|step| bench.sure(0, power(4000 + 100 * step))["undo"].as_u64())
        .map(Option::unwrap)
        .collect();
    assert_eq!(bench.sure(0, Ask::Undo { id: made[0] })["ok"], false);
    for (step, &id) in made.iter().enumerate().rev() {
        let undone = bench.sure(0, Ask::Undo { id });
        assert_eq!(undone["ok"], step >= 2, "{step}");
        assert!(undone["undo"].is_null());
    }
    assert_eq!(bench.get(0, "fan1.power"), 4200);
}

#[test]
fn undo_is_refused_after_the_window_changed_the_same_setting() {
    let mut bench = Quadros::new();
    let id = bench.sure(0, power(7000))["undo"].as_u64().unwrap();
    let serial = bench.devices.units[0].serial.clone();
    let fan = Fan::from_number(1).unwrap();
    let settings = bench.settings.get_mut(&serial).unwrap();
    settings.set(Setting::PowerPreset(fan), 6000).unwrap();
    let event = bench.report(&serial, 99);
    assert!(bench.devices.overheard(&event));
    assert_eq!(bench.sure(0, Ask::Undo { id })["ok"], false);
    assert_eq!(bench.get(0, "fan1.power"), 6000);
}

#[test]
fn a_change_reads_the_settings_again_when_another_window_used_the_last_reading() {
    let mut bench = Quadros::new();
    bench.sure(0, power(7000));
    let serial = bench.devices.units[0].serial.clone();
    let event = bench.report(&serial, 99);
    bench.devices.overheard(&event);
    bench.log.clear();
    assert_eq!(bench.sure(0, power(7500))["ok"], true);
    assert!(
        matches!(bench.log[0], Request::ReadQuadroSettings { .. }),
        "{:?}",
        bench.log
    );
}

#[test]
fn a_write_that_cannot_start_is_tried_once_more_and_then_reported() {
    let mut bench = Quadros::new();
    bench.sure(0, power(7000));
    let tokens = [format!("once/{}untested", bench.ids[0])];
    let answered = bench.queue(0, power(7500), &tokens);
    let refused = [Event::Failed {
        message: "Something else uses it.".into(),
    }];
    let mut writes = 0;
    while let Some(request) = bench.devices.next(bench.now, true) {
        if matches!(request, Request::ApplyQuadroSettings { .. }) {
            writes += 1;
            bench.devices.answered(&refused, bench.now);
        } else {
            let events = bench.carry_out(&request);
            bench.devices.answered(&events, bench.now);
        }
    }
    let answer = answered.try_recv().unwrap();
    assert!(answer.contains("Something else uses it."), "{answer}");
    assert_eq!((writes, bench.get(0, "fan1.power")), (2, 7000));
}

#[test]
fn a_slow_write_on_one_device_does_not_hold_up_another() {
    let mut bench = Quadros::new();
    for at in [0, 1] {
        bench.sure(at, power(7000));
    }
    let tokens = bench.ids.clone().map(|id| format!("once/{id}untested"));
    let slow = bench.queue(0, power(8000), &tokens);
    let waiting = bench.devices.next(bench.now, true).unwrap();
    bench.devices.answered(&[Event::Done], bench.now);
    assert_eq!(bench.ask(1, power(9000), &tokens)["ok"], true);
    assert!(slow.try_recv().is_err());
    let events = bench.carry_out(&waiting);
    bench.devices.answered(&events, bench.now);
    assert!(slow.try_recv().unwrap().contains("\"ok\":true"));
    assert_eq!(
        (bench.get(0, "fan1.power"), bench.get(1, "fan1.power")),
        (8000, 9000)
    );
}

#[test]
fn a_change_that_waited_too_long_or_lost_its_device_is_never_written() {
    let mut bench = Quadros::new();
    assert_eq!(bench.sure(0, power(7000))["ok"], true);
    let tokens = [format!("once/{}untested", bench.ids[0])];
    let before = bench.writes();
    let late = bench.queue(0, power(8000), &tokens);
    bench.now += STILL_WANTED + Duration::from_secs(1);
    bench.run(true);
    assert!(late.try_recv().unwrap().contains("\"ok\":false"));

    let gone = bench.queue(0, power(8000), &tokens);
    let second = [quadro("22222-22222")];
    bench.devices.seen(&second);
    assert!(gone.try_recv().unwrap().contains("\"ok\":false"));
    bench
        .devices
        .seen(&["11111-11111", "22222-22222"].map(quadro));
    bench.run(true);
    assert_eq!(bench.writes(), before);
}

#[test]
fn a_device_that_never_answers_is_reported_and_asked_again_later() {
    let mut bench = Quadros::new();
    assert!(bench.devices.next(bench.now, false).is_none());
    let answered = bench.queue(0, power(7000), &[]);
    assert!(bench.devices.next(bench.now, false).is_some());
    bench.now += READ_WAIT;
    assert!(bench.devices.next(bench.now, false).is_none());
    assert!(answered.try_recv().unwrap().contains("\"ok\":false"));
    let view = bench.devices.view(&[], None, true);
    assert!(!view["devices"][0]["trouble"].as_str().unwrap().is_empty());
    bench.now += RETRY;
    bench.run(true);
    let view = bench.devices.view(&[], None, true);
    assert_eq!(view["devices"][0]["ready"], true);
    assert_eq!(view["devices"][0]["trouble"], "");
}

#[test]
fn only_the_octo_that_is_open_keeps_its_own_page_and_every_other_device_is_listed() {
    let octo = coldplate_proto::octo::USB_PRODUCT_ID;
    let all = [
        seen(
            "33333-33333",
            coldplate_proto::leakshield::USB_PRODUCT_ID,
            "LEAKSHIELD",
        ),
        seen("44444-44444", octo, "OCTO"),
        seen("55555-55555", octo, "OCTO"),
        seen("", 0xF0FF, "Something"),
        quadro("11111-11111"),
    ];
    let mut devices = Devices::default();
    devices.seen(&all);
    let view = devices.view(&[], Some("44444-44444"), true);
    let names = |list: &Value| -> Vec<String> {
        let all = list.as_array().unwrap().iter();
        all.map(|one| one["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&view["devices"]), ["QUADRO", "LEAKSHIELD"]);
    assert_eq!(names(&view["unread"]), ["OCTO", "Something"]);
    assert!(!view.to_string().contains("11111-11111"), "{view}");

    let (reply, answered) = channel();
    let id = devices.units[1].id.clone();
    devices.ask(&id, power(1).into(), reply, Instant::now());
    assert!(answered.try_recv().unwrap().contains("\"ok\":false"));
}

#[test]
fn every_window_is_told_to_read_again_after_a_change_but_not_after_a_reading() {
    let mut bench = Quadros::new();
    bench.run(true);
    assert!(!bench.log.is_empty() && bench.told.is_empty());
    bench.sure(1, power(7000));
    let serial = "22222-22222".into();
    assert_eq!(bench.told, [Event::ReadAgain { serial }]);
}

#[test]
fn another_profile_ends_undo_and_an_unplugged_quadro_keeps_it() {
    let mut bench = Quadros::new();
    let with = |profile: u8| {
        let mut quadros = ["11111-11111", "22222-22222"].map(quadro);
        quadros[0].quadro_target = Some(coldplate_ipc::quadro::Target {
            serial: "11111-11111".into(),
            demo: false,
            profile: Some(profile),
            firmware: 1032,
        });
        quadros
    };
    bench.devices.seen(&with(1));
    let id = bench.sure(0, power(7000))["undo"].as_u64().unwrap();
    bench.devices.seen(&with(1));
    assert_eq!(bench.devices.units[0].undo.len(), 1);
    bench.devices.seen(&with(2));
    assert_eq!(bench.sure(0, Ask::Undo { id })["ok"], false);
    assert_eq!(bench.get(0, "fan1.power"), 7000);
}

#[test]
fn a_source_and_its_controller_are_one_change() {
    let mut bench = Quadros::new();
    let chosen = Ask::Source {
        fan: 2,
        mode: 1,
        source: 3,
    };
    let id = bench.sure(0, chosen)["undo"].as_u64().unwrap();
    let both = |bench: &Quadros| (bench.get(0, "fan2.source"), bench.get(0, "fan2.mode"));
    assert_eq!((both(&bench), bench.writes()), ((3, 1), 1));
    bench.sure(0, Ask::Undo { id });
    assert_eq!((both(&bench), bench.writes()), ((0, 0), 2));
}

#[test]
fn switching_the_page_off_forgets_what_waits_but_not_a_write_that_began() {
    let mut bench = Quadros::new();
    bench.sure(0, power(7000));
    let tokens = [format!("once/{}untested", bench.ids[0])];
    let begun = bench.queue(0, power(8000), &tokens);
    let waiting = bench.queue(0, power(9000), &tokens);
    let write = bench.devices.next(bench.now, true).unwrap();
    bench.devices.answered(&[Event::Done], bench.now);
    bench.devices.forget_waiting();
    let events = bench.carry_out(&write);
    bench.devices.answered(&events, bench.now);
    bench.run(false);
    assert!(begun.try_recv().unwrap().contains("\"ok\":true"));
    assert!(waiting.try_recv().is_err());
    assert_eq!(bench.get(0, "fan1.power"), 8000);
}

#[test]
fn a_quadro_beside_an_aquaero_says_once_that_it_may_not_act() {
    let mut bench = Quadros::new();
    let aquaero = seen("66666", coldplate_proto::aquaero::USB_PRODUCT_ID, "aquaero");
    let quadros = ["11111-11111", "22222-22222"].map(quadro);
    bench.devices.seen(&[&quadros[..], &[aquaero]].concat());
    let serial = bench.devices.units[0].serial.clone();
    assert_eq!(serial, "66666");
    let view = bench.devices.view(&[], None, true);
    assert_eq!(view["devices"][0]["note"], Value::Null);
    let note = view["devices"][1]["note"].as_str().unwrap();

    let (reply, answered) = channel();
    let id = bench.ids[0].clone();
    bench.devices.ask(&id, power(7000).into(), reply, bench.now);
    bench.devices.units.remove(0);
    bench.run(false);
    let asked: Value = serde_json::from_str(&answered.try_recv().unwrap()).unwrap();
    let lines = asked["question"].as_array().unwrap();
    assert!(lines.iter().any(|line| line == note), "{asked}");
}

#[test]
fn readings_that_need_the_board_sensors_say_where_to_turn_them_on() {
    let mut linux = seen(
        "33333-33333",
        coldplate_proto::leakshield::USB_PRODUCT_ID,
        "LEAKSHIELD",
    );
    linux.hwmon = Some(coldplate_ipc::LinuxSensors {
        chip: "hwmon3".into(),
        usb_problem: String::new(),
        port: String::new(),
    });
    let mut devices = Devices::default();
    devices.seen(&[linux]);
    let trouble = |boards| devices.view(&[], None, boards)["devices"][0]["trouble"].clone();
    assert_eq!(trouble(true), "");
    assert!(trouble(false).as_str().unwrap().contains("sensor chips"));
}
