use super::*;

pub(super) fn remote_fixture() -> Fixture {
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
        handle(
            &mut f,
            Request::SetVirtualSensors {
                sensors,
                protocol: PROTOCOL
            }
        )
        .reply,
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
                source: None,
                confirmed: true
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
fn settings_that_let_a_remote_value_stop_a_fan_cannot_be_kept_and_the_load_still_waits() {
    let mut f = remote_fixture();
    assert_eq!(feed(&mut f, 1, "remote/room").reply, vec![Event::Done]);
    let fan = Fan::from_number(8).unwrap();
    let mut found = f.port.settings.clone();
    found.set_mode(fan, FanMode::Curve).unwrap();
    found
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    found.set(Setting::MaximumPower(fan), 10000).unwrap();
    found.set(Setting::FallbackPower(fan), 0).unwrap();
    let profile_1 = load_waiting_behind_the_restart_question(&mut f, found);
    let kept = handle(&mut f, Request::KeepDeviceSettings { shown: None });
    assert!(
        matches!(kept.reply.as_slice(), [Event::Failed { .. }]),
        "{:?}",
        kept.reply
    );
    profile_1_comes_back(&mut f, profile_1);
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
}

#[test]
fn a_manual_switch_cannot_load_a_profile_that_gives_a_pump_a_remote_value() {
    let mut f = remote_fixture();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    assert_eq!(feed(&mut f, 1, "remote/room").reply, vec![Event::Done]);
    let mut stored = f.port.settings.clone();
    stored.set_mode(pump(), FanMode::Curve).unwrap();
    stored
        .set(Setting::Source(pump()), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    let device = f.session.device.as_ref().unwrap();
    device.profiles.save(3, stored.as_report()).unwrap();
    let switch = |f: &mut Fixture| {
        f.port.log.clear();
        let request = Request::SwitchProfile {
            profile: 3,
            alarm_now: false,
            put_back: None,
        };
        handle(f, request).reply
    };
    let before = f.port.settings.clone();
    assert_ne!(before.get(Setting::ActiveProfile), 3);
    let refused = switch(&mut f);
    assert!(
        matches!(&refused[..], [Event::Failed { .. }]),
        "{refused:?}"
    );
    assert_eq!(f.port.settings, before);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    let unbind = Request::SetSoftwareSensor {
        sensor: 1,
        source: None,
        confirmed: true,
    };
    assert_eq!(handle(&mut f, unbind).reply, vec![Event::Done]);
    let loaded = switch(&mut f);
    assert!(loaded.contains(&Event::Done), "{loaded:?}");
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert_eq!(f.port.settings.mode(pump()), FanMode::Curve);
}

#[test]
fn a_remote_profile_cannot_change_a_pump_or_an_alarm_or_keep_the_start_profile() {
    let mut f = remote_fixture();
    let [watched, middle, leader, relay, drive] =
        [1, 2, 3, 4, 5].map(|n| Fan::from_number(n).unwrap());
    for (fan, follows) in [
        (watched, middle),
        (middle, leader),
        (pump(), relay),
        (relay, drive),
    ] {
        f.port
            .settings
            .set_mode(fan, FanMode::Follows(follows))
            .unwrap();
    }
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(watched), 1)
        .unwrap();
    connect_again(&mut f);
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
    let writes = f.port.writes.len();
    for (setting, reason) in [
        (Setting::PowerPreset(pump()), "reaches-pump"),
        (Setting::FanSpeedAlarm(fan), "alarm-change"),
        (Setting::PowerPreset(leader), "alarm-change"),
        (Setting::PowerPreset(drive), "reaches-pump"),
    ] {
        let mut bad = target.clone();
        bad.set(setting, 1).unwrap();
        store(&f, &bad);
        let refusal = load(&mut f);
        assert_eq!(refusal["ok"], false);
        assert_eq!(refusal["code"], reason, "{refusal}");
        assert_eq!(f.port.writes.len(), writes);
        assert_eq!(f.port.settings, before);
    }
    store(&f, &target);
    let start = f.session.state.stored.profile;
    super::copies::no_room_for_copies(&f);
    let result = load(&mut f);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(f.session.state.stored.profile, start);
    assert_eq!(fan8_power(&f.port), 2500);
    assert!(super::copies::logged(&f).contains("before an automatic change"));
}

#[test]
fn a_remote_profile_loads_on_a_quadro_and_keeps_the_rules_of_the_octo() {
    let mut f = remote_fixture();
    let on = |number: u16| Deed::DeviceProfile {
        profile: 2,
        serial: format!("quadro/00001-{number:05}"),
    };
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![on(2)];
    profiles.profiles[2].actions = vec![on(3), device_profile(2)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    let accounts = &mut f.session.config.accounts.home_assistant;
    let access = &mut accounts.get_mut("demo").unwrap().access;
    access.profiles.extend([1, 2, 3]);
    let load = |f: &mut Fixture, profile| {
        assistant_command(
            f,
            serde_json::json!({"do":"load-profile","seen":1,"profile":profile}),
        )
    };
    let waiting = |f: &Fixture| f.session.quadros_to_load();

    assert_eq!(load(&mut f, 3)["code"], "not-settled");
    assert!(waiting(&f).is_empty());
    let both = &mut f.session.config.play.profiles.profiles[2].actions;
    let octo = both.pop().unwrap();
    let choice = serde_json::json!({"do":"load-profile","seen":1,"profile":2});
    let choice = serde_json::from_value(choice).unwrap();
    let (events, reply) = f.session.apply_home_assistant(choice, None, f.start);
    assert_eq!(reply, r#"{"ok":true}"#);
    assert_eq!(waiting(&f), ["00001-00002"]);
    let told = events.iter().find_map(|event| match event {
        Event::GlobalProfiles { active, status, .. } => status.notice(*active),
        _ => None,
    });
    assert!(told.is_some_and(|told| told.contains("waiting for its QUADRO")));
    let result = load(&mut f, 3);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(waiting(&f), ["00001-00003"], "the newer choice counts");

    f.session.config.play.profiles.profiles[2]
        .actions
        .push(octo);
    f.session.active_profile = 1;
    f.session
        .sample(1, Some(&status_report()), vec![], Some(&mut f.port))
        .unwrap();
    f.session.reading.0 = Status::parse(&status_report()).ok();
    f.session.quadro_profile_chosen("00001-00003");
    let store = |f: &Fixture, settings: &Settings| {
        let device = f.session.device.as_ref().unwrap();
        device.profiles.save(2, settings.as_report()).unwrap();
    };
    let now = f.port.settings.clone();
    let mut alarm = now.clone();
    let fan = Fan::from_number(8).unwrap();
    alarm.set(Setting::FanSpeedAlarm(fan), 1).unwrap();
    store(&f, &alarm);
    assert_eq!(load(&mut f, 3)["code"], "alarm-change");
    assert!(waiting(&f).is_empty());
    assert_eq!((f.session.active_profile, &f.port.settings), (1, &now));
    store(&f, &now);
    let result = load(&mut f, 3);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(waiting(&f), ["00001-00003"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
}

#[test]
fn a_remote_global_profile_for_the_active_device_profile_leaves_unsaved_settings_alone() {
    let mut f = remote_fixture();
    handle(&mut f, Request::SaveProfile { profile: 1 });
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(1)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    let accounts = &mut f.session.config.accounts.home_assistant;
    accounts.get_mut("demo").unwrap().access.profiles.insert(2);
    f.session
        .sample(1, Some(&status_report()), vec![], Some(&mut f.port))
        .unwrap();
    handle(&mut f, set("fan8.power", 4200));
    let (settings, writes) = (f.port.settings.clone(), f.port.writes.len());
    let result = assistant_command(
        &mut f,
        serde_json::json!({"do":"load-profile","seen":1,"profile":2}),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(f.session.active_profile, 2);
    assert_eq!(f.port.writes.len(), writes);
    assert_eq!(f.port.settings, settings);
}

fn remote_restart(choice: RestartChoice, follows: bool) -> (Fixture, Settings, Settings) {
    let mut f = remote_fixture();
    let mut service = f.session.config.service.clone();
    service.restart = choice;
    handle(&mut f, Request::SetService { settings: service });
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    assert_eq!(feed(&mut f, 1, "remote/room").reply, [Event::Done]);
    let mut safe = f.port.settings.clone();
    safe.set(Setting::PowerPreset(pump()), 4500).unwrap();
    let mut remote = safe.clone();
    let source = if follows {
        let fan = Fan::from_number(3).unwrap();
        remote.set_mode(pump(), FanMode::Follows(fan)).unwrap();
        fan
    } else {
        pump()
    };
    remote.set_mode(source, FanMode::Curve).unwrap();
    remote
        .set(Setting::Source(source), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    remote.set(Setting::HoldMinimumPower(source), 1).unwrap();
    remote.set(Setting::MinimumPower(source), 3000).unwrap();
    remote.set(Setting::MaximumPower(source), 10000).unwrap();
    remote.set(Setting::FallbackPower(source), 10000).unwrap();
    sample_report(&mut f, 1, &before_restart());
    f.port.log.clear();
    (f, safe, remote)
}

fn replace_first_profile(f: &mut Fixture, settings: &Settings) {
    let device = f.session.device.as_ref().unwrap();
    device.profiles.save(1, settings.as_report()).unwrap();
    last_settings(f, settings);
}

fn recover_local_preset(f: &mut Fixture, safe: Settings, choice: RestartChoice) {
    replace_first_profile(f, &safe);
    sample_report(f, 2, &after_restart());
    let events = sample_report(f, 3, &later(&after_restart(), 1, None));
    if choice == RestartChoice::Ask {
        assert!(f.port.log.is_empty());
        let notice = notice_in(&events).flatten().unwrap();
        let answer = handle(
            f,
            Request::SwitchProfile {
                profile: notice.profile,
                alarm_now: false,
                put_back: Some(coldplate_ipc::ShownNotice {
                    serial: octo().serial,
                    notice,
                }),
            },
        );
        assert_eq!(answer.reply, [Event::Done]);
    }
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings, safe);
    assert!(f.session.changed_notice().is_none());
}

#[test]
fn a_safe_profile_can_replace_a_live_remote_pump_after_restart() {
    for choice in [RestartChoice::PutBack, RestartChoice::Ask] {
        let (mut f, safe, remote) = remote_restart(choice, true);
        f.port.settings = remote;
        recover_local_preset(&mut f, safe, choice);
    }
}

#[test]
fn a_bad_unrelated_profile_does_not_prevent_safe_recovery() {
    for choice in [RestartChoice::Ask, RestartChoice::PutBack] {
        for damaged in [true, false] {
            let (mut f, safe, remote) = remote_restart(choice, false);
            let device = f.session.device.as_ref().unwrap();
            let other: &[u8] = if damaged {
                b"damaged"
            } else {
                remote.as_report()
            };
            device.profiles.save(3, other).unwrap();
            recover_local_preset(&mut f, safe, choice);
            let status = later(&after_restart(), 2, Some(f.port.settings.checksum()));
            sample_report(&mut f, 4, &status);
            assert!(f.session.assistant.problem.is_some());
            let switch = Request::SwitchProfile {
                profile: 2,
                alarm_now: false,
                put_back: None,
            };
            assert!(matches!(
                handle(&mut f, switch).reply.as_slice(),
                [Event::Failed { .. }]
            ));
            assert_eq!(f.port.log, ["write settings"]);
        }
    }
}

#[test]
fn automatic_recovery_refuses_a_remote_pump_leader_and_keeps_the_question() {
    let (mut f, safe, remote) = remote_restart(RestartChoice::PutBack, true);
    replace_first_profile(&mut f, &remote);
    let before = f.port.settings.clone();
    sample_report(&mut f, 2, &after_restart());
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(f.port.settings, before);
    assert!(notice_in(&events).flatten().is_some());
    replace_first_profile(&mut f, &safe);
    let request = put_back_shown(&f, 1);
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(f.port.settings, safe);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn requested_recovery_rechecks_a_remote_pump_after_the_question_appears() {
    let (mut f, safe, remote) = remote_restart(RestartChoice::Ask, false);
    replace_first_profile(&mut f, &safe);
    sample_report(&mut f, 2, &after_restart());
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    let notice = notice_in(&events).flatten().unwrap();
    let request = Request::SwitchProfile {
        profile: notice.profile,
        alarm_now: false,
        put_back: Some(coldplate_ipc::ShownNotice {
            serial: octo().serial,
            notice: notice.clone(),
        }),
    };
    let before = f.port.settings.clone();
    replace_first_profile(&mut f, &remote);
    let serial = octo().serial;
    let device = f.session.device.as_mut().unwrap();
    let names = super::super::saves::fingerprint(f.port.names.as_report());
    device.hold_for_change(&mut f.session.held_saves, names, &f.session.events);
    let refused = handle(&mut f, request.clone());
    assert!(
        matches!(refused.reply.as_slice(), [Event::Failed { .. }]),
        "{:?}",
        refused.reply
    );
    assert!(f.port.log.is_empty());
    assert_eq!(f.port.settings, before);
    assert_eq!(f.session.changed_notice(), Some(&notice));
    assert!(f.session.held_saves.contains(&serial));
    assert!(f.session.device.as_ref().unwrap().held_by_change.is_some());
    replace_first_profile(&mut f, &safe);
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert!(!f.session.held_saves.contains(&serial));
    assert_eq!(f.port.settings, safe);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn an_unsafe_link_keeps_an_input_it_sets_from_a_software_sensor_and_a_strip_override() {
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
            protocol: PROTOCOL,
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

fn boost_beside_a_remote_level() -> Fixture {
    let mut f = fixture();
    f.session.set_mark(Some("demo".into()));
    let level = InputValue {
        id: "level".into(),
        name: "Level".into(),
        startup: 40.0,
        ..boost()
    };
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![level, boost()],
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
    link_fan1_to_boost(&mut f);
    f
}

fn let_the_level_reach_fan8(f: &mut Fixture) {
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
}

#[test]
fn an_unsafe_link_stops_an_output_action_that_sets_an_input_an_override_follows() {
    for unsafe_link in [false, true] {
        let mut f = boost_beside_a_remote_level();
        let trigger = graph_of(vec![
            Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0),
            reading(3, "octo/fan8/speed"),
        ]);
        let raise = OutputAction {
            action: Action::SetInput {
                input: "boost".into(),
                value: 50.0,
                control: String::new(),
            },
            active: false,
            ..shutting_down("Raise", trigger)
        };
        assert_eq!(
            handle(
                &mut f,
                Request::SetActions {
                    protocol: PROTOCOL,
                    actions: vec![raise]
                }
            )
            .reply,
            vec![Event::Done]
        );
        assert_eq!(fan1_offset_sent(&mut f, 1, vec![]), Some(1000));
        if unsafe_link {
            let_the_level_reach_fan8(&mut f);
        }
        f.session.config.play.actions[0].active = true;
        let sent: Vec<_> = (2..6)
            .map(|time| fan1_offset_sent(&mut f, time, vec![]))
            .collect();
        assert_eq!(f.session.assistant.problem.is_some(), unsafe_link);
        let raised = if unsafe_link { 1000 } else { 5000 };
        assert_eq!(sent, [Some(1000), Some(raised), Some(raised), Some(raised)]);
    }
}

#[test]
fn an_unsafe_link_stops_a_rule_whose_profile_presses_an_input_an_override_follows() {
    for unsafe_link in [false, true] {
        let mut f = boost_beside_a_remote_level();
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[1].actions = vec![Deed::Press {
            input: "boost".into(),
            control: "high".into(),
        }];
        profiles.automatic = true;
        profiles.rules = vec![coldplate_ipc::AutoRule {
            profile: 2,
            conditions: vec![coldplate_ipc::RuleCondition::Compare {
                value: "octo/fan8/speed".into(),
                test: coldplate_ipc::Compare::Less,
                than: 0.0,
                to: 0.0,
                delay: 0,
                band: 0.0,
                release: 0,
            }],
        }];
        assert_eq!(
            handle(&mut f, Request::SetGlobalProfiles { profiles }).reply,
            vec![Event::Done]
        );
        assert_eq!(fan1_offset_sent(&mut f, 1, vec![]), Some(1000));
        if unsafe_link {
            let_the_level_reach_fan8(&mut f);
        }
        if let coldplate_ipc::RuleCondition::Compare { test, .. } =
            &mut f.session.config.play.profiles.rules[0].conditions[0]
        {
            *test = coldplate_ipc::Compare::GreaterOrEqual;
        }
        let sent: Vec<_> = (2..6)
            .map(|time| fan1_offset_sent(&mut f, time, vec![]))
            .collect();
        assert_eq!(f.session.assistant.problem.is_some(), unsafe_link);
        let (active, raised) = if unsafe_link { (1, 1000) } else { (2, 5000) };
        assert_eq!(sent, [Some(1000), Some(raised), Some(raised), Some(raised)]);
        assert_eq!(f.session.active_profile, active);
    }
}

#[test]
fn a_refused_read_cannot_feed_a_remote_value_to_a_changed_pump() {
    let (mut f, _, remote) = remote_restart(RestartChoice::Ask, true);
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, value)["ok"], true);
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    let room = Some(SoftwareSensorValue::Temperature(Temperature(2150)));
    assert_eq!(f.port.sent.last().unwrap()[0], room);
    f.port.settings = remote;
    let changed = later(&before_restart(), 2, Some(f.port.settings.checksum()));
    f.port.refuse_names = true;
    f.port.sent.clear();
    for step in 0..20 {
        sample_report(&mut f, step + 3, &later(&changed, step as u32, None));
    }
    assert!(f.session.listening.reports.is_some());
    f.session
        .sample(23, None, vec![], Some(&mut f.port))
        .unwrap();
    assert!(f.port.sent.is_empty());
    f.port.refuse_names = false;
    sample_report(&mut f, 24, &later(&changed, 21, None));
    assert!(f.session.listening.reports.is_none());
    assert!(f.session.assistant.problem.is_some());
    assert_ne!(f.port.sent.last().unwrap()[0], room);
}

#[test]
fn changed_reports_after_a_save_refusal_block_the_remote_feed_even_without_status() {
    let (mut f, _, remote) = remote_restart(RestartChoice::Ask, true);
    assert_eq!(handle(&mut f, set("fan8.power", 3750)).reply, [Event::Done]);
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, value)["ok"], true);
    f.port.refuse_names = true;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(f.session.listening.reports.is_some());
    f.port.refuse_names = false;
    f.port.settings = remote;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(f.session.device.as_ref().unwrap().save_held);
    f.port.sent.clear();
    f.session
        .sample(2, None, vec![], Some(&mut f.port))
        .unwrap();
    assert!(f.session.assistant.problem.is_some());
    assert_eq!(f.port.sent.last().unwrap()[0], None);
}

#[test]
fn readback_gap_cannot_renew_a_remote_reading_that_expired_during_io() {
    let mut f = remote_fixture();
    assert_eq!(feed(&mut f, 1, "remote/room").reply, [Event::Done]);
    sample_report(&mut f, 1, &before_restart());
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 3500)
        .unwrap();
    let changed = later(&before_restart(), 1, Some(f.port.settings.checksum()));
    sample_report(&mut f, 2, &changed);
    f.port.refuse_names = true;
    sample_report(&mut f, 3, &later(&changed, 1, None));
    assert!(f.session.listening.reports.is_some());
    f.port.refuse_names = false;
    f.port.names_delay = Duration::from_millis(1200);
    f.start = Instant::now() - Duration::from_secs(9);
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, value)["ok"], true);
    f.port.sent.clear();
    assert!(f.start.elapsed() < Duration::from_secs(10));
    sample_report(&mut f, 4, &later(&changed, 2, None));
    assert!(f.start.elapsed() >= Duration::from_secs(10));
    assert!(f.session.listening.reports.is_none());
    assert_eq!(
        f.port.sent.last().unwrap()[0],
        None,
        "age after read {:?}",
        f.start.elapsed()
    );
    f.start = Instant::now();
    let fresh = serde_json::json!({"do":"feed-value","seen":2,"values":{"host/remote/room":{"value":23.0,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, fresh)["ok"], true);
    sample_report(&mut f, 5, &later(&changed, 3, None));
    assert_eq!(
        f.port.sent.last().unwrap()[0],
        Some(SoftwareSensorValue::Temperature(Temperature(2300)))
    );
}

#[test]
fn readback_boundary_a_paused_holding_temperature_reports_last_checked_fallback() {
    let mut f = remote_fixture();
    assert_eq!(feed(&mut f, 1, "remote/room").reply, [Event::Done]);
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
    f.port.settings = report.clone();
    f.session.device.as_mut().unwrap().settings = report;
    let before = before_restart();
    sample_report(&mut f, 1, &before);
    let holding = Some(SoftwareSensorValue::Temperature(Temperature(3500)));
    assert_eq!(f.port.sent.last().unwrap()[0], holding);
    assert!(
        f.session
            .activity()
            .join(" ")
            .contains("sending a holding temperature")
    );
    f.port.refuse_names = true;
    f.port.sent.clear();
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(4).unwrap()), 3500)
        .unwrap();
    let changed = later(&before, 1, Some(f.port.settings.checksum()));
    for step in 0..20 {
        sample_report(&mut f, step + 2, &later(&changed, step as u32, None));
    }
    assert!(f.port.sent.is_empty());
    let paused = f.session.activity().join(" ");
    assert!(
        !paused.contains("sending a holding temperature"),
        "{paused}"
    );
    assert!(
        paused.contains("8 (0 %)") && paused.contains("15 seconds"),
        "{paused}"
    );
    f.port.refuse_names = false;
    sample_report(&mut f, 22, &later(&changed, 20, None));
    assert_eq!(f.port.sent.last().unwrap()[0], holding);
    assert!(
        f.session
            .activity()
            .join(" ")
            .contains("sending a holding temperature")
    );
}

#[test]
fn readback_a_lost_remote_profile_reply_updates_the_window_and_holds_saving() {
    let mut f = remote_fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(2)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    f.session
        .config
        .accounts
        .home_assistant
        .get_mut("demo")
        .unwrap()
        .access
        .profiles
        .insert(2);
    sample_report(&mut f, 1, &status_report());
    f.port.lose_answers = true;
    let command =
        serde_json::from_value(serde_json::json!({"do":"load-profile","seen":1,"profile":2}))
            .unwrap();
    let (events, reply) = f
        .session
        .apply_home_assistant(command, Some(&mut f.port), f.start);
    assert!(reply.contains("write-failed"), "{reply}");
    assert_ne!(f.session.active_profile, 2);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::OctoSaveHeld { held: true }))
    );
    assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
    assert!(!f.session.ready_for_profile());
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

fn lost_feed_write(names: bool, unsafe_route: bool) {
    let (mut f, _, remote) = remote_restart(RestartChoice::Ask, true);
    let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
    assert_eq!(assistant_command(&mut f, value)["ok"], true);
    let room = Some(SoftwareSensorValue::Temperature(Temperature(2150)));
    let settings = FanOverride {
        output_scale: 1.2,
        ..FanOverride::default()
    };
    assert_eq!(
        handle(
            &mut f,
            Request::SetOverride {
                fan: 8,
                settings,
                confirmed: false
            }
        )
        .reply,
        [Event::Done]
    );
    f.port.lose_answers = true;
    f.port.refuse_names = names;
    f.port.refuse_reads = !names;
    let outcome = handle(&mut f, set("fan8.power", 3750));
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    assert!(f.session.reopen);
    if unsafe_route {
        f.port.settings = remote;
    }
    f.port.sent.clear();
    f.port.overrides.clear();
    f.port.lose_answers = false;
    for n in 2..=3 {
        sample_report(&mut f, n, &later(&before_restart(), n as u32, None));
        assert!(f.port.sent.is_empty(), "sent a sensor before reconnect");
        assert!(
            f.port.overrides.is_empty(),
            "sent an override before reconnect"
        );
    }
    f.port.refuse_reads = false;
    f.port.refuse_names = false;
    connect_again(&mut f);
    for n in 4..=5 {
        let report = later(&before_restart(), n as u32, None);
        sample_report(&mut f, n, &report);
        let sent = f.port.sent.last().unwrap()[0];
        assert_eq!(sent == room, !unsafe_route);
        assert_eq!(f.session.assistant.problem.is_some(), unsafe_route);
        assert_eq!(f.port.overrides.last().unwrap()[7].output_scale, 1200);
    }
}

#[test]
fn paired_lost_settings_read_suspends_remote_values_and_fixed_overrides() {
    for blocked in [false, true] {
        lost_feed_write(false, blocked);
    }
}

#[test]
fn paired_lost_names_read_suspends_remote_values_and_fixed_overrides() {
    for blocked in [false, true] {
        lost_feed_write(true, blocked);
    }
}

mod order;
mod permission;
mod storage;
