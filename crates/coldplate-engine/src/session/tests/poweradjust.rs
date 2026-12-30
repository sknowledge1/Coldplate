use super::*;

const OUTPUT: &str = "host/poweradjust3/00000-00005/output";

fn scale(fan: u8, id: &str) -> Request {
    Request::SetOverride {
        fan,
        settings: FanOverride {
            linked: true,
            scale_source: id.into(),
            ..FanOverride::default()
        },
        confirmed: true,
    }
}

fn refused(answer: Outcome) {
    assert!(
        matches!(&answer.reply[..], [Event::Failed { message }] if message.contains("poweradjust")),
        "{:?}",
        answer.reply
    );
}

fn remove_scale(f: &mut Fixture) {
    let request = Request::SetOverride {
        fan: 8,
        settings: FanOverride::default(),
        confirmed: true,
    };
    assert_eq!(handle(f, request).reply, [Event::Done]);
}

fn with_pump() -> Fixture {
    let mut f = fixture();
    f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
    f.port
        .settings
        .set_mode(pump(), FanMode::Follows(Fan::from_number(8).unwrap()))
        .unwrap();
    connect_again(&mut f);
    f
}

fn mirror(id: &str) -> Request {
    Request::SetVirtualSensors {
        protocol: PROTOCOL,
        sensors: vec![VirtualSensor {
            id: "mirror".into(),
            name: "Scale".into(),
            active: true,
            unit: Unit::Percent,
            keep: false,
            graph: graph_of(vec![reading(2, id)]),
        }],
    }
}

#[test]
fn poweradjust_output_can_scale_a_case_fan_but_not_a_pump_or_its_leader() {
    let mut f = with_pump();
    assert_eq!(handle(&mut f, scale(6, OUTPUT)).reply, [Event::Done]);
    for fan in [7, 8] {
        let answer = handle(&mut f, scale(fan, OUTPUT));
        refused(answer);
    }
    assert_eq!(f.session.config.play.overrides[5].scale_source, OUTPUT);
    assert!(f.session.config.play.overrides[7].is_none());
}

#[test]
fn a_poweradjust_feed_for_a_pump_is_refused_before_renaming_the_sensor() {
    let mut f = with_pump();
    let fan = Fan::from_number(8).unwrap();
    f.port.settings.set_mode(fan, FanMode::Curve).unwrap();
    f.port
        .settings
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    connect_again(&mut f);
    let id = OUTPUT.strip_prefix("host/").unwrap();
    f.session.host_sensors.push(HostSensorInfo {
        id: id.into(),
        name: "Output".into(),
        unit: Unit::Percent,
        folder: Vec::new(),
    });
    let before = f.port.names.clone();
    let answer = handle(
        &mut f,
        Request::SetSoftwareSensor {
            sensor: 1,
            source: Some(id.into()),
            confirmed: true,
        },
    );
    refused(answer);
    assert_eq!(before, f.port.names);
    assert!(f.session.config.software_sensors[0].is_none());
}

#[test]
fn marking_a_pump_preserves_its_existing_poweradjust_link_until_removed() {
    let mut f = fixture();
    assert_eq!(handle(&mut f, scale(8, OUTPUT)).reply, [Event::Done]);
    assert_eq!(
        handle(
            &mut f,
            Request::MarkPump {
                fan: 8,
                pump: Some(true)
            }
        )
        .reply,
        [Event::Done]
    );
    assert_eq!(handle(&mut f, scale(6, OUTPUT)).reply, [Event::Done]);
    let saved = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(saved.play.overrides[7].scale_source, OUTPUT);
    f.session.config = saved;
    connect_again(&mut f);
    assert_eq!(f.session.config.play.overrides[7].scale_source, OUTPUT);
    remove_scale(&mut f);
    assert!(matches!(
        &handle(&mut f, scale(8, OUTPUT)).reply[..],
        [Event::Failed { .. }]
    ));
    assert_eq!(f.session.config.play.overrides[5].scale_source, OUTPUT);
}

#[test]
fn a_profile_cannot_put_a_pump_under_an_existing_poweradjust_override() {
    let mut f = with_pump();
    assert_eq!(
        handle(&mut f, Request::SaveProfile { profile: 2 }).reply,
        [Event::Done]
    );
    confirmed_set(&mut f, "fan7.mode", i32::from(FanMode::PowerPreset));
    assert_eq!(handle(&mut f, scale(8, OUTPUT)).reply, [Event::Done]);
    let before = f.port.settings.clone();
    let request = Request::SwitchProfile {
        profile: 2,
        alarm_now: false,
        put_back: None,
    };
    let answer = handle(&mut f, request);
    refused(answer);
    assert_eq!(f.port.settings, before);
    remove_scale(&mut f);
    switch_to(&mut f, 2);
    assert_eq!(
        f.port.settings.mode(pump()),
        FanMode::Follows(Fan::from_number(8).unwrap())
    );
}

#[test]
fn a_pump_cannot_use_a_fan_scaled_by_poweradjust_in_either_order() {
    for reversed in [false, true] {
        let mut f = with_pump();
        let mut requests = [scale(6, OUTPUT), scale(8, "octo/fan6/output")];
        if reversed {
            requests.reverse();
        }
        let [first, next] = requests;
        assert_eq!(handle(&mut f, first).reply, [Event::Done]);
        refused(handle(&mut f, next));
    }
}

#[test]
fn changing_a_pump_input_waits_for_the_unplugged_octo() {
    let mut f = with_pump();
    assert_eq!(handle(&mut f, mirror("host/cpu/load")).reply, [Event::Done]);
    assert_eq!(
        handle(&mut f, scale(8, "host/virtual/mirror")).reply,
        [Event::Done]
    );
    f.session.disconnected();
    refused(handle(&mut f, mirror(OUTPUT)));
    connect_again(&mut f);
    refused(handle(&mut f, mirror(OUTPUT)));
    assert_eq!(
        handle(&mut f, scale(8, "host/cpu/load")).reply,
        [Event::Done]
    );
    assert_eq!(handle(&mut f, mirror(OUTPUT)).reply, [Event::Done]);
}

#[test]
fn a_spare_poweradjust_block_only_counts_when_wired_to_the_output() {
    let mut f = with_pump();
    let graph = |from| {
        let Request::SetVirtualSensors { mut sensors, .. } = mirror("host/cpu/load") else {
            unreachable!()
        };
        sensors[0].graph.blocks.push(reading(3, OUTPUT));
        sensors[0].graph.blocks[0].set_input(0, Input::From { from });
        Request::SetVirtualSensors {
            sensors,
            protocol: PROTOCOL,
        }
    };
    assert_eq!(handle(&mut f, graph(2)).reply, [Event::Done]);
    assert_eq!(
        handle(&mut f, scale(8, "host/virtual/mirror")).reply,
        [Event::Done]
    );
    refused(handle(&mut f, graph(3)));
}

const SET_POWER: &str = "host/aquaero4/0123456789abcdef/set-power/fan1";

fn set_power_refused(answer: &Outcome) {
    assert!(
        matches!(&answer.reply[..], [Event::Failed { message }] if message.contains("Set power")),
        "{:?}",
        answer.reply
    );
}

fn source(sensor: u8, id: &str) -> Request {
    Request::SetSoftwareSensor {
        sensor,
        source: Some(id.strip_prefix("host/").unwrap().into()),
        confirmed: false,
    }
}

fn unconfirmed_scale(fan: u8, id: &str) -> Request {
    let Request::SetOverride { settings, .. } = scale(fan, id) else {
        unreachable!()
    };
    Request::SetOverride {
        fan,
        settings,
        confirmed: false,
    }
}

fn strip_scale(id: &str) -> Request {
    let Request::SetOverride { settings, .. } = scale(1, id) else {
        unreachable!()
    };
    Request::SetStripOverride { strip: 1, settings }
}

fn pump_on_sensor_1() -> Fixture {
    let mut f = with_pump();
    let fan = Fan::from_number(8).unwrap();
    f.port.settings.set_mode(fan, FanMode::Curve).unwrap();
    f.port
        .settings
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    connect_again(&mut f);
    f
}

#[test]
fn set_power_changes_no_output_and_the_reason_comes_before_the_pump_question() {
    let mut f = offering_set_power(pump_on_sensor_1(), true);
    assert_eq!(handle(&mut f, mirror(SET_POWER)).reply, [Event::Done]);
    let before = f.session.config.clone();
    for id in [SET_POWER, "host/virtual/mirror"] {
        for fan in [6, 7, 8] {
            set_power_refused(&handle(&mut f, unconfirmed_scale(fan, id)));
        }
        set_power_refused(&handle(&mut f, strip_scale(id)));
        for sensor in [1, 2] {
            set_power_refused(&handle(&mut f, source(sensor, id)));
        }
        let page = asks::ask(
            &mut f,
            Ask::SoftwareSource {
                sensor: 1,
                source: Some(id.strip_prefix("host/").unwrap().into()),
            },
        );
        assert!(page.question.is_empty());
        set_power_refused(&page.outcome);
    }
    assert_eq!(f.session.config, before);
}

#[test]
fn a_virtual_sensor_in_use_cannot_be_changed_to_read_set_power() {
    for connected in [true, false] {
        for number in 0..4 {
            let mut f = fixture();
            assert_eq!(handle(&mut f, mirror("host/cpu/load")).reply, [Event::Done]);
            let id = "host/virtual/mirror";
            let used = match number {
                0 => scale(6, id),
                1 => strip_scale(id),
                2 => Request::SetOverride {
                    fan: 7,
                    settings: FanOverride {
                        linked: true,
                        output_source: id.into(),
                        ..FanOverride::default()
                    },
                    confirmed: true,
                },
                _ => source(2, id),
            };
            assert_eq!(handle(&mut f, used).reply.last(), Some(&Event::Done));
            if !connected {
                f.session.disconnected();
            }
            let before = f.session.config.clone();
            set_power_refused(&ask(&mut f, mirror(SET_POWER)));
            assert_eq!(f.session.config, before);
        }
    }
}

#[test]
fn an_override_or_source_on_set_power_is_refused_without_an_octo() {
    let mut f = with_set_power(false);
    assert_eq!(ask(&mut f, mirror(SET_POWER)).reply, [Event::Done]);
    let before = f.session.config.clone();
    for id in [SET_POWER, "host/virtual/mirror"] {
        let answer = ask(&mut f, scale(6, id));
        assert!(matches!(&answer.reply[..], [Event::Failed { .. }]));
        set_power_refused(&ask(&mut f, strip_scale(id)));
        set_power_refused(&ask(&mut f, source(1, id)));
    }
    assert_eq!(f.session.config, before);
}

#[test]
fn marking_naming_and_importing_a_pump_ask_nothing_new_with_an_aquaero_4() {
    let mut f = with_set_power(true);
    assert_eq!(handle(&mut f, mirror(SET_POWER)).reply, [Event::Done]);
    let marked = asks::ask(&mut f, asks::mark(8, true));
    assert!(marked.question.is_empty());
    assert_eq!(marked.outcome.reply, [Event::Done]);
    let mut names = f.port.names.clone();
    names.set(NameSlot::Fan(pump()), "Pump").unwrap();
    let settings = f.port.settings.clone();
    let request = import(&f, &settings, Some(&names));
    assert_eq!(handle(&mut f, request).reply.last(), Some(&Event::Done));
}

fn feed(source: &str) -> coldplate_ipc::quadro::Feed {
    coldplate_ipc::quadro::Feed {
        sensor: 1,
        source: source.strip_prefix("host/").unwrap().into(),
        thousandths: 1000,
        offset_hundredths: 0,
    }
}

fn action(action: Action, id: &str) -> Request {
    let trigger = graph_of(vec![reading(2, id)]);
    Request::SetActions {
        protocol: PROTOCOL,
        actions: vec![OutputAction {
            action,
            ..shutting_down("Quiet", trigger)
        }],
    }
}

fn setting_an_input(id: &str) -> Request {
    let quiet = Action::SetInput {
        input: "quiet".into(),
        value: 0.5,
        control: String::new(),
    };
    action(quiet, id)
}

fn loading_a_profile(id: &str) -> Request {
    action(Action::SwitchProfile { profile: 2 }, id)
}

fn choosing_a_profile(id: &str) -> Request {
    let watching = coldplate_ipc::RuleCondition::Compare {
        value: id.into(),
        test: coldplate_ipc::Compare::Less,
        than: 40.0,
        to: 0.0,
        delay: 0,
        band: 0.0,
        release: 0,
    };
    let profiles = GlobalProfiles {
        automatic: true,
        rules: vec![coldplate_ipc::AutoRule {
            profile: 2,
            conditions: vec![watching],
        }],
        ..GlobalProfiles::default()
    };
    Request::SetGlobalProfiles { profiles }
}

fn feeding_an_aquaero(id: &str) -> Request {
    coldplate_ipc::aquaero::Feeds {
        serial: "12345-00001".into(),
        slots: Vec::new(),
    }
    .change(1, Some(feed(id)))
}

fn feeding_a_quadro(id: &str) -> Request {
    coldplate_ipc::quadro::Feeds {
        target: coldplate_ipc::quadro::Target {
            serial: "00000-00004".into(),
            firmware: 1033,
            profile: Some(1),
            demo: false,
        },
        slots: Vec::new(),
    }
    .change(1, Some(feed(id)))
}

fn with_set_power(connected: bool) -> Fixture {
    offering_set_power(fixture(), connected)
}

fn offering_set_power(mut f: Fixture, connected: bool) -> Fixture {
    f.session.hardware[0].id = SET_POWER.strip_prefix("host/").unwrap().into();
    f.session.hardware[0].unit = Unit::Percent;
    f.session.sensors_changed();
    if !connected {
        f.session.disconnected();
    }
    f
}

fn ask(f: &mut Fixture, request: Request) -> Outcome {
    if f.session.device.is_some() {
        handle(f, request)
    } else {
        f.session.handle(request, None, f.start)
    }
}

fn celsius(id: &str) -> Request {
    let Request::SetVirtualSensors { mut sensors, .. } = mirror(id) else {
        unreachable!()
    };
    sensors[0].unit = Unit::Celsius;
    Request::SetVirtualSensors {
        sensors,
        protocol: PROTOCOL,
    }
}

#[test]
fn set_power_starts_no_change_and_feeds_no_controller_whichever_step_comes_last() {
    let uses = [
        setting_an_input,
        loading_a_profile,
        choosing_a_profile,
        feeding_an_aquaero,
        feeding_a_quadro,
    ];
    for connected in [true, false] {
        for (number, wanted) in uses.into_iter().enumerate() {
            let mut f = with_set_power(connected);
            if number != 4 {
                set_power_refused(&ask(&mut f, wanted(SET_POWER)));
            }
            assert_eq!(ask(&mut f, celsius(SET_POWER)).reply, [Event::Done]);
            set_power_refused(&ask(&mut f, wanted("host/virtual/mirror")));

            let mut f = with_set_power(connected);
            let harmless = celsius("host/hwmon/cpu/temp2");
            assert_eq!(ask(&mut f, harmless).reply, [Event::Done]);
            let first = ask(&mut f, wanted("host/virtual/mirror"));
            assert_eq!(first.reply, [Event::Done], "{number}");
            let before = f.session.config.clone();
            set_power_refused(&ask(&mut f, celsius(SET_POWER)));
            if number < 3 {
                set_power_refused(&ask(&mut f, wanted(SET_POWER)));
            }
            assert_eq!(f.session.config, before);
        }
    }
}

#[test]
fn a_notice_may_watch_set_power_and_a_software_sensor_does_not_hide_it() {
    let mut f = with_set_power(true);
    let note = Action::Log {
        text: "Low".into(),
        data: Vec::new(),
    };
    assert_eq!(handle(&mut f, action(note, SET_POWER)).reply, [Event::Done]);
    f.session.config.software_sensors[0] =
        Some(SET_POWER.strip_prefix("host/").unwrap().to_owned());
    for copy in ["octo/soft1", "host/hwmon/octo/temp5"] {
        set_power_refused(&handle(&mut f, setting_an_input(copy)));
        set_power_refused(&handle(&mut f, scale(6, copy)));
    }
}
