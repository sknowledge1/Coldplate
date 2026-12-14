use super::*;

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
    for resumed in [20_008, 20_008 - 3600, 20_008 + 3600] {
        for warm_after in [MAINTENANCE_HOLD - 9, MAINTENANCE_HOLD - 8] {
            let mut f = fixture();
            let warm = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
            handle(
                &mut f,
                Request::SetActions {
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
            assert_eq!(
                ran,
                warm_after == MAINTENANCE_HOLD - 8,
                "{resumed} {warm_after}"
            );
        }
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
        handle(&mut f, Request::SetActions { actions });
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
fn an_output_action_that_switches_the_global_profile_loads_its_device_profile() {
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
            actions: vec![switching],
        },
    );
    f.port.log.clear();
    sample_report(&mut f, 3, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
}

#[test]
fn an_output_action_that_switches_the_global_profile_writes_nothing_while_output_actions_are_off() {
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
