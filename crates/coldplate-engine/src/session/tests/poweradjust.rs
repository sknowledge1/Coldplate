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
        let Request::SetVirtualSensors { mut sensors } = mirror("host/cpu/load") else {
            unreachable!()
        };
        sensors[0].graph.blocks.push(reading(3, OUTPUT));
        sensors[0].graph.blocks[0].set_input(0, Input::From { from });
        Request::SetVirtualSensors { sensors }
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

fn source(sensor: u8, id: &str, confirmed: bool) -> Request {
    Request::SetSoftwareSensor {
        sensor,
        source: Some(id.strip_prefix("host/").unwrap().into()),
        confirmed,
    }
}

fn pump_reading_sensor_1(source_id: &str) -> Fixture {
    let mut f = with_pump();
    let fan = Fan::from_number(8).unwrap();
    f.port.settings.set_mode(fan, FanMode::Curve).unwrap();
    f.port
        .settings
        .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    connect_again(&mut f);
    for id in ["cpu/load", SET_POWER.strip_prefix("host/").unwrap()] {
        f.session.host_sensors.push(HostSensorInfo {
            id: id.into(),
            name: id.into(),
            unit: Unit::Percent,
            folder: Vec::new(),
        });
    }
    f.session.config.software_sensors[0] =
        Some(source_id.strip_prefix("host/").unwrap().to_owned());
    f
}

#[test]
fn set_power_of_an_aquaero_4_cannot_drive_a_pump() {
    let mut f = with_pump();
    assert_eq!(handle(&mut f, scale(6, SET_POWER)).reply, [Event::Done]);
    for fan in [7, 8] {
        set_power_refused(&handle(&mut f, scale(fan, SET_POWER)));
    }
    assert_eq!(handle(&mut f, mirror(SET_POWER)).reply, [Event::Done]);
    set_power_refused(&handle(&mut f, scale(7, "host/virtual/mirror")));
    assert!(f.session.config.play.overrides[6].is_none());
}

#[test]
fn set_power_cannot_become_the_data_source_of_a_pump() {
    let mut f = pump_reading_sensor_1("host/cpu/load");
    let asked = handle(&mut f, source(1, SET_POWER, false));
    assert!(
        matches!(&asked.reply[..], [Event::Failed { message }] if message.contains("pump output 7")),
        "{:?}",
        asked.reply
    );
    set_power_refused(&handle(&mut f, source(1, SET_POWER, true)));
    assert_eq!(
        f.session.config.software_sensors[0].as_deref(),
        Some("cpu/load")
    );
    assert_eq!(
        handle(&mut f, source(2, SET_POWER, false)).reply.last(),
        Some(&Event::Done)
    );
    assert_eq!(handle(&mut f, mirror("host/cpu/load")).reply, [Event::Done]);
    f.session.config.software_sensors[0] = Some("virtual/mirror".into());
    set_power_refused(&handle(&mut f, mirror(SET_POWER)));
}

#[test]
fn neither_an_import_nor_a_profile_puts_a_pump_on_set_power() {
    let mut f = pump_reading_sensor_1(SET_POWER);
    let on_set_power = f.port.settings.clone();
    assert_eq!(
        handle(&mut f, Request::SaveProfile { profile: 2 }).reply,
        [Event::Done]
    );
    f.port
        .settings
        .set_mode(Fan::from_number(8).unwrap(), FanMode::PowerPreset)
        .unwrap();
    connect_again(&mut f);
    let before = f.port.settings.clone();
    assert_ne!(before, on_set_power);

    let request = import(&f, &on_set_power, None);
    set_power_refused(&handle(&mut f, request));
    let request = Request::SwitchProfile {
        profile: 2,
        alarm_now: false,
        put_back: None,
    };
    set_power_refused(&handle(&mut f, request));
    assert_eq!(f.port.settings, before);
}
