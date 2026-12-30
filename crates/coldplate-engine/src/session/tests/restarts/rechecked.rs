use super::*;

fn asked_again(f: &mut Fixture) -> Request {
    let (settings, writes) = (f.port.settings.clone(), f.port.writes.len());
    let press = Request::SwitchProfile {
        profile: f.port.settings.get(Setting::ActiveProfile) as u8,
        alarm_now: false,
        put_back: None,
    };
    let outcome = handle(f, press);
    assert_eq!(outcome.reply, [Event::Done]);
    let shown = f.session.changed_notice();
    assert!(shown.is_some(), "the question is shown");
    if let Some(again) = notice_in(&outcome.broadcast) {
        assert_eq!(again.as_ref(), shown);
    }
    assert_eq!(f.port.settings, settings);
    assert_eq!(f.port.writes.len(), writes, "nothing is sent");
    put_back_shown(f, 1)
}

#[test]
fn rechecked_a_profile_answer_needs_the_pair_that_raised_the_question() {
    for change in 0..5 {
        for shown in [false, true] {
            let mut f = fixture();
            let older = pump_kept_in_profile_1(&mut f);
            sample_report(&mut f, 1, &before_restart());
            f.port.settings = older;
            let events = sample_change(&mut f, 3, &after_restart());
            let notice = notice_in(&events).flatten().unwrap();
            let device = f.session.device.as_ref().unwrap();
            assert!(!device.save_held && device.save_at.is_none());
            let request = Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
                put_back: shown.then(|| coldplate_ipc::ShownNotice {
                    serial: octo().serial,
                    notice,
                }),
            };
            f.port.log.clear();
            match change {
                1 => f.port.settings.set(Setting::ActiveProfile, 2).unwrap(),
                2 => f
                    .port
                    .settings
                    .set(Setting::PowerPreset(pump()), 900)
                    .unwrap(),
                3 => f.port.names.set(NameSlot::Fan(pump()), "Changed").unwrap(),
                4 => f.port.refuse_names = true,
                _ => (),
            }
            let pair = (f.port.settings.clone(), f.port.names.clone());
            let original = stored(&f, 1);
            let result = handle(&mut f, request.clone());
            if !shown {
                assert_eq!(result.reply, [Event::Done]);
                assert_eq!((f.port.settings.clone(), f.port.names.clone()), pair);
                assert!(f.port.log.is_empty(), "the active profile sends nothing");
                assert!(f.session.changed_notice().is_some());
                continue;
            }
            if change == 0 {
                assert_eq!(result.reply, [Event::Done]);
                assert_eq!(f.port.log, ["write settings"]);
                continue;
            }
            assert_ne!(result.reply, [Event::Done], "change {change}");
            if change == 4 {
                assert!(f.session.listening.pending());
                assert!(f.port.log.is_empty());
                continue;
            }
            assert_eq!(notice_in(&result.broadcast), Some(None));
            assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
            assert_eq!(f.session.device.as_ref().unwrap().names, f.port.names);
            assert_ne!(handle(&mut f, request.clone()).reply, [Event::Done]);
            let report = later(&after_restart(), 3, Some(f.port.settings.checksum()));
            sample_report(&mut f, 5, &report);
            sample_report(&mut f, 6, &later(&report, 1, None));
            assert_ne!(handle(&mut f, request).reply, [Event::Done]);
            assert_eq!((f.port.settings.clone(), f.port.names.clone()), pair);
            assert!(f.port.log.is_empty());
            assert_eq!(stored(&f, 1), original);
            let answer = asked_again(&mut f);
            assert_eq!(handle(&mut f, answer).reply, [Event::Done]);
            assert_eq!(f.port.settings, original);
        }
    }
}

#[test]
fn rechecked_a_refresh_cannot_reissue_an_identical_answer_for_different_reports() {
    for rename in [true, false] {
        let mut f = fixture();
        let original = stored(&f, 1);
        let power = Setting::PowerPreset(Fan::from_number(8).unwrap());
        let first = later(&before_restart(), 0, Some(f.port.settings.checksum()));
        sample_report(&mut f, 1, &first);
        f.port.settings.set(power, 500).unwrap();
        let changed = later(&first, 1, Some(f.port.settings.checksum()));
        let events = sample_change(&mut f, 2, &changed);
        let notice = notice_in(&events).flatten().unwrap();
        assert!(!notice.restarted);
        let answer = Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
            put_back: Some(coldplate_ipc::ShownNotice {
                serial: octo().serial,
                notice,
            }),
        };
        if rename {
            f.port.names.set(NameSlot::Fan(pump()), "Another").unwrap();
        } else {
            f.port.settings.set(power, 600).unwrap();
        }
        f.session.refresh(&mut f.port).unwrap();
        let next = later(&changed, 3, Some(f.port.settings.checksum()));
        sample_report(&mut f, 4, &next);
        sample_report(&mut f, 5, &later(&next, 1, None));
        assert_ne!(handle(&mut f, answer).reply, [Event::Done]);
        assert!(f.port.log.is_empty());
        assert_eq!(stored(&f, 1), original);
        let answer = asked_again(&mut f);
        assert_eq!(handle(&mut f, answer).reply, [Event::Done]);
        assert_eq!(f.port.settings, original);
    }
}

fn waiting() -> (Fixture, Settings, Request) {
    let mut f = fixture();
    let mut changed = f.port.settings.clone();
    changed.set(Setting::PowerPreset(pump()), 500).unwrap();
    let stored = load_waiting_behind_the_restart_question(&mut f, changed);
    let answer = Request::SwitchProfile {
        profile: 1,
        alarm_now: false,
        put_back: Some(coldplate_ipc::ShownNotice {
            serial: octo().serial,
            notice: f.session.changed_notice().unwrap().clone(),
        }),
    };
    (f, stored, answer)
}

#[test]
fn unresolved_rename_does_not_release_a_waiting_profile() {
    for keep in [false, true] {
        let (mut f, stored, answer) = waiting();
        f.port.names.set(NameSlot::Fan(pump()), "Changed").unwrap();
        f.session.refresh(&mut f.port).unwrap();
        sample_report(&mut f, 4, &later(&after_restart(), 2, None));
        assert!(f.port.log.is_empty());
        assert!(!f.session.ready_for_profile());
        assert_ne!(handle(&mut f, answer).reply, [Event::Done]);
        if keep {
            assert_eq!(
                handle(&mut f, Request::KeepDeviceSettings { shown: None }).reply,
                [Event::Done]
            );
        }
        profile_1_comes_back(&mut f, stored);
        assert_eq!(
            f.port.settings.get(Setting::ActiveProfile),
            if keep { 1 } else { 3 }
        );
    }
}

#[test]
fn unresolved_restart_cannot_authorise_an_automatic_restore() {
    for policy in [
        RestartChoice::Ask,
        RestartChoice::PutBack,
        RestartChoice::Nothing,
    ] {
        let (mut f, _, answer) = waiting();
        f.session.config.service.restart = policy;
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 1200)
            .unwrap();
        let report = later(&before_restart(), 1, Some(f.port.settings.checksum()));
        sample_change(&mut f, 4, &report);
        assert!(f.port.log.is_empty(), "{policy:?}");
        assert!(!f.session.ready_for_profile());
        assert_ne!(handle(&mut f, answer).reply, [Event::Done]);
        assert!(f.port.log.is_empty());
    }
}

#[test]
fn unresolved_reconnect_keeps_the_question_for_the_same_settings_on_that_octo() {
    for change in 0..4 {
        let (mut f, stored, answer) = waiting();
        f.session.disconnected();
        let mut other = octo();
        other.serial = "99999-00001".into();
        f.session.connected(&mut f.port, other).unwrap();
        assert!(f.session.changed_notice().is_none());
        assert_ne!(handle(&mut f, answer.clone()).reply, [Event::Done]);
        f.session.disconnected();
        match change {
            1 => f
                .port
                .settings
                .set(Setting::PowerPreset(pump()), 1200)
                .unwrap(),
            2 => f.port.names.set(NameSlot::Fan(pump()), "Other").unwrap(),
            3 => {
                f.session.keep_state();
                f.session = Session::new(
                    Config::default(),
                    Some(f.config_path.clone()),
                    f.session.folders.clone(),
                    Vec::new(),
                    Box::new(FakeDoer::default()),
                );
            }
            _ => (),
        }
        f.session.connected(&mut f.port, octo()).unwrap();
        if change != 1 {
            let current = f.session.changed_notice().unwrap().clone();
            let shown = coldplate_ipc::ShownNotice {
                serial: octo().serial,
                notice: current,
            };
            let put_back = Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
                put_back: Some(shown),
            };
            assert_eq!(
                handle(&mut f, put_back).reply,
                [Event::Done],
                "change {change}"
            );
        } else {
            for _ in 0..2 {
                assert_ne!(
                    handle(&mut f, answer.clone()).reply,
                    [Event::Done],
                    "change {change}"
                );
            }
            assert!(!f.session.ready_for_profile());
            assert!(f.port.log.is_empty());
            let answer = asked_again(&mut f);
            assert_eq!(handle(&mut f, answer).reply, [Event::Done]);
        }
        assert_eq!(f.port.settings, stored);
        assert_eq!(f.port.log, ["write settings"]);
    }
}

#[test]
fn unresolved_reloading_or_resetting_state_cannot_reuse_the_live_answer() {
    for reset in [true, false] {
        let (mut f, _, answer) = waiting();
        let path = f.session.folders.state.clone();
        f.session.keep_state();
        let saved = fs::read(&path).unwrap();
        fs::write(&path, b"{").unwrap();
        f.session.state = State::load(Some(path.clone()));
        let request = if reset {
            Request::ConfirmState {
                recovery: f.session.state_recovery().unwrap(),
            }
        } else {
            fs::write(&path, &saved).unwrap();
            Request::ReadState
        };
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        assert_eq!(f.session.changed_notice().is_none(), reset);
        assert_ne!(handle(&mut f, answer).reply, [Event::Done]);
        assert!(f.port.log.is_empty());
    }
}

#[test]
fn keep_the_current_settings_after_renaming_or_restarting_the_service() {
    for restart in [false, true] {
        let (mut f, stored, _) = waiting();
        let settings = f.port.settings.clone();
        if restart {
            f.session.disconnected();
            f.session.keep_state();
            f.session = Session::new(
                Config::default(),
                Some(f.config_path.clone()),
                f.session.folders.clone(),
                Vec::new(),
                Box::new(FakeDoer::default()),
            );
            f.session.connected(&mut f.port, octo()).unwrap();
        } else {
            let rename = Request::SetName {
                slot: "fan8".into(),
                name: "Rear".into(),
            };
            assert_eq!(handle(&mut f, rename).reply, [Event::Done]);
        }
        assert!(!f.session.ready_for_profile());
        let shown = coldplate_ipc::ShownNotice {
            serial: octo().serial,
            notice: f.session.changed_notice().unwrap().clone(),
        };
        f.port.log.clear();
        assert_eq!(
            handle(&mut f, Request::KeepDeviceSettings { shown: Some(shown) }).reply,
            [Event::Done],
            "restart {restart}"
        );
        assert!(f.session.changed_notice().is_none());
        assert_eq!(f.port.settings, settings);
        assert!(f.port.log.is_empty());
        if !restart {
            profile_1_comes_back(&mut f, stored);
            assert_eq!(f.port.settings.get(Setting::ActiveProfile), 1);
        }
    }
}
