use super::*;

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

#[test]
fn an_unsafe_link_keeps_an_input_it_sets_from_every_software_sensor_and_override() {
    let mut f = fixture();
    f.session.set_mark(Some("demo".into()));
    let level = InputValue {
        id: "level".into(),
        name: "Level".into(),
        active: true,
        unit: Unit::Percent,
        decimals: 0,
        minimum: 0.0,
        maximum: 100.0,
        startup: 40.0,
        restore: true,
        controls: vec![InputControl::slider()],
        icon: String::new(),
    };
    handle(
        &mut f,
        Request::SetInputs {
            inputs: vec![level],
        },
    );
    let mut settings = coldplate_ipc::HomeAssistantSwitches {
        on: true,
        ..Default::default()
    };
    settings.access.control = true;
    settings.access.inputs.insert("level".into());
    assert_eq!(
        handle(&mut f, Request::SetHomeAssistant { settings }).reply,
        vec![Event::Done]
    );
    assert_eq!(feed(&mut f, 1, "input/level").reply, vec![Event::Done]);
    assert_eq!(feed(&mut f, 2, "input/level").reply, vec![Event::Done]);
    let strip = FanOverride {
        linked: true,
        scale_source: "host/input/level".into(),
        ..FanOverride::default()
    };
    assert_eq!(
        handle(
            &mut f,
            Request::SetStripOverride {
                strip: 1,
                settings: strip
            }
        )
        .reply,
        vec![Event::Done]
    );
    let take = |f: &mut Fixture, time| {
        f.session
            .sample(time, Some(&status_report()), vec![], Some(&mut f.port))
            .unwrap();
        let strip = f.port.overrides.last().map(|sent| sent[8].output_scale);
        (f.port.sent.last().unwrap()[1], strip)
    };
    let percent = Some(SoftwareSensorValue::Percent(4000));
    assert_eq!(take(&mut f, 1), (percent, Some(400)));
    assert!(f.session.assistant.problem.is_none());

    let fan = Fan::from_number(8).unwrap();
    let mut report = f.port.settings.clone();
    report.set_mode(fan, FanMode::Curve).unwrap();
    report
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    report.set(Setting::MaximumPower(fan), 10000).unwrap();
    report.set(Setting::FallbackPower(fan), 0).unwrap();
    f.port.settings = report.clone();
    f.session.device.as_mut().unwrap().settings = report;
    assert_eq!(take(&mut f, 2), (None, Some(1000)));
    assert!(f.session.assistant.problem.is_some());
}
