use super::*;

fn ask(f: &mut Fixture, ask: Ask) -> Asked {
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

#[test]
fn a_web_profile_switch_that_would_act_on_the_signal_output_waits_for_the_answer() {
    let mut f = fixture();
    let active = f.port.settings.get(Setting::ActiveProfile);
    let other: u8 = if active == 2 { 3 } else { 2 };
    confirmed_set(&mut f, "alarm.signal-output", 1);
    confirmed_set(&mut f, "alarm.sensor2", 1);
    handle(&mut f, Request::SaveProfile { profile: other });
    confirmed_set(&mut f, "alarm.sensor2", 0);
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
fn a_web_start_boost_reaches_the_followers_but_no_pump() {
    use crate::web::PageAsk;

    let mut f = fixture();
    let [pump, follower, leader] = [1, 2, 3].map(|n| Fan::from_number(n).unwrap());
    for fan in [pump, follower] {
        f.port
            .settings
            .set_mode(fan, FanMode::Follows(leader))
            .unwrap();
    }
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let boost = |pump_edit| PageAsk {
        action: Ask::Fan {
            fan: 3,
            key: "start-boost".into(),
            value: 1,
        },
        pump_edit,
        alarm_edit: None,
    };
    let question = f
        .session
        .asked(boost(None), Some(&mut f.port), f.start)
        .pump_edit;
    f.session.asked(boost(question), Some(&mut f.port), f.start);
    let boosted = [pump, follower, leader].map(|fan| f.port.settings.get(Setting::StartBoost(fan)));
    assert_eq!(boosted, [0, 1, 1]);
}

#[test]
fn a_web_edit_of_a_pump_leader_reviews_the_pump_and_the_signal_separately() {
    use crate::web::{Web, WebRequest};
    use serde_json::{Value, json};

    let (mut f, target) = stopped_follower();
    let pump = Fan::from_number(1).unwrap();
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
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
    assert!(first["pump_edit"].is_string(), "{first}");
    reply["pump_edit"] = first["pump_edit"].clone();
    connect_again(&mut f);
    sample_report(&mut f, 2, &status_report());
    let stale = page(&mut f, &reply);
    assert!(
        stale["error"].is_string() && stale["review"].is_null(),
        "{stale}"
    );

    let fresh = page(&mut f, &edit);
    assert!(fresh["pump_edit"].is_string(), "{fresh}");
    reply["pump_edit"] = fresh["pump_edit"].clone();
    let alarm = page(&mut f, &reply);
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
    assert_eq!(
        question.question,
        [coldplate_proto::octo::AlarmRisk::FanStill(first).to_string()]
    );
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
