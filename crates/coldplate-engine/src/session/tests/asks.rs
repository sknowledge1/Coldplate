use super::*;

pub(super) fn ask(f: &mut Fixture, ask: Ask) -> Asked {
    f.session.asked(ask.into(), Some(&mut f.port), f.start)
}

fn web_set(name: &str, value: i32, alarm_now: bool) -> Ask {
    Ask::Set {
        name: name.into(),
        value,
        alarm_now,
    }
}

#[test]
fn a_web_edit_queued_before_reconnect_never_reaches_the_new_connection() {
    use crate::web::{Web, WebRequest};

    let web = Web::none();
    for serial in ["12345-00042", "12345-00099"] {
        let mut f = fixture();
        let edit = Ask::Fan {
            fan: 8,
            key: "power".into(),
            value: 500,
        };
        let queued = Instant::now();
        let pending = WebRequest::Page(edit.clone().into(), queued);
        f.session.disconnected();
        let mut port = FakePort::new();
        let info = DeviceInfo {
            serial: serial.into(),
            ..octo()
        };
        f.session.connected(&mut port, info).unwrap();

        let now = Instant::now();
        let (_, reply) = web.answer_request(&mut f.session, pending, Some(&mut port), now);
        let refused: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(refused["ok"], false, "{reply}");
        assert!(refused["error"].is_string(), "{reply}");
        let fresh = now + SAVE_DELAY;
        f.session.tick(Some(&mut port), fresh).unwrap();
        assert!(port.log.is_empty(), "{:?}", port.log);

        let (_, reply) = web.answer_request(
            &mut f.session,
            WebRequest::Page(edit.into(), fresh),
            Some(&mut port),
            fresh,
        );
        let accepted: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(accepted["ok"], true, "{reply}");
        assert_eq!(port.log, ["write settings"]);
        assert_eq!(fan8_power(&port), 500);
    }
}

#[test]
fn the_web_page_clamps_an_out_of_range_point_and_keeps_the_curve_ordered() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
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
    confirmed_set(&mut f, "alarm.signal-output", 1);
    confirmed_set(&mut f, "alarm.sensor2.limit", 3500);
    confirmed_set(&mut f, "alarm.sensor2", 1);
    let mut report = status_report();
    report[0x3F..0x41].copy_from_slice(&3000_i16.to_be_bytes());
    sample_report(&mut f, 1, &report);
    let writes = f.port.log.len();

    let change = web_set("sensor2.offset", 1000, false);
    let question = ask(&mut f, change.clone());
    assert!(!question.question.is_empty());
    let mut reviewed = crate::web::PageAsk::from(change);
    reviewed.alarm_edit = Some(question.alarm_edit.unwrap());
    let old = ask(&mut f, web_set("sensor2.offset", 1000, true));
    assert!(matches!(
        old.outcome.reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert_eq!(f.port.log.len(), writes, "{:?}", f.port.log);
    assert_eq!(f.port.settings.get(offset), 0);

    let accepted = f.session.asked(reviewed, Some(&mut f.port), f.start);
    assert_eq!(accepted.outcome.reply, [Event::Done]);
    assert_eq!(f.port.settings.get(offset), 1000);
}

fn stopped_follower() -> (Fixture, Settings) {
    let [first, middle, last] = [1, 2, 3].map(|n| Fan::from_number(n).unwrap());
    let mut f = fixture();
    let report = &mut f.port.settings;
    report.set_mode(first, FanMode::Follows(middle)).unwrap();
    report.set_mode(middle, FanMode::Follows(last)).unwrap();
    report.set(Setting::SignalOutput, 1).unwrap();
    report.set(Setting::FanSpeedAlarm(first), 1).unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let mut target = f.port.settings.clone();
    target.set(Setting::PowerPreset(last), 5000).unwrap();
    (f, target)
}

#[test]
fn a_web_start_boost_or_limit_reaches_the_followers_but_no_pump() {
    let mut f = fixture();
    let [pump, follower, leader] = [1, 2, 3].map(|n| Fan::from_number(n).unwrap());
    for fan in [pump, follower] {
        f.port
            .settings
            .set_mode(fan, FanMode::Follows(leader))
            .unwrap();
    }
    for fan in [pump, follower, leader] {
        f.port
            .settings
            .set(Setting::MaximumPower(fan), 10_000)
            .unwrap();
    }
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let boost = Ask::Fan {
        fan: 3,
        key: "start-boost".into(),
        value: 1,
    };
    assert_eq!(ask(&mut f, boost).outcome.reply, [Event::Done]);
    let boosted = [pump, follower, leader].map(|fan| f.port.settings.get(Setting::StartBoost(fan)));
    assert_eq!(boosted, [0, 1, 1]);
    let highest = Setting::MaximumPower;
    let before = f.port.settings.get(highest(pump));
    let limit = Ask::Fan {
        fan: 3,
        key: "maximum-power".into(),
        value: before - 1000,
    };
    assert_eq!(ask(&mut f, limit).outcome.reply, [Event::Done]);
    let limited = [pump, follower, leader].map(|fan| f.port.settings.get(highest(fan)));
    assert_eq!(limited, [before, before - 1000, before - 1000]);
}

#[test]
fn a_web_edit_of_a_pump_leader_asks_only_about_the_signal() {
    use crate::web::{Web, WebRequest};
    use serde_json::{Value, json};

    let (mut f, target) = stopped_follower();
    let pump = Fan::from_number(1).unwrap();
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
    let leads = Setting::PowerPreset(Fan::from_number(3).unwrap());
    f.port.settings.set(leads, 8000).unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let web = Web::none();
    let page = |f: &mut Fixture, body: &Value| -> Value {
        let now = Instant::now();
        let pending = WebRequest::Page(serde_json::from_value(body.clone()).unwrap(), now);
        let (_, reply) = web.answer_request(&mut f.session, pending, Some(&mut f.port), now);
        serde_json::from_str(&reply).unwrap()
    };
    f.port.log.clear();
    let edit = json!({"do":"fan", "fan":3, "key":"power", "value":5000});
    let mut reply = edit.clone();
    let first = page(&mut f, &edit);
    assert!(first["alarm_edit"].is_string(), "{first}");
    reply["alarm_edit"] = first["alarm_edit"].clone();
    connect_again(&mut f);
    sample_report(&mut f, 2, &status_report());
    let stale = page(&mut f, &reply);
    assert!(
        stale["error"].is_string() && stale["review"].is_null(),
        "{stale}"
    );

    let alarm = page(&mut f, &edit);
    assert!(alarm["alarm_edit"].is_string(), "{alarm}");
    assert_eq!(
        alarm["review"],
        json!([coldplate_proto::octo::AlarmRisk::FanStill(pump).to_string()])
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    reply["alarm_edit"] = alarm["alarm_edit"].clone();
    let done = page(&mut f, &reply);
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings, target);
}

#[test]
fn a_profile_switch_checks_the_speed_alarm_at_the_end_of_a_follower_chain() {
    let (mut f, mut target) = stopped_follower();
    let before = f.port.settings.clone();
    let writes = f.port.writes.len();
    f.session
        .device
        .as_ref()
        .unwrap()
        .profiles
        .save(2, target.as_report())
        .unwrap();
    let switch = |alarm_now| Ask::SwitchProfile {
        profile: 2,
        alarm_now,
    };
    let question = ask(&mut f, switch(false));
    assert_eq!(f.port.writes.len(), writes);
    assert_eq!(question.switches, Some(2));
    let first = Fan::from_number(1).unwrap();
    let risk = coldplate_proto::octo::AlarmRisk::FanStill(first).to_string();
    let acts = "This profile would act on the signal output at once.";
    assert_eq!(question.question, [acts.to_string(), risk]);
    assert_eq!(f.port.settings, before);
    ask(&mut f, switch(true));
    target.set(Setting::ActiveProfile, 2).unwrap();
    assert_eq!(f.port.settings.as_report(), target.as_report());
}

fn refused_before_writing(f: &mut Fixture, change: Change) {
    let before = f.port.settings.clone();
    let writes = f.port.writes.len();
    let request = reviewed(f, change);
    let outcome = handle(f, request);
    assert!(
        matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
        "{:?}",
        outcome.reply
    );
    assert_eq!(f.port.writes.len(), writes);
    assert_eq!(f.port.settings, before);
}

#[test]
fn a_pump_gets_more_or_less_power_without_a_question() {
    let mut f = fixture();
    let pump = Fan::from_number(1).unwrap();
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
    f.port
        .settings
        .set_mode(pump, FanMode::PowerPreset)
        .unwrap();
    f.port
        .settings
        .set(Setting::PowerPreset(pump), 5000)
        .unwrap();
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    let hold = |power| Ask::Hold {
        fan: 1,
        power,
        stay: false,
    };
    let power = |f: &Fixture| f.port.settings.get(Setting::PowerPreset(pump));

    ask(&mut f, hold(6000));
    assert_eq!(power(&f), 6000);
    let slower = ask(&mut f, hold(4000));
    assert_eq!(slower.outcome.reply, [Event::Done]);
    assert_eq!(power(&f), 4000);
    let id = slower.undo.unwrap();
    ask(&mut f, Ask::Undo { id });
    assert_eq!(power(&f), 6000);
}

impl Fixture {
    pub(super) fn confirmed(&mut self, ask: Ask) -> Asked {
        let mut ask = crate::web::PageAsk::from(ask);
        ask.pump_edit = Some("profile".into());
        self.session.asked(ask, Some(&mut self.port), self.start)
    }
}

fn pump_profiles(name: &str) -> (Fixture, Setting) {
    let mut f = fixture();
    let fan = Fan::from_number(1).unwrap();
    f.port.names.set(NameSlot::Fan(fan), name).unwrap();
    f.port.settings.set_mode(fan, FanMode::PowerPreset).unwrap();
    let power = Setting::PowerPreset(fan);
    f.port.settings.set(power, 8000).unwrap();
    connect_again(&mut f);
    let mut slower = f.port.settings.clone();
    let device = f.session.device.as_ref().unwrap();
    device.profiles.save(1, slower.as_report()).unwrap();
    slower.set(power, 4000).unwrap();
    device.profiles.save(2, slower.as_report()).unwrap();
    (f, power)
}

#[test]
fn a_profile_that_slows_a_pump_asks_and_undo_asks_once_too() {
    let switch = |profile| Ask::SwitchProfile {
        profile,
        alarm_now: false,
    };
    let (mut f, power) = pump_profiles("Rear");
    assert_eq!(ask(&mut f, switch(2)).switches, None);
    assert_eq!(f.port.settings.get(power), 4000);

    let (mut f, power) = pump_profiles("Pump");
    let asked = ask(&mut f, switch(2));
    assert_eq!(
        (asked.switches, f.port.settings.get(power)),
        (Some(2), 8000)
    );
    let line = "Pump: can go down to 40 % (now at least 80 %)";
    assert_eq!(asked.question, [line]);
    f.confirmed(switch(2));
    assert_eq!(f.port.settings.get(power), 4000);
    let id = ask(&mut f, switch(1)).undo.unwrap();
    assert_eq!(f.port.settings.get(power), 8000);
    assert_eq!(ask(&mut f, Ask::Undo { id }).switches, Some(2));
    assert_eq!(f.port.settings.get(power), 8000);
    let undone = f.confirmed(Ask::Undo { id });
    assert_eq!((undone.undo, f.port.settings.get(power)), (None, 4000));
    let again = ask(&mut f, Ask::Undo { id }).outcome.reply;
    assert!(matches!(again[..], [Event::Failed { .. }]));
}

#[test]
fn undo_of_a_switch_cannot_be_undone_again_past_the_pump_question() {
    let (mut f, power) = pump_profiles("Pump");
    let device = f.session.device.as_mut().unwrap();
    device
        .profiles
        .save(1, device.settings.as_report())
        .unwrap();
    let mut saved = device.settings.clone();
    saved.set(power, 7000).unwrap();
    device.profiles.save(1, saved.as_report()).unwrap();
    let switch = Ask::SwitchProfile {
        profile: 2,
        alarm_now: false,
    };
    assert_eq!(ask(&mut f, switch.clone()).switches, Some(2));
    f.confirmed(switch);
    assert_eq!(f.port.settings.get(power), 4000);
    let restored = ask(&mut f, Ask::RestoreReplaced);
    assert_eq!(restored.outcome.reply, [Event::Done]);
    assert_eq!(f.port.settings.get(power), 8000);
    assert_eq!(restored.undo, None);
}

#[test]
fn a_global_profile_asks_by_hand_and_otherwise_names_the_slower_pump_in_the_log() {
    for by_hand in [true, false] {
        let (mut f, power) = pump_profiles("Pump");
        sample_report(&mut f, 1, &status_report());
        sample_report(&mut f, 2, &status_report());
        let profiles = &mut f.session.config.play.profiles;
        profiles.profiles[0].actions = vec![device_profile(1)];
        profiles.profiles[2].actions = vec![device_profile(2)];
        profiles.profiles[3].actions = vec![device_profile(1), device_profile(2)];
        let switch = |profile| Ask::SwitchGlobal { profile };
        if by_hand {
            for global in [3, 4] {
                let asked = ask(&mut f, switch(global));
                assert_eq!((asked.switches, asked.question.len()), (Some(global), 1));
            }
            assert_eq!(
                (f.session.active_profile, f.port.settings.get(power)),
                (1, 8000)
            );
            f.confirmed(switch(3));
            let id = ask(&mut f, switch(1)).undo.unwrap();
            assert_eq!(f.port.settings.get(power), 8000);
            assert_eq!(ask(&mut f, Ask::Undo { id }).switches, Some(3));
            f.confirmed(Ask::Undo { id });
        } else {
            let (profile, again, ask) = (3, false, false);
            let request = Request::SwitchGlobalProfile {
                profile,
                again,
                ask,
            };
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        }
        assert_eq!(
            (f.session.active_profile, f.port.settings.get(power)),
            (3, 4000)
        );
        let line = "Pump output 1 can now go down to 40 %, before it was 80 %.";
        assert!(super::copies::logged(&f).contains(line));
    }
}

#[test]
fn the_web_page_loads_a_quadro_profile_without_a_question_and_asks_for_the_octo_as_before() {
    let (mut f, power) = pump_profiles("Pump");
    sample_report(&mut f, 1, &status_report());
    sample_report(&mut f, 2, &status_report());
    let on_quadro = Deed::DeviceProfile {
        profile: 2,
        serial: "quadro/00001-00002".into(),
    };
    let profiles = &mut f.session.config.play.profiles;
    profiles.profiles[1].actions = vec![on_quadro.clone()];
    profiles.profiles[2].actions = vec![device_profile(2), on_quadro];
    let quadro = |f: &Fixture| f.session.quadro_profile("00001-00002");

    let alone = ask(&mut f, Ask::SwitchGlobal { profile: 2 });
    assert_eq!(
        (alone.outcome.reply, alone.switches),
        (vec![Event::Done], None)
    );
    assert_eq!(quadro(&f), Some(2));
    f.session.quadro_profile_chosen("00001-00002");

    let both = ask(&mut f, Ask::SwitchGlobal { profile: 3 });
    assert_eq!((both.switches, both.question.len()), (Some(3), 1));
    assert_eq!((quadro(&f), f.port.settings.get(power)), (None, 8000));
    f.confirmed(Ask::SwitchGlobal { profile: 3 });
    assert_eq!((quadro(&f), f.port.settings.get(power)), (Some(2), 4000));
}

#[test]
fn a_global_profile_that_comes_back_to_the_loaded_one_asks_too() {
    let (mut f, power) = pump_profiles("Pump");
    let mut stored = f.port.settings.clone();
    let device = f.session.device.as_ref().unwrap();
    device.profiles.save(2, stored.as_report()).unwrap();
    stored.set(power, 4000).unwrap();
    device.profiles.save(1, stored.as_report()).unwrap();
    let chosen = &mut f.session.config.play.profiles.profiles[2];
    chosen.actions = vec![device_profile(2), device_profile(1)];
    let asked = ask(&mut f, Ask::SwitchGlobal { profile: 3 });
    assert_eq!((asked.switches, asked.question.len()), (Some(3), 1));
    assert_eq!(f.port.settings.get(power), 8000);
}

#[test]
fn restoring_a_pump_leader_needs_both_answers() {
    let (mut f, target) = stopped_follower();
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(1).unwrap()), "Pump")
        .unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let restore = |force, alarm_now| Change::Restore {
        settings: hex::encode(target.as_report()),
        force,
        alarm_now,
    };
    refused_before_writing(&mut f, restore(false, true));
    refused_before_writing(&mut f, restore(true, false));
    let request = reviewed(&f, restore(true, true));
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(f.port.settings, target);
}

#[test]
fn importing_a_leader_change_needs_the_alarm_for_the_right_follower() {
    use coldplate_ipc::octo::Alarm;

    let (mut f, target) = stopped_follower();
    let import = |alarms| Change::Import {
        settings: hex::encode(target.as_report()),
        names: None,
        lower: false,
        floors: Vec::new(),
        alarms,
    };
    refused_before_writing(&mut f, import(Vec::new()));
    refused_before_writing(&mut f, import(vec![Alarm::FanStill(2)]));
    let request = reviewed(&f, import(vec![Alarm::FanStill(1)]));
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(f.port.settings, target);
}

#[test]
fn the_web_page_takes_a_pump_mark_away_only_for_the_question_it_showed() {
    use crate::web::{Web, WebRequest};

    let mut f = fixture();
    let fan = |number| Fan::from_number(number).unwrap();
    f.port.names.set(NameSlot::Fan(pump()), "Coolant").unwrap();
    f.port
        .settings
        .set_mode(pump(), FanMode::Follows(fan(3)))
        .unwrap();
    f.port
        .settings
        .set_mode(fan(3), FanMode::Follows(fan(5)))
        .unwrap();
    connect_again(&mut f);
    let web = Web::none();
    let page = |f: &mut Fixture, body: &str| -> serde_json::Value {
        let ask = serde_json::from_str(body).unwrap();
        let now = Instant::now();
        let (_, reply) = web.answer_request(
            &mut f.session,
            WebRequest::Page(ask, now),
            Some(&mut f.port),
            now,
        );
        serde_json::from_str(&reply).unwrap()
    };

    let marked = page(&mut f, r#"{"do":"pump","fan":7,"on":true}"#);
    assert_eq!(marked["ok"], true, "{marked}");
    assert_eq!(f.session.pump_mark_list()[6], Some(true));

    for unconfirmed in [
        r#"{"do":"pump","fan":7,"on":false}"#,
        r#"{"do":"pump","fan":7,"on":false,"alarm-now":true}"#,
        r#"{"do":"pump","fan":7,"on":false,"unmark":"7.1.0."}"#,
    ] {
        let asked = page(&mut f, unconfirmed);
        assert_eq!(asked["ok"], false, "{unconfirmed}: {asked}");
        assert_eq!(asked["unmark"], "7.1.0.3-7,5-7", "{unconfirmed}: {asked}");
        assert_eq!(asked["question"].as_array().unwrap().len(), 3, "{asked}");
        assert_eq!(f.session.pump_mark_list()[6], Some(true), "{unconfirmed}");
    }

    handle(
        &mut f,
        Request::MarkPump {
            fan: 5,
            pump: Some(true),
        },
    );
    let stale = page(
        &mut f,
        r#"{"do":"pump","fan":7,"on":false,"unmark":"7.1.0.3-7,5-7"}"#,
    );
    assert_eq!(stale["ok"], false, "{stale}");
    assert_eq!(stale["unmark"], "7.1.0.3-7", "{stale}");
    assert_eq!(f.session.pump_mark_list()[6], Some(true));

    let confirmed = page(
        &mut f,
        r#"{"do":"pump","fan":7,"on":false,"unmark":"7.1.0.3-7"}"#,
    );
    assert_eq!(confirmed["ok"], true, "{confirmed}");
    assert_eq!(f.session.pump_mark_list()[6], None);
}

#[test]
fn undo_takes_web_changes_back_one_by_one_from_the_newest() {
    let mut f = fixture();
    let power = |value| Ask::Fan {
        fan: 8,
        key: "power".into(),
        value,
    };
    let before = fan8_power(&f.port);
    let first = ask(&mut f, power(500)).undo.unwrap();
    let second = ask(&mut f, power(700)).undo.unwrap();
    let refused = ask(&mut f, Ask::Undo { id: first });
    assert!(!refused.outcome.reply.contains(&Event::Done));
    assert_eq!(fan8_power(&f.port), 700);
    let back = ask(&mut f, Ask::Undo { id: second });
    assert!(back.outcome.reply.contains(&Event::Done));
    assert_eq!((fan8_power(&f.port), back.undo), (500, None));
    let again = ask(&mut f, Ask::Undo { id: second });
    assert!(!again.outcome.reply.contains(&Event::Done));
    let back = ask(&mut f, Ask::Undo { id: first });
    assert!(back.outcome.reply.contains(&Event::Done));
    assert_eq!(fan8_power(&f.port), before);
}

pub(super) fn offsets(f: &Fixture) -> [i16; 8] {
    let now = f
        .session
        .overrides_now(f.session.reading.0.as_ref(), &|_| None);
    std::array::from_fn(|fan| now[fan].output_offset / 100)
}

pub(super) fn set(f: &mut Fixture, fan: u8, key: &str, value: i32) -> Asked {
    let key = key.into();
    ask(f, Ask::Fan { fan, key, value })
}

pub(super) fn mark(fan: u8, on: bool) -> Ask {
    let unmark = None;
    Ask::Pump { fan, on, unmark }
}

#[test]
fn one_trim_moves_every_fan_but_no_pump_and_nothing_a_pump_follows() {
    let mut f = fixture();
    for (fan, mode) in [(1, 0), (2, 0), (3, 3), (4, 2)] {
        set(&mut f, fan, "mode", mode);
    }
    ask(&mut f, mark(3, true));
    set(&mut f, 2, "power", 3000);
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    sample_report(&mut f, 1, &super::overrides::status_at(5000, &neutral));
    let trimmed = ask(&mut f, Ask::Trim { offset: -10.0 });
    assert!(trimmed.outcome.reply.contains(&Event::Done), "{trimmed:?}");
    assert_eq!(offsets(&f)[..4], [0, -10, 0, -10]);
    let id = trimmed.undo.unwrap();
    ask(&mut f, Ask::Undo { id });
    assert_eq!(offsets(&f), [0; 8]);
}

#[test]
fn an_override_slows_a_pump_without_a_question_and_so_does_its_undo() {
    let mut f = fixture();
    set(&mut f, 1, "mode", 3 + 1);
    set(&mut f, 2, "mode", 0);
    ask(&mut f, mark(1, true));
    let offset = |output_offset| Ask::Override {
        fan: 2,
        input_offset: 0.0,
        output_offset,
        output_scale: 1.0,
    };
    let faster = ask(&mut f, offset(10.0));
    assert_eq!(offsets(&f)[1], 10);
    let id = faster.undo.unwrap();
    for (slower, after) in [(Ask::Undo { id }, 0), (offset(-10.0), -10)] {
        assert_eq!(ask(&mut f, slower).outcome.reply, [Event::Done]);
        assert_eq!(offsets(&f)[1], after);
    }
}

#[test]
fn a_trim_adds_to_a_fans_own_offset_and_leaves_it_behind() {
    let mut f = fixture();
    let own = Ask::Override {
        fan: 1,
        input_offset: 0.0,
        output_offset: 20.0,
        output_scale: 1.0,
    };
    for fan in [1, 2] {
        set(&mut f, fan, "mode", 0);
        set(&mut f, fan, "power", 4000);
    }
    ask(&mut f, own);
    ask(&mut f, Ask::Trim { offset: 10.0 });
    assert_eq!(offsets(&f)[..2], [30, 10]);
    ask(&mut f, Ask::Trim { offset: 0.0 });
    assert_eq!(offsets(&f)[..2], [20, 0]);
}

#[test]
fn cooler_does_not_start_an_output_that_is_switched_off() {
    let mut f = fixture();
    for fan in [1, 2] {
        set(&mut f, fan, "mode", 0);
        set(&mut f, fan, "power", 3000);
    }
    set(&mut f, 1, "power", 0);
    ask(&mut f, Ask::Trim { offset: 10.0 });
    assert_eq!(offsets(&f)[..2], [0, 10]);
    set(&mut f, 2, "power", 0);
    assert_eq!(offsets(&f)[..2], [0, 0]);
}

#[test]
fn undo_is_refused_once_the_value_or_the_profile_changed_elsewhere() {
    let mut f = fixture();
    set(&mut f, 8, "mode", 0);
    let id = set(&mut f, 8, "power", 5000).undo.unwrap();
    confirmed_set(&mut f, "fan8.power", 7000);
    let refused = ask(&mut f, Ask::Undo { id });
    assert!(!refused.outcome.reply.contains(&Event::Done));
    assert_eq!(fan8_power(&f.port), 7000);

    let id = set(&mut f, 8, "power", 5000).undo.unwrap();
    let mut other = f.port.settings.clone();
    let active = other.get(Setting::ActiveProfile);
    let next = if active == 2 { 3 } else { 2 };
    other.set(Setting::ActiveProfile, next).unwrap();
    f.session.device.as_mut().unwrap().settings = other;
    let refused = ask(&mut f, Ask::Undo { id });
    assert!(!refused.outcome.reply.contains(&Event::Done));
    assert_eq!(fan8_power(&f.port), 5000);
}

#[test]
fn a_new_name_that_marks_a_pump_offers_no_undo() {
    let mut f = fixture();
    let name = |name: &str| Ask::Name {
        slot: "fan8".into(),
        name: name.into(),
    };
    assert!(ask(&mut f, name("Side")).undo.is_some());
    assert_eq!(ask(&mut f, name("Pump two")).undo, None);
}

#[test]
fn a_whole_curve_is_written_at_once_and_undone_at_once() {
    let mut f = fixture();
    let curve = |f: &Fixture| {
        let settings = &f.session.device.as_ref().unwrap().settings;
        crate::fans::curve_of(settings, Fan::from_number(1).unwrap())
    };
    let before = curve(&f);
    let bent: Vec<(i32, i32)> = before
        .iter()
        .map(|at| (at.0, (at.1 + 700).min(10_000)))
        .collect();
    let short = Ask::Curve {
        fan: 1,
        points: bent[1..].to_vec(),
    };
    assert!(!ask(&mut f, short).outcome.reply.contains(&Event::Done));
    let done = ask(
        &mut f,
        Ask::Curve {
            fan: 1,
            points: bent.clone(),
        },
    );
    assert_eq!(curve(&f), bent);
    ask(
        &mut f,
        Ask::Undo {
            id: done.undo.unwrap(),
        },
    );
    assert_eq!(curve(&f), before);
}

#[test]
fn holding_a_fan_is_one_change_and_undo_brings_its_controller_and_preset_back() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
    f.port.settings.set(Setting::Mode(fan), 2).unwrap();
    f.port.settings.set(Setting::PowerPreset(fan), 900).unwrap();
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    let both = |f: &Fixture| {
        let get = |setting| f.port.settings.get(setting);
        (get(Setting::Mode(fan)), get(Setting::PowerPreset(fan)))
    };
    let held = ask(
        &mut f,
        Ask::Hold {
            fan: 8,
            power: 4300,
            stay: false,
        },
    );
    assert_eq!(both(&f), (0, 4300));
    let id = held.undo.unwrap();
    assert!(ask(&mut f, Ask::Undo { id }).undo.is_none());
    assert_eq!(both(&f), (2, 900));
}

#[test]
fn an_octo_has_no_controller_to_choose_from() {
    let mut f = fixture();
    let asked = ask(&mut f, Ask::Controller { fan: 1, to: 65 });
    assert!(
        matches!(asked.outcome.reply.as_slice(), [Event::Failed { .. }]),
        "{:?}",
        asked.outcome.reply
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn a_curve_or_source_the_octo_cannot_take_never_reaches_it() {
    let mut f = fixture();
    let made = |from, to, high| Ask::MakeCurve {
        fan: 1,
        from,
        to,
        low: 3000,
        high,
        shape: 0,
    };
    let chosen = Ask::Source {
        fan: 1,
        mode: 1,
        source: 0,
    };
    let wrong = [
        made(i32::MIN, i32::MAX, 9000),
        made(4000, 3000, 9000),
        made(0, 20_000, 9000),
        chosen,
    ];
    for one in wrong {
        let asked = ask(&mut f, one);
        assert!(matches!(
            asked.outcome.reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    let done = ask(&mut f, made(2500, 4000, i32::MAX));
    assert!(done.outcome.reply.contains(&Event::Done), "{done:?}");
    let fan = Fan::from_number(1).unwrap();
    let curve = crate::fans::curve_of(&f.port.settings, fan);
    assert!(curve.iter().all(|point| point.1 <= 10_000), "{curve:?}");
}

#[test]
fn quieter_ends_when_the_web_page_is_switched_off() {
    let mut f = fixture();
    f.session.config.service.web.on = true;
    set(&mut f, 1, "mode", 0);
    set(&mut f, 1, "power", 5000);
    ask(&mut f, Ask::Trim { offset: -20.0 });
    assert_eq!(offsets(&f)[0], -20);
    let mut settings = f.session.config.service.clone();
    settings.web.on = false;
    let told = handle(&mut f, Request::SetService { settings });
    assert_eq!(offsets(&f)[0], 0);
    let trims = told.broadcast.iter().filter_map(|event| match event {
        Event::Overrides { trim, .. } => Some(*trim),
        _ => None,
    });
    assert_eq!(trims.collect::<Vec<_>>(), [0.0]);
}

#[test]
fn quieter_ends_when_the_service_stops_and_each_fans_own_offset_stays() {
    let mut f = fixture();
    let own = Ask::Override {
        fan: 1,
        input_offset: 0.0,
        output_offset: 5.0,
        output_scale: 1.0,
    };
    for fan in [1, 2] {
        set(&mut f, fan, "mode", 0);
        set(&mut f, fan, "power", 5000);
    }
    ask(&mut f, own);
    ask(&mut f, Ask::Trim { offset: -20.0 });
    let neutral = super::overrides::status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
    sample_report(&mut f, 1, &neutral);
    let sent = |f: &Fixture| f.port.overrides.last().unwrap()[..2].to_vec();
    let of =
        |held: Vec<Override>| -> Vec<i16> { held.iter().map(|one| one.output_offset).collect() };
    assert_eq!(of(sent(&f)), [-1500, -2000]);
    f.session.finish(Some(&mut f.port));
    assert_eq!(of(sent(&f)), [500, 0]);
}

#[test]
fn one_packet_ends_quieter_and_the_linked_parts_that_lower_a_fan() {
    let mut f = fixture();
    for fan in [1, 2] {
        set(&mut f, fan, "mode", 0);
        set(&mut f, fan, "power", 5000);
    }
    let level = coldplate_ipc::InputValue {
        minimum: -50.0,
        ..super::overrides::input("level")
    };
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![level],
        },
    );
    let (id, value) = ("level".into(), -10.0);
    handle(&mut f, Request::SetInput { id, value });
    let settings = FanOverride {
        linked: true,
        output_source: "host/input/level".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetOverride {
            fan: 2,
            settings,
            confirmed: false,
        },
    );
    ask(&mut f, Ask::Trim { offset: -20.0 });
    let neutral = super::overrides::status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
    sample_report(&mut f, 1, &neutral);
    let of = |f: &Fixture| -> Vec<i16> {
        f.port.overrides.last().unwrap()[..2]
            .iter()
            .map(|one| one.output_offset)
            .collect()
    };
    assert_eq!(of(&f), [-2000, -3000]);
    let before = f.port.overrides.len();
    f.session.finish(Some(&mut f.port));
    assert_eq!(of(&f), [0, 0]);
    assert_eq!(f.port.overrides.len(), before + 1);
}

#[test]
fn a_stop_without_quieter_sends_no_overrides() {
    let mut f = fixture();
    let before = f.port.overrides.len();
    f.session.finish(Some(&mut f.port));
    assert_eq!(f.port.overrides.len(), before);
}

#[test]
fn a_marked_pump_loses_or_changes_its_software_sensor_only_with_the_confirmation_the_page_sends() {
    let mut f = fixture();
    let [leader, pump] = [1, 2].map(|n| Fan::from_number(n).unwrap());
    f.port.settings.set_mode(leader, FanMode::Curve).unwrap();
    f.port
        .settings
        .set_mode(pump, FanMode::Follows(leader))
        .unwrap();
    f.port.settings.set(Setting::Source(leader), 5).unwrap();
    let fallback = Setting::FallbackPower(leader);
    f.port.settings.set(fallback, 3000).unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let first = Some("hwmon/cpu/temp1".to_owned());
    let other = Some("nvidia/gpu0/temperature".to_owned());
    let kept = |f: &Fixture| f.session.config.software_sensors[0].clone();
    let direct = |f: &mut Fixture, source: &Option<String>, confirmed| {
        let request = Request::SetSoftwareSensor {
            sensor: 1,
            source: source.clone(),
            confirmed,
        };
        handle(f, request).reply
    };
    for source in [&first, &None, &first] {
        assert_eq!(direct(&mut f, source, false), [Event::Done]);
    }
    assert_eq!(ask(&mut f, mark(2, true)).outcome.reply, [Event::Done]);
    assert_eq!(direct(&mut f, &first, false), [Event::Done]);

    let older = r#"{"type":"set-software-sensor","sensor":1,"source":null}"#;
    let older: Request = serde_json::from_str(older).unwrap();
    let refused = handle(&mut f, older).reply;
    assert!(
        matches!(&refused[..], [Event::Failed { message }] if message.contains("Pump output 2") && message.contains("30 %")),
        "{refused:?}"
    );
    let refused = direct(&mut f, &other, false);
    assert!(matches!(&refused[..], [Event::Failed { .. }]));

    let speed = Some("hwmon/board/fan1".to_owned());
    for next in [&other, &speed, &first, &None] {
        let source = next.clone();
        let done = ask(&mut f, Ask::SoftwareSource { sensor: 1, source });
        assert_eq!(done.outcome.reply, [Event::Done]);
        assert_eq!(&kept(&f), next);
    }

    assert_eq!(direct(&mut f, &first, true), [Event::Done]);
    f.session.disconnected();
    for confirmed in [false, true] {
        let refused = direct(&mut f, &None, confirmed);
        assert!(matches!(&refused[..], [Event::Failed { .. }]));
        assert_eq!(kept(&f), first);
    }

    f.port.settings.set(fallback, 10_000).unwrap();
    connect_again(&mut f);
    assert_eq!(direct(&mut f, &None, false), [Event::Done]);
    assert_eq!(kept(&f), None);
}
