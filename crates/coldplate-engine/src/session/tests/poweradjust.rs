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
fn set_power_cannot_become_the_data_source_of_any_software_sensor() {
    let mut f = pump_reading_sensor_1("host/cpu/load");
    let before = f.session.config.software_sensors.clone();
    for sensor in [1, 2] {
        set_power_refused(&handle(&mut f, source(sensor, SET_POWER, true)));
    }
    assert_eq!(handle(&mut f, mirror(SET_POWER)).reply, [Event::Done]);
    set_power_refused(&handle(&mut f, source(2, "host/virtual/mirror", true)));
    assert_eq!(f.session.config.software_sensors, before);

    assert_eq!(handle(&mut f, mirror("host/cpu/load")).reply, [Event::Done]);
    f.session.config.software_sensors[1] = Some("virtual/mirror".into());
    set_power_refused(&handle(&mut f, mirror(SET_POWER)));
    f.session.disconnected();
    set_power_refused(&f.session.handle(mirror(SET_POWER), None, f.start));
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
    let mut f = fixture();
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
    let Request::SetVirtualSensors { mut sensors } = mirror(id) else {
        unreachable!()
    };
    sensors[0].unit = Unit::Celsius;
    Request::SetVirtualSensors { sensors }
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
    let note = Action::Log { text: "Low".into() };
    assert_eq!(handle(&mut f, action(note, SET_POWER)).reply, [Event::Done]);
    f.session.config.software_sensors[0] =
        Some(SET_POWER.strip_prefix("host/").unwrap().to_owned());
    for copy in ["octo/soft1", "host/hwmon/octo/temp5"] {
        set_power_refused(&handle(&mut f, setting_an_input(copy)));
    }
    f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
    connect_again(&mut f);
    set_power_refused(&handle(&mut f, scale(7, "host/hwmon/octo/temp5")));
}

fn all_linked(scale: &str) -> FanOverride {
    FanOverride {
        linked: true,
        input_source: OUTPUT.into(),
        output_source: "host/cpu/load".into(),
        scale_source: scale.into(),
        ..FanOverride::default()
    }
}

fn mark(fan: u8) -> Request {
    Request::MarkPump {
        fan,
        pump: Some(true),
    }
}

fn overrides_in(events: &[Event]) -> Option<&Vec<FanOverride>> {
    events.iter().find_map(|event| match event {
        Event::Overrides { overrides, .. } => Some(overrides),
        _ => None,
    })
}

fn notices(f: &Fixture) -> Vec<String> {
    let done = f.done.borrow();
    done.iter()
        .filter(|one| one.contains("Set power"))
        .cloned()
        .collect()
}

fn linked_fan_8(id: &str) -> Fixture {
    let mut f = fixture();
    f.port
        .settings
        .set_mode(pump(), FanMode::Follows(Fan::from_number(8).unwrap()))
        .unwrap();
    connect_again(&mut f);
    assert_eq!(handle(&mut f, mirror(SET_POWER)).reply, [Event::Done]);
    for fan in [6, 8] {
        let settings = all_linked(id);
        let request = Request::SetOverride {
            fan,
            settings,
            confirmed: true,
        };
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    }
    f
}

#[test]
fn marking_a_pump_takes_only_the_set_power_part_away_from_it_or_its_leader() {
    for id in [SET_POWER, "host/virtual/mirror"] {
        for marked in [7, 8] {
            let mut f = linked_fan_8(id);
            let answer = handle(&mut f, mark(marked));
            assert_eq!(answer.reply, [Event::Done]);
            let kept = Config::load_or_default(&f.config_path).unwrap();
            assert_eq!(kept.pump_marks[&octo().serial].get(&marked), Some(&true));
            assert_eq!(kept.play.overrides[7], all_linked(""));
            assert_eq!(kept.play.overrides[5], all_linked(id));
            assert_eq!(overrides_in(&answer.broadcast).unwrap()[7], all_linked(""));
            assert_eq!(kept.play.sensors, f.session.config.play.sensors);
        }
    }
}

#[test]
fn a_mark_that_cannot_be_saved_leaves_the_link_and_the_mark_as_they_were() {
    let mut f = linked_fan_8(SET_POWER);
    let before = f.session.config.clone();
    fs::remove_file(&f.config_path).unwrap();
    fs::create_dir_all(&f.config_path).unwrap();
    let answer = handle(&mut f, mark(8));
    assert!(matches!(&answer.reply[..], [Event::Failed { .. }]));
    assert_eq!(f.session.config, before);
}

#[test]
fn a_pump_that_comes_to_a_link_from_outside_loses_only_the_set_power_part() {
    for (renamed, saves) in [(false, true), (true, true), (false, false)] {
        let mut f = linked_fan_8(SET_POWER);
        let fan = Fan::from_number(8).unwrap();
        if renamed {
            f.port.names.set(NameSlot::Fan(fan), "Pump").unwrap();
        } else {
            let follows = f.port.settings.mode(pump());
            f.port.settings.set_mode(pump(), FanMode::Curve).unwrap();
            connect_again(&mut f);
            assert_eq!(handle(&mut f, mark(7)).reply, [Event::Done]);
            f.port.settings.set_mode(pump(), follows).unwrap();
        }
        let held = f.session.config.play.overrides.clone();
        assert_eq!(held[7], all_linked(SET_POWER));
        connect_again(&mut f);
        f.session.listening.reports = Some(super::super::connection::Readback::Status);
        assert!(f.session.drop_set_power_links().is_empty());
        assert_eq!(f.session.config.play.overrides, held);
        assert!(notices(&f).is_empty());

        f.session.listening.reports = None;
        if !saves {
            fs::remove_file(&f.config_path).unwrap();
            fs::create_dir_all(&f.config_path).unwrap();
        }
        let events = sample_report(&mut f, 1, &before_restart());
        assert_eq!(overrides_in(&events).unwrap()[7], all_linked(""));
        assert_eq!(f.session.config.play.overrides[7], all_linked(""));
        assert_eq!(f.session.config.play.overrides[5], all_linked(SET_POWER));
        if saves {
            let kept = Config::load_or_default(&f.config_path).unwrap();
            assert_eq!(kept.play.overrides[7], all_linked(""));
        }
        sample_report(&mut f, 2, &later(&before_restart(), 1, None));
        let told = notices(&f);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("stays") && told[0].contains("output 8"));
        assert_eq!(told[0].contains("Cannot save"), !saves, "{told:?}");
    }
}

#[test]
fn naming_a_linked_fan_a_pump_is_refused_and_points_to_the_switch() {
    let mut f = linked_fan_8(SET_POWER);
    let name = Request::SetName {
        slot: "fan8".into(),
        name: "Pump".into(),
    };
    let answer = handle(&mut f, name.clone());
    assert!(
        matches!(&answer.reply[..], [Event::Failed { message }] if message.contains("“This output drives a pump”")),
        "{:?}",
        answer.reply
    );
    assert_eq!(handle(&mut f, mark(8)).reply, [Event::Done]);
    assert_eq!(handle(&mut f, name).reply, [Event::Done]);
}

#[test]
fn a_pump_name_from_an_import_is_taken_and_the_link_goes_with_a_notice() {
    let mut f = linked_fan_8(SET_POWER);
    let mut names = f.port.names.clone();
    let slot = NameSlot::Fan(Fan::from_number(8).unwrap());
    names.set(slot, "Pump").unwrap();
    let settings = f.port.settings.clone();
    let request = import(&f, &settings, Some(&names));
    let answer = handle(&mut f, request);
    assert_eq!(answer.reply.last(), Some(&Event::Done), "{answer:?}");
    sample_report(&mut f, 1, &before_restart());
    assert_eq!(f.session.config.play.overrides[7], all_linked(""));
    assert_eq!(notices(&f).len(), 1);
}
