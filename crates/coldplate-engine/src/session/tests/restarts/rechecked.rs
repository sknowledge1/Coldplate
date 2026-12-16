use super::*;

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
            if shown {
                assert_ne!(handle(&mut f, request.clone()).reply, [Event::Done]);
                let report = later(&after_restart(), 3, Some(f.port.settings.checksum()));
                sample_report(&mut f, 5, &report);
                sample_report(&mut f, 6, &later(&report, 1, None));
                assert_ne!(handle(&mut f, request).reply, [Event::Done]);
            }
            assert_eq!((f.port.settings.clone(), f.port.names.clone()), pair);
            assert!(f.port.log.is_empty());
            assert_eq!(stored(&f, 1), original);
            let switch = Request::SwitchProfile {
                profile: 1,
                alarm_now: true,
                put_back: None,
            };
            assert_eq!(handle(&mut f, switch).reply, [Event::Done]);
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
        assert_eq!(
            handle(
                &mut f,
                Request::SwitchProfile {
                    profile: 1,
                    alarm_now: true,
                    put_back: None
                }
            )
            .reply,
            [Event::Done]
        );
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
fn unresolved_reconnect_binds_the_answer_to_both_reports_on_that_octo() {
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
        if change == 0 {
            assert_eq!(handle(&mut f, answer).reply, [Event::Done]);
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
            switch_to(&mut f, 1);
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

fn keep(f: &Fixture) -> Request {
    coldplate_ipc::octo::keep_settings(
        coldplate_ipc::PROTOCOL,
        &octo().serial,
        f.session.changed_notice().unwrap(),
    )
}

fn restore(f: &Fixture) -> Request {
    coldplate_ipc::octo::put_profile_back(
        coldplate_ipc::PROTOCOL,
        &octo().serial,
        f.session.changed_notice().unwrap(),
        false,
    )
}

#[test]
fn consent_keep_reads_both_reports_and_requires_the_question() {
    for change in 0..6 {
        let (mut f, _, _) = waiting();
        let mut answer = keep(&f);
        match change {
            1 => f
                .port
                .settings
                .set(Setting::PowerPreset(pump()), 1200)
                .unwrap(),
            2 => f.port.names.set(NameSlot::Fan(pump()), "New").unwrap(),
            3 => f.port.refuse_names = true,
            4 => f.port.refuse_reads = true,
            5 => answer = Request::KeepDeviceSettings { shown: None },
            _ => (),
        }
        let result = from_client(&mut f, 7, answer);
        assert_eq!(result == [Event::Done], change == 0, "case {change}");
        assert_eq!(f.session.pending_profiles.is_empty(), change == 0);
        assert!(f.port.log.is_empty());
    }
}

#[test]
fn consent_cold_service_reissues_a_usable_question() {
    for put_back in [true, false] {
        let (mut f, _, answer) = waiting();
        f.session.keep_state();
        f.session = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        let events = f.session.connected(&mut f.port, octo()).unwrap();
        assert_eq!(
            notice_in(&events).flatten().as_ref(),
            f.session.changed_notice()
        );
        let fresh = if put_back { restore(&f) } else { keep(&f) };
        assert_ne!(from_client(&mut f, 7, answer), [Event::Done]);
        assert_eq!(from_client(&mut f, 7, fresh), [Event::Done]);
        assert_eq!(f.port.log.len(), usize::from(put_back));
    }
}

#[test]
fn consent_a_second_change_cannot_inherit_a_hold_before_the_first_question() {
    let mut f = held_for_a_change_with_put_back_chosen();
    f.port.log.clear();
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 1200)
        .unwrap();
    let status = later(&before_restart(), 3, Some(f.port.settings.checksum()));
    sample_change(&mut f, 4, &status);
    assert!(f.port.log.is_empty());
    let device = f.session.device.as_ref().unwrap();
    assert!(device.save_held && device.held_by_change.is_none());
    assert_eq!(fan8_power(&f.port), 1200);
}

#[test]
fn consent_two_clients_cannot_mix_answers_to_identical_summaries() {
    let mut f = fixture();
    let first = later(&before_restart(), 0, Some(f.port.settings.checksum()));
    sample_report(&mut f, 1, &first);
    let mut answers = None;
    for (time, power) in [(2, 500), (5, 1200)] {
        f.port
            .settings
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), power)
            .unwrap();
        let next = later(&first, time, Some(f.port.settings.checksum()));
        sample_change(&mut f, time.into(), &next);
        let fresh = restore(&f);
        let accept = keep(&f);
        if let Some((old, old_keep)) = answers.take() {
            assert_ne!(from_client(&mut f, 8, old), [Event::Done]);
            assert_ne!(from_client(&mut f, 8, old_keep), [Event::Done]);
            assert!(f.port.log.is_empty());
            assert_eq!(from_client(&mut f, 8, fresh), [Event::Done]);
            assert_eq!(f.port.log, ["write settings"]);
        } else {
            assert_eq!(from_client(&mut f, 7, accept.clone()), [Event::Done]);
            answers = Some((fresh, accept));
        }
    }
}
