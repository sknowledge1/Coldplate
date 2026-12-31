use super::*;
use crate::effects::Failure;

fn without_ids(actions: &[OutputAction]) -> Vec<OutputAction> {
    let mut actions = actions.to_vec();
    for action in &mut actions {
        assert!(!action.id.is_empty());
        action.id.clear();
    }
    actions
}

fn above_60(id: u32, from: u32) -> Block {
    let mut block = Block::new(id, Kind::Greater, 0.0, 0.0);
    block.set_input(0, Input::From { from });
    block.set_input(1, Input::Fixed(60.0));
    block
}

#[test]
fn a_shutdown_action_waits_the_alert_delay_after_the_service_starts() {
    for resumed in [10_008, 10_008 - 3600, 10_008 + 3600] {
        let mut f = fixture();
        let always = graph_of(vec![Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0)]);
        handle(
            &mut f,
            Request::SetActions {
                protocol: PROTOCOL,
                actions: vec![shutting_down("Always", always)],
            },
        );
        let hold = u64::from(f.session.config.service.wake_hold);
        for second in 0..8 {
            sample_report(&mut f, 10_000 + second, &status_report());
        }
        let due = resumed + hold - 8;
        for time in resumed..due {
            sample_report(&mut f, time, &status_report());
        }
        assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
        sample_report(&mut f, due, &status_report());
        assert_eq!(*f.done.borrow(), ["power ShutDown"]);
    }
}

#[test]
fn after_maintenance_mode_a_shutdown_action_waits_a_minute_whichever_way_the_clock_steps() {
    let water = |f: &mut Fixture, time: u64, hundredths: i16| {
        f.session
            .sample(
                time,
                Some(&status_with_water(hundredths)),
                vec![None; 4],
                Some(&mut f.port),
            )
            .unwrap();
    };
    for (resumed, warm_after, should_run) in [
        (20_008 + 3600, MAINTENANCE_HOLD - 9, false),
        (20_008 - 3600, MAINTENANCE_HOLD - 8, true),
        (20_008, MAINTENANCE_HOLD - 8, true),
    ] {
        let mut f = fixture();
        let warm = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
        handle(
            &mut f,
            Request::SetActions {
                protocol: PROTOCOL,
                actions: vec![shutting_down("Too warm", warm)],
            },
        );
        for time in 19_970..20_000 {
            water(&mut f, time, 3400);
        }
        let mut service = f.session.config.service.clone();
        service.maintenance = true;
        handle(
            &mut f,
            Request::SetService {
                settings: service.clone(),
            },
        );
        service.maintenance = false;
        handle(&mut f, Request::SetService { settings: service });
        for time in 20_000..20_008 {
            water(&mut f, time, 3400);
        }
        for time in resumed..resumed + warm_after {
            water(&mut f, time, 3400);
        }
        assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
        water(&mut f, resumed + warm_after, 6500);
        let ran = !f.done.borrow().is_empty();
        assert_eq!(ran, should_run, "{resumed} {warm_after}");
    }
}

#[test]
fn a_shutdown_action_does_not_run_on_a_value_never_read_since_the_service_started() {
    for delay in [0, 20] {
        let mut f = fixture();
        let sensor = VirtualSensor {
            id: "water".into(),
            name: "Water".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(vec![reading(2, "octo/sensor1")]),
        };
        handle(
            &mut f,
            Request::SetVirtualSensors {
                protocol: PROTOCOL,
                sensors: vec![sensor],
            },
        );
        let direct = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
        let through = graph_of(vec![above_60(3, 2), reading(2, "host/virtual/water")]);
        let mut actions = vec![
            shutting_down("Too warm", direct),
            shutting_down("Too warm by the sensor", through),
        ];
        for action in &mut actions {
            action.delay = delay;
        }
        handle(
            &mut f,
            Request::SetActions {
                actions,
                protocol: PROTOCOL,
            },
        );
        for second in 0..40 {
            f.session
                .sample(1000 + second, None, vec![None; 4], None)
                .unwrap();
        }
        assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());

        let water = |f: &mut Fixture, time: u64, hundredths: i16| {
            f.session
                .sample(
                    time,
                    Some(&status_with_water(hundredths)),
                    vec![None; 4],
                    Some(&mut f.port),
                )
                .unwrap();
        };
        let mut first = 1040;
        if delay == 0 {
            water(&mut f, first, 3400);
            assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
            first += 1;
        }
        let due = first + u64::from(delay);
        for time in first..due {
            water(&mut f, time, 6500);
        }
        assert!(f.done.borrow().is_empty(), "{delay}: {:?}", f.done.borrow());
        water(&mut f, due, 6500);
        assert_eq!(*f.done.borrow(), ["power ShutDown", "power ShutDown"]);
    }
}

#[test]
fn a_profile_switch_from_an_output_writes_only_when_actions_are_on() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(3)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    sample_report(&mut f, 1, &status_report());
    sample_report(&mut f, 2, &status_report());
    let always = graph_of(vec![Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0)]);
    let switching = OutputAction {
        action: Action::SwitchProfile { profile: 2 },
        ..shutting_down("Switch", always)
    };
    handle(
        &mut f,
        Request::SetActions {
            protocol: PROTOCOL,
            actions: vec![switching],
        },
    );
    f.session.config.service.modules.outputs = false;
    f.port.log.clear();
    sample_report(&mut f, 3, &status_report());
    assert!(f.port.log.is_empty());
    f.session.config.service.modules.outputs = true;
    sample_report(&mut f, 4, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
}

#[test]
fn an_output_action_run_by_hand_loads_its_device_profile_only_while_output_actions_run() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(3)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    sample_report(&mut f, 1, &status_report());
    sample_report(&mut f, 2, &status_report());
    let never = graph_of(vec![Block::new(2, Kind::Constant { value: 0.0 }, 0.0, 0.0)]);
    let switching = OutputAction {
        action: Action::SwitchProfile { profile: 2 },
        ..shutting_down("Switch", never)
    };
    handle(
        &mut f,
        Request::SetActions {
            protocol: PROTOCOL,
            actions: vec![switching],
        },
    );
    sample_report(&mut f, 3, &status_report());
    f.port.log.clear();
    f.session.config.service.modules.outputs = false;
    for index in [0, 1] {
        let refused = handle(&mut f, Request::RunAction { index });
        assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
    }
    f.session.config.service.modules.outputs = true;
    let refused = handle(&mut f, Request::RunAction { index: 1 });
    assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    let ran = handle(&mut f, Request::RunAction { index: 0 });
    assert_eq!(ran.reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
}

#[test]
fn a_failed_command_is_noted_by_its_action_and_never_by_its_command_line() {
    for shut_in in [false, true] {
        let mut f = fixture();
        let failure = Failure::Command {
            action: "Printer off".into(),
            command: "curl -u demo:made-up-password http://printer.invalid/off".into(),
        };
        f.session.note_failures(vec![failure], shut_in);
        let file = f.session.folders.events.join("events-outputs.log");
        let log = fs::read_to_string(file).unwrap();
        assert!(log.contains("\"Printer off\" ended with an error"), "{log}");
        assert_eq!(log.contains("AppImage"), shut_in, "{log}");
        for part in ["curl", "demo", "made-up-password", "printer.invalid"] {
            assert!(!log.contains(part), "{log}");
        }
    }
}

#[test]
fn a_message_lists_its_data_sources_and_keeps_them_across_a_restart() {
    let mut f = fixture();
    let never = graph_of(vec![Block::new(2, Kind::Constant { value: 0.0 }, 0.0, 0.0)]);
    let data = vec!["octo/sensor1".to_string(), "host/gone".to_string()];
    let action = |name: &str, action: Action| OutputAction {
        action,
        ..shutting_down(name, never.clone())
    };
    let (title, sound) = ("Coldplate".to_string(), String::new());
    let actions = vec![
        action(
            "Stays",
            Action::Popup {
                title: title.clone(),
                text: "Look".into(),
                seconds: 0,
                sound: sound.clone(),
                data: data.clone(),
            },
        ),
        action(
            "Tells",
            Action::Notification {
                title,
                text: String::new(),
                seconds: 0,
                sound,
                data: data.clone(),
            },
        ),
        action(
            "Writes",
            Action::Journal {
                text: "Look".into(),
                data: data.clone(),
            },
        ),
        action(
            "Notes",
            Action::Log {
                text: "Look".into(),
                data,
            },
        ),
    ];
    let set = Request::SetActions {
        protocol: PROTOCOL,
        actions: actions.clone(),
    };
    assert_eq!(handle(&mut f, set).reply, [Event::Done]);
    let stored = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(without_ids(&stored.play.actions), actions);
    sample_report(&mut f, 10_000, &status_with_water(3400));
    f.done.borrow_mut().clear();
    for index in 0..4 {
        handle(&mut f, Request::RunAction { index });
    }
    let done = f.done.borrow();
    assert_eq!(done.len(), 3, "{done:?}");
    for (line, before) in done.iter().zip(["Look\n", ": ", "Look\n"]) {
        let (first, list) = line.split_once("Sensors:\n").expect(line);
        assert!(first.ends_with(before), "{line}");
        assert!(list.contains("34.0"), "{line}");
        assert!(list.ends_with("host/gone: - - -"), "{line}");
    }
}

#[test]
fn an_action_whose_profile_or_input_was_deleted_can_still_be_changed_and_deleted() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles.push(profiles.profiles[0].clone());
    let never = graph_of(vec![Block::new(2, Kind::Constant { value: 0.0 }, 0.0, 0.0)]);
    let raise = Action::SetInput {
        input: "boost".into(),
        value: 50.0,
        control: String::new(),
    };
    let mut actions = [Action::SwitchProfile { profile: 5 }, raise].map(|action| {
        let named = shutting_down("Before", never.clone());
        OutputAction { action, ..named }
    });
    for request in [
        Request::SetGlobalProfiles { profiles },
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![boost()],
        },
        Request::SetActions {
            protocol: PROTOCOL,
            actions: actions.to_vec(),
        },
        Request::RemoveGlobalProfile { profile: 5 },
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![],
        },
    ] {
        assert_eq!(handle(&mut f, request).reply, vec![Event::Done]);
    }
    actions[0].action = Action::None;
    assert_eq!(without_ids(&f.session.config.play.actions), actions);

    let refused = handle(&mut f, Request::RunAction { index: 1 }).reply;
    assert!(matches!(refused[..], [Event::Failed { .. }]), "{refused:?}");

    for action in &mut actions {
        action.name = "After".into();
        action.active = false;
    }
    for left in [&actions[..], &actions[1..], &[]] {
        let request = Request::SetActions {
            protocol: PROTOCOL,
            actions: left.to_vec(),
        };
        assert_eq!(handle(&mut f, request).reply, vec![Event::Done]);
        assert_eq!(without_ids(&f.session.config.play.actions), left);
    }
}

#[test]
fn the_message_of_an_action_without_a_text_of_its_own_is_only_noted_in_the_log() {
    let mut f = fixture();
    let never = graph_of(vec![Block::new(2, Kind::Constant { value: 0.0 }, 0.0, 0.0)]);
    let told = |name: &str, action, message: &str, log| OutputAction {
        action,
        message: message.into(),
        log,
        ..shutting_down(name, never.clone())
    };
    let sound = || Action::Sound {
        sound: "Beep".into(),
    };
    let actions = vec![
        told("Plays", sound(), "{name} at {value}", true),
        told("Notes", Action::None, "Only noted", true),
        told("Bare", sound(), "", true),
        told("Quiet", sound(), "Not noted", false),
    ];
    let set = |actions: &[OutputAction]| Request::SetActions {
        protocol: PROTOCOL,
        actions: actions.to_vec(),
    };
    assert_eq!(handle(&mut f, set(&actions)).reply, [Event::Done]);
    let stored = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(without_ids(&stored.play.actions), actions);
    sample_report(&mut f, 1, &status_report());
    f.done.borrow_mut().clear();
    for index in 0..4 {
        handle(&mut f, Request::RunAction { index });
    }
    let done = f.done.borrow().clone();
    assert_eq!(done.len(), 3, "{done:?}");
    assert!(!done.iter().any(|line| line.contains("noted")), "{done:?}");
    let file = f.session.folders.events.join("events-outputs.log");
    let log = fs::read_to_string(file).unwrap();
    for (name, message) in [("Plays", "Plays at "), ("Notes", "Only noted")] {
        let noted =
            |line: &str| line.contains(&format!("\"{name}\" runs (")) && line.contains(message);
        assert!(log.lines().any(noted), "{log}");
    }
    assert!(
        log.trim_end()
            .lines()
            .any(|line| line.contains("\"Bare\"") && line.ends_with(')')),
        "{log}"
    );
    assert!(!log.contains("Quiet"), "{log}");

    let mut long = actions;
    long[0].message = "x".repeat(2001);
    let refused = handle(&mut f, set(&long)).reply;
    assert!(
        matches!(&refused[..], [Event::Failed { .. }]),
        "{refused:?}"
    );
}
