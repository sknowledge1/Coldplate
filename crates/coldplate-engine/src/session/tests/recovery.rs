use super::super::scheduling::Chosen;
use super::*;

fn restart_for_state(f: &mut Fixture) {
    let mut config = f.session.config.clone();
    config.service.guard_shutdown = true;
    config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    config.play.actions = vec![shutting_down("Power", Graph::empty())];
    f.session = Session::new(
        config,
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer {
            done: Rc::clone(&f.done),
        }),
    );
    f.session.connected(&mut f.port, octo()).unwrap();
}

#[test]
fn a_damaged_state_survives_restarts_without_a_profile_write_or_shutdown() {
    for bytes in [
        r#"{"shutdowns":3,"devices":"#,
        r#"{"shutdowns":"lost"}"#,
        "[]",
    ] {
        let mut f = fixture();
        let path = f.session.folders.state.clone();
        fs::write(&path, bytes).unwrap();
        for _ in 0..2 {
            restart_for_state(&mut f);
            assert!(f.session.state.blocked());
            feed(&mut f, 1, "hwmon/cpu/temp1");
            sample_report(&mut f, 1, &status_report());
            assert!(!f.port.sent.is_empty());
            let start = f.start;
            assert!(matches!(
                forget_fan8(&mut f, true, start).reply.first(),
                Some(Event::Failed { .. })
            ));
            assert!(matches!(
                handle(&mut f, set("fan8.power", 500)).reply.first(),
                Some(Event::Failed { .. })
            ));
            let outcome = handle(&mut f, Request::RunAction { index: 0 });
            assert_eq!(
                outcome.reply,
                [Event::Failed {
                    message: f.session.state_recovery().unwrap().text(),
                }]
            );
            f.session
                .tick(Some(&mut f.port), start + Duration::from_secs(15))
                .unwrap();
            f.session.finish(Some(&mut f.port));
            assert!(f.port.log.is_empty(), "{:?}", f.port.log);
            assert!(
                f.done
                    .borrow()
                    .iter()
                    .all(|item| !item.starts_with("power "))
            );
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
        fs::write(&path, r#"{"shutdowns":3,"inputs":{"old":4.0}}"#).unwrap();
        assert_eq!(handle(&mut f, Request::ReadState).reply, [Event::Done]);
        assert!(f.session.config.service.maintenance);
        assert_eq!(f.session.state.stored.inputs["old"], 4.0);
        assert!(!f.session.state.blocked());
        assert!(f.port.log.is_empty());
    }
}

#[test]
fn resetting_damaged_state_guards_saves_until_the_live_alarms_are_reviewed() {
    let mut f = fixture();
    let path = f.session.folders.state.clone();
    let lost = b"{\"shutdowns\":3,";
    fs::write(&path, lost).unwrap();
    restart_for_state(&mut f);
    let recovery = f.session.state_recovery().unwrap();
    fs::write(&path, b"{").unwrap();
    assert!(matches!(
        handle(
            &mut f,
            Request::ConfirmState {
                recovery: recovery.clone()
            }
        )
        .reply
        .first(),
        Some(Event::Failed { .. })
    ));
    fs::write(&path, lost).unwrap();
    assert_eq!(
        handle(&mut f, Request::ConfirmState { recovery }).reply,
        [Event::Done]
    );
    let copy = path.with_added_extension("damaged-1");
    assert_eq!(fs::read(&copy).unwrap(), lost);
    use std::os::unix::fs::PermissionsExt as _;
    assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o077, 0);
    f.session.finish(Some(&mut f.port));
    restart_for_state(&mut f);
    sample_report(&mut f, 1, &status_report());
    assert!(matches!(
        handle(&mut f, set("fan8.power", 500)).reply.first(),
        Some(Event::Failed { .. })
    ));
    let recovery = f.session.state_recovery().unwrap();
    let alarm = Setting::FanSpeedAlarm(Fan::from_number(8).unwrap());
    f.port
        .settings
        .set(alarm, 1 - f.port.settings.get(alarm))
        .unwrap();
    assert!(matches!(
        handle(&mut f, Request::ConfirmState { recovery })
            .reply
            .first(),
        Some(Event::Failed { .. })
    ));
    let recovery = f.session.state_recovery().unwrap();
    assert_eq!(
        handle(&mut f, Request::ConfirmState { recovery }).reply,
        [Event::Done]
    );
    assert!(f.port.log.is_empty());
    assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);

    f.session.disconnected();
    let other = DeviceInfo {
        serial: "10000-00002".into(),
        ..octo()
    };
    f.session.connected(&mut f.port, other).unwrap();
    assert!(f.session.state_recovery().is_some());
    assert!(matches!(
        handle(&mut f, set("fan8.power", 600)).reply.first(),
        Some(Event::Failed { .. })
    ));
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_reset_cannot_drop_the_shutdown_record_if_its_copy_fails() {
    let mut f = fixture();
    let path = f.session.folders.state.clone();
    let lost = b"{\"shutdowns\":3,";
    fs::write(&path, lost).unwrap();
    restart_for_state(&mut f);
    for index in 1..=3 {
        fs::create_dir(path.with_added_extension(format!("damaged-{index}"))).unwrap();
    }
    let recovery = f.session.state_recovery().unwrap();
    assert!(matches!(
        handle(&mut f, Request::ConfirmState { recovery })
            .reply
            .first(),
        Some(Event::Failed { .. })
    ));
    f.session.finish(Some(&mut f.port));
    assert_eq!(fs::read(&path).unwrap(), lost);
    assert!(f.session.state.blocked());
}

#[test]
fn an_inaccessible_state_never_becomes_a_fresh_start_on_retry() {
    let mut f = fixture();
    let path = f.session.folders.state.clone();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    restart_for_state(&mut f);
    assert!(f.session.state.save_durable().is_err());
    assert_eq!(
        f.session.state_recovery(),
        Some(coldplate_ipc::state::Recovery::Inaccessible)
    );
    fs::remove_dir(&path).unwrap();
    assert!(matches!(
        handle(&mut f, Request::ReadState).reply.first(),
        Some(Event::Failed { .. })
    ));
    f.session.keep_state();
    assert!(!path.exists());
    fs::write(&path, r#"{"shutdowns":1}"#).unwrap();
    assert_eq!(handle(&mut f, Request::ReadState).reply, [Event::Done]);
    assert_eq!(f.session.state.stored.shutdowns, 1);
}

#[test]
fn a_guarded_power_action_requires_a_durable_count_after_an_earlier_snapshot() {
    for what in [Power::ShutDown, Power::Restart] {
        let mut f = fixture();
        restart_for_state(&mut f);
        f.session.config.play.actions[0].action = Action::Computer { what };
        f.session.started = Some(1);
        let path = f.session.folders.state.clone();
        let temp = path.with_added_extension("tmp");
        fs::create_dir(&temp).unwrap();
        let outcome = handle(&mut f, Request::RunAction { index: 0 });
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert!(matches!(
            outcome.broadcast.as_slice(),
            [Event::Actions { .. }]
        ));
        assert!(
            f.done
                .borrow()
                .iter()
                .all(|item| !item.starts_with("power "))
        );
        assert_eq!(f.session.state.stored.shutdowns, 0);
        fs::remove_dir(&temp).unwrap();
        f.session.state.stored.shutdowns = 2;
        f.session.state.touch(f.start);
        f.session
            .state
            .save_if_due(f.start + Duration::from_secs(10))
            .unwrap();
        f.session.run_action(0, 1.0, 3, None, f.start);
        assert!(
            f.done
                .borrow()
                .iter()
                .any(|item| item.starts_with("power "))
        );
        let stored = State::load(Some(path));
        assert_eq!(stored.stored.shutdowns, 3);
        assert_eq!(stored.stored.shutdown_times, [3]);
        restart_for_state(&mut f);
        assert!(f.session.config.service.maintenance);
    }
}

#[test]
fn the_crash_text_joins_the_event_log_only_after_an_unexpected_end() {
    for crashed in [true, false] {
        let mut f = fixture();
        if !crashed {
            f.session.finish(None);
        }
        f.session.keep_state();
        let text = f.session.folders.state.with_file_name("crash.txt");
        fs::write(&text, "main.rs:1:1: broken").unwrap();
        let again = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        drop(again);
        let log = fs::read_to_string(f.session.folders.events.join("events.log")).unwrap();
        assert_eq!(log.contains("main.rs:1:1: broken"), crashed);
        assert!(!text.exists());
    }
}

#[test]
fn a_service_that_hands_over_keeps_the_profile_and_inputs_without_a_write() {
    let mut f = fixture();
    let mut config = f.session.config.clone();
    config.service.start_delay = 30;
    config.play.inputs = vec![boost()];
    config.play.profiles.profiles[0].actions = vec![device_profile(2)];
    config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    let again = |f: &mut Fixture| {
        f.session = Session::new(
            config.clone(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            f.session.hardware.clone(),
            Box::new(FakeDoer {
                done: Rc::clone(&f.done),
            }),
        );
        f.session.connected(&mut f.port, octo()).unwrap();
    };
    again(&mut f);
    sample_report(&mut f, 1, &status_report());
    let now = f.start;
    f.session
        .switch_global(2, Chosen::Hand, Some(&mut f.port), now)
        .unwrap();
    f.session.input_values = vec![50.0];
    assert!(f.session.can_hand_over());
    f.session.carry_over();
    f.session.finish(Some(&mut f.port));
    f.port.log.clear();

    for _ in 0..2 {
        again(&mut f);
        assert_eq!(f.session.active_profile, 2);
        assert_eq!(f.session.input_values, [50.0]);
        assert_eq!(f.session.start_delay(), 0);
    }
    f.session.started();
    sample_report(&mut f, 2, &status_report());
    assert_eq!(f.session.active_profile, 2);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session.finish(Some(&mut f.port));

    again(&mut f);
    assert_eq!(f.session.active_profile, 0);
    assert_eq!(f.session.input_values, [10.0]);
    assert_eq!(f.session.start_delay(), 30);
}

#[test]
fn a_service_does_not_hand_over_what_only_it_remembers() {
    let mut f = fixture();
    assert!(f.session.can_hand_over());
    f.session.screen.sharing = true;
    assert!(!f.session.can_hand_over());
    f.session.screen.sharing = false;
    f.session.web.trim = (octo().serial, -10.0);
    assert!(!f.session.can_hand_over());
    f.session.web.trim = Default::default();
    f.session.pending_profiles.insert(String::new());
    assert!(!f.session.can_hand_over());
}

#[test]
fn a_service_told_to_stop_before_it_begins_leaves_the_hand_over_for_the_old_one() {
    let mut f = fixture();
    let now = f.start;
    f.session
        .switch_global(2, Chosen::Hand, Some(&mut f.port), now)
        .unwrap();
    f.session.carry_over();
    f.session.finish(None);
    let session = |f: &Fixture| {
        Session::new(
            f.session.config.clone(),
            None,
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        )
    };
    let (_sender, commands) = crate::server::channel();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    crate::server::Service::new(session(&f), Vec::new(), stop).run(commands, Vec::new());
    assert_eq!(session(&f).active_profile, 2);
}
