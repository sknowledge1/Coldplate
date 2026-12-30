use super::assistant::remote_fixture;
use super::*;

fn output(name: &str, source: &str) -> OutputAction {
    OutputAction {
        action: Action::None,
        ..shutting_down(name, graph_of(vec![reading(2, source)]))
    }
}

fn set_actions(f: &mut Fixture, actions: Vec<OutputAction>) -> Vec<Event> {
    let request = Request::SetActions {
        actions,
        protocol: PROTOCOL,
    };
    handle(f, request).reply
}

fn virtual_sensor(id: &str, source: &str) -> Request {
    Request::SetVirtualSensors {
        protocol: PROTOCOL,
        sensors: vec![VirtualSensor {
            id: id.into(),
            name: id.into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(vec![reading(2, source)]),
        }],
    }
}

fn value(f: &Fixture, id: &str) -> Option<i64> {
    let place = f.session.host_sensors.iter().position(|one| one.id == id);
    f.session.reading.1[place.unwrap_or_else(|| panic!("{id} is not listed"))]
}

fn sample(f: &mut Fixture, time: u64) {
    f.session
        .sample(time, Some(&status_report()), vec![], Some(&mut f.port))
        .unwrap();
}

#[test]
fn an_output_action_reads_what_its_graph_gave_and_nothing_while_it_is_off() {
    let mut f = fixture();
    handle(&mut f, echoing_input());
    assert_eq!(
        set_actions(&mut f, vec![output("Level", "host/input/level")]),
        [Event::Done]
    );
    let id = f.session.config.play.actions[0].host_id();
    assert!(id.len() > "output/".len());
    for time in 1..=2 {
        sample(&mut f, time);
    }
    assert_eq!(value(&f, &id), Some(4200));
    sample(&mut f, 2);
    assert_eq!(value(&f, &id), Some(4200), "twice in one second");

    let mut off = f.session.config.play.actions.clone();
    off[0].active = false;
    set_actions(&mut f, off);
    sample(&mut f, 3);
    assert_eq!(value(&f, &id), None);
    sample(&mut f, 4);
    assert_eq!(value(&f, &id), None);
    let mut on = f.session.config.play.actions.clone();
    on[0].active = true;
    on[0].name = "Other".into();
    set_actions(&mut f, on);
    for time in 5..=6 {
        sample(&mut f, time);
    }
    assert_eq!(value(&f, &id), Some(4200));
    f.session.config.service.modules.outputs = false;
    sample(&mut f, 7);
    assert_eq!(value(&f, &id), None);
}

fn echoing_input() -> Request {
    Request::SetInputs {
        protocol: PROTOCOL,
        inputs: vec![InputValue {
            id: "level".into(),
            name: "Level".into(),
            active: true,
            unit: Unit::Number,
            decimals: 0,
            minimum: 0.0,
            maximum: 100.0,
            startup: 42.0,
            restore: false,
            controls: Vec::new(),
            icon: String::new(),
        }],
    }
}

#[test]
fn a_hotkey_reads_one_for_a_moment_after_it_was_pressed() {
    let mut f = fixture();
    let hotkeys = vec![Hotkey {
        id: "test".into(),
        reading: String::new(),
        name: "Test".into(),
        keys: String::new(),
        actions: Vec::new(),
    }];
    handle(&mut f, Request::SetHotkeys { hotkeys });
    let hotkey = f.session.config.play.hotkeys[0].clone();
    let id = hotkey.host_id();
    sample(&mut f, 1);
    assert_eq!(value(&f, &id), Some(0));
    let now = Instant::now();
    f.session.handle(
        Request::PressHotkey {
            hotkey: hotkey.id.clone(),
        },
        None,
        now,
    );
    sample(&mut f, 2);
    assert_eq!(value(&f, &id), Some(100));
    let Some(long_ago) = now.checked_sub(Duration::from_secs(3)) else {
        return;
    };
    f.session.hotkeys_pressed.insert(hotkey.reading, long_ago);
    sample(&mut f, 3);
    assert_eq!(value(&f, &id), Some(0));
}

#[test]
fn neither_reading_can_drive_a_device_directly() {
    let mut f = fixture();
    handle(&mut f, echoing_input());
    set_actions(&mut f, vec![output("Level", "host/input/level")]);
    let id = f.session.config.play.actions[0].host_id();
    for id in [id.as_str(), "hotkey/any"] {
        let reply = feed(&mut f, 1, id).reply;
        assert!(matches!(&reply[..], [Event::Failed { .. }]), "{reply:?}");
        assert!(!values::can_drive_override(&format!("host/{id}")));
    }
}

#[test]
fn an_old_home_assistant_value_does_not_reach_a_fan_through_an_output_action() {
    let mut f = remote_fixture();
    assert_eq!(
        set_actions(&mut f, vec![output("Room", "host/remote/room")]),
        [Event::Done]
    );
    let id = f.session.config.play.actions[0].host_id();
    let through = virtual_sensor("through", &format!("host/{id}"));
    assert_eq!(handle(&mut f, through).reply, [Event::Done]);
    assert_eq!(feed(&mut f, 1, "virtual/through").reply, [Event::Done]);
    let packet = |f: &mut Fixture, time| {
        sample(f, time);
        f.port.sent.last().unwrap()[0]
    };
    f.session
        .assistant
        .hear_for_test("room", 2150, Instant::now());
    packet(&mut f, 1);
    packet(&mut f, 2);
    assert!(packet(&mut f, 3).is_some());
    f.session.clear_readings();
    assert_eq!(packet(&mut f, 4), None);
    assert_eq!(value(&f, "remote/room"), None);
    assert_eq!(packet(&mut f, 5), None);
}

#[test]
fn an_expired_home_assistant_value_is_gone_at_once_behind_several_output_actions() {
    let mut f = remote_fixture();
    set_actions(&mut f, vec![output("One", "host/remote/room")]);
    let one = f.session.config.play.actions[0].clone();
    let through = virtual_sensor("between", &format!("host/{}", one.host_id()));
    assert_eq!(handle(&mut f, through).reply, [Event::Done]);
    let two = output("Two", "host/virtual/between");
    assert_eq!(set_actions(&mut f, vec![two, one]), [Event::Done]);
    let two = f.session.config.play.actions[0].host_id();
    let Request::SetVirtualSensors {
        mut sensors,
        protocol,
    } = virtual_sensor("through", &format!("host/{two}"))
    else {
        unreachable!()
    };
    sensors.insert(0, f.session.config.play.sensors[0].clone());
    let request = Request::SetVirtualSensors { sensors, protocol };
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(feed(&mut f, 1, "virtual/through").reply, [Event::Done]);
    let hear = |f: &mut Fixture, now| f.session.assistant.hear_for_test("room", 2150, now);
    let packet = |f: &mut Fixture, time| {
        sample(f, time);
        f.port.sent.last().unwrap()[0]
    };
    hear(&mut f, Instant::now());
    for time in 1..=5 {
        packet(&mut f, time);
    }
    assert!(packet(&mut f, 6).is_some());
    let Some(long_ago) = Instant::now().checked_sub(Duration::from_secs(3600)) else {
        return;
    };
    hear(&mut f, long_ago);
    assert_eq!(packet(&mut f, 7), None);
    assert_eq!(value(&f, &two), None);
}

#[test]
fn a_software_sensor_cannot_get_its_own_value_back_through_an_output_action() {
    let mut f = fixture();
    set_actions(&mut f, vec![output("Echo", "octo/soft1")]);
    let id = f.session.config.play.actions[0].host_id();
    let through = virtual_sensor("through", &format!("host/{id}"));
    assert_eq!(handle(&mut f, through).reply, [Event::Done]);
    let reply = feed(&mut f, 1, "virtual/through").reply;
    assert!(
        matches!(&reply[..], [Event::Failed { message }] if message.contains("its own value back")),
        "{reply:?}"
    );
    assert_eq!(feed(&mut f, 2, "virtual/through").reply, [Event::Done]);
}
