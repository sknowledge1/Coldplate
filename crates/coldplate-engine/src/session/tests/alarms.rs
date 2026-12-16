use super::*;

#[test]
fn forgetting_an_alarm_switches_it_off_unsaved_until_the_mark_is_gone() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    handle(&mut f, set("fan8.power", 500));

    let outcome = forget_fan8(&mut f, false, start);
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    assert_eq!(f.port.log, ["write settings", "write settings"]);

    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(
        f.port.log,
        ["write settings", "write settings", "write settings", "save"]
    );
    assert_eq!(fan8_power(&f.port), 500);
}

#[test]
fn a_forgotten_alarm_goes_back_on_after_5_s_after_a_lost_device_and_at_a_stop() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    let long_ago = Instant::now()
        .checked_sub(FORGET_WITHIN * 2)
        .unwrap_or(f.start);
    forget_fan8(&mut f, false, long_ago);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "after the time limit");

    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "after a lost device");
    sample_report(&mut f, 3, &status_with_alarms(0, FAN8_ALARM));

    handle(&mut f, set("fan8.power", 500));
    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.port.log.clear();
    f.session.finish(Some(&mut f.port));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "at a stop");
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_forget_whose_read_back_fails_still_switches_the_alarm_back_on() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    f.port.lose_answers = true;
    let outcome = forget_fan8(&mut f, false, start);
    assert!(
        matches!(outcome.reply.first(), Some(Event::Failed { .. })),
        "expected a failure when the alarm could not be read back"
    );
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.port.lose_answers = false;
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(f.port.log, ["write settings", "write settings"]);
}

#[test]
fn a_forgotten_alarm_goes_back_on_after_a_restart_of_the_service_on_its_own_device_only() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    f.session.keep_state();
    let mut session = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    let mut other = FakePort::new();
    let stranger = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    session.connected(&mut other, stranger).unwrap();
    assert!(other.log.is_empty(), "{:?}", other.log);
    session.disconnected();

    f.port.log.clear();
    session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_forgotten_alarm_is_left_as_found_when_the_settings_changed_meanwhile() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.session.keep_state();
    let mut session = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    f.port.settings.set(Setting::SignalOutput, 1).unwrap();
    f.port.log.clear();
    session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn an_alarm_left_off_blocks_settings_names_and_saves_until_verified() {
    let mut f = failed_alarm_restore();
    for _ in 0..2 {
        connect_again(&mut f);
        f.session.save_now(&mut f.port).unwrap();
        assert!(f.session.alarms_pending());
        assert!(f.port.log.is_empty());
    }
    let due = f.start + SAVE_DELAY * 2;
    for second in 3..13 {
        sample_report(&mut f, second, &status_with_alarms(0, 0));
        f.session.tick(Some(&mut f.port), due).unwrap();
    }
    for request in [
        set("fan8.power", 600),
        Request::SetName {
            slot: "fan8".into(),
            name: "New".into(),
        },
        Request::SwitchProfile {
            profile: 2,
            alarm_now: true,
            put_back: None,
        },
        Request::SaveProfile { profile: 2 },
        Request::CopyFanToProfiles {
            fan: 8,
            confirmed: true,
        },
    ] {
        assert!(matches!(
            handle(&mut f, request).reply.first(),
            Some(Event::Failed { .. })
        ));
    }
    feed(&mut f, 1, "hwmon/cpu/temp1");
    sample_report(&mut f, 13, &status_report());
    assert!(!f.port.sent.is_empty());
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    f.session.woke();
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session.finish(Some(&mut f.port));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    let state = State::load(Some(f.session.folders.state.clone()));
    assert!(state.stored.alarms_off[&octo().serial].failed);
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
        .unwrap();
    f.session.refresh(&mut f.port).unwrap();
    assert!(f.session.alarms_pending());
    assert!(f.port.log.is_empty());
    sample_report(&mut f, 14, &status_with_alarms(0, 0));
    assert!(!f.session.alarms_pending());
    f.session.tick(Some(&mut f.port), due).unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_failed_read_with_an_alarm_off_never_authorises_a_retry_or_save() {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 500));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.log.clear();
    f.port.fail_reads = true;
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    f.port.fail_reads = false;
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.session.alarm_recovery().is_some());
    assert!(f.port.log.is_empty());
}

#[test]
fn an_alarm_is_not_switched_off_without_a_durable_record() {
    let mut f = fan8_alarm_raised_earlier();
    fs::create_dir_all(f.session.folders.state.with_extension("json.tmp")).unwrap();
    let start = f.start;
    let answer = forget_fan8(&mut f, false, start);
    assert!(matches!(answer.reply.first(), Some(Event::Failed { .. })));
    assert!(f.port.log.is_empty());
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
}

#[test]
fn a_lost_reply_on_switching_an_alarm_back_on_needs_only_a_read() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.lose_answers = true;
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    assert!(!f.session.alarms_pending());
    assert_eq!(f.port.log, ["write settings", "write settings"]);
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
}

#[test]
fn only_the_reviewed_alarm_can_be_left_off_or_switched_back_on() {
    for switch_on in [false, true] {
        let mut f = failed_alarm_restore();
        let reviewed = f.session.alarm_recovery().unwrap();
        f.port.settings.set(Setting::SignalOutput, 1).unwrap();
        let stale = handle(
            &mut f,
            Request::ResolveAlarm {
                recovery: reviewed,
                switch_on,
            },
        );
        assert!(matches!(stale.reply.first(), Some(Event::Failed { .. })));
        assert!(f.port.log.is_empty());
        let recovery = f.session.alarm_recovery().unwrap();
        let answer = handle(
            &mut f,
            Request::ResolveAlarm {
                recovery,
                switch_on,
            },
        );
        assert_eq!(answer.reply, [Event::Done]);
        assert!(!f.session.alarms_pending());
        assert_eq!(f.port.settings.get(Setting::SignalOutput), 1);
        assert_eq!(alarm_flags(&f.port), [0, if switch_on { 0x80 } else { 0 }]);
        f.session.finish(Some(&mut f.port));
        assert_eq!(f.port.log.len(), usize::from(switch_on));
    }
}

#[test]
fn a_failed_record_clear_keeps_an_owed_save_blocked() {
    let mut f = failed_alarm_restore();
    let temporary = f.session.folders.state.with_extension("json.tmp");
    fs::create_dir(&temporary).unwrap();
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
        .unwrap();
    connect_again(&mut f);
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.session.alarms_pending());
    assert!(f.port.log.is_empty());
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert!(f.session.alarms_pending());
    assert!(f.port.log.is_empty());
    fs::remove_dir(temporary).unwrap();
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 4, &status_with_alarms(0, 0));
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_pumps_speed_alarm_is_forgotten_only_when_confirmed() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    handle(
        &mut f,
        Request::MarkPump {
            fan: 8,
            pump: Some(true),
        },
    );

    let outcome = forget_fan8(&mut f, false, start);
    assert!(
        matches!(
            outcome.reply.first(),
            Some(Event::ForgetAlarmRisks { alarms, risks }) if *alarms == FAN8_ALARM && risks.len() == 1
        ),
        "expected one warning before forgetting the pump speed alarm"
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
}

#[test]
fn the_flow_alarm_is_forgotten_only_when_confirmed() {
    const FLOW_ALARM: u16 = 1 << 12;
    let mut f = fixture();
    handle(&mut f, set("alarm.flow", 1));
    f.session.save_now(&mut f.port).unwrap();
    sample_report(&mut f, 1, &status_with_alarms(0, FLOW_ALARM));
    let flow_on = |f: &Fixture| f.port.settings.get(Setting::FlowAlarm);
    assert_eq!(flow_on(&f), 1);
    f.port.log.clear();
    let forget = |f: &mut Fixture, confirmed: bool| {
        let request = Request::ForgetAlarms {
            alarms: FLOW_ALARM,
            confirmed,
        };
        f.session.handle(request, Some(&mut f.port), f.start)
    };

    let outcome = forget(&mut f, false);
    assert!(
        matches!(
            outcome.reply.first(),
            Some(Event::ForgetAlarmRisks { alarms, risks }) if *alarms == FLOW_ALARM && risks.len() == 1
        ),
        "expected one warning before forgetting the flow alarm"
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(flow_on(&f), 1);
}

#[test]
fn forgetting_an_alarm_is_refused_when_no_copy_can_be_kept() {
    let mut f = fan8_alarm_raised_earlier();
    super::copies::no_room_for_copies(&f);
    let start = f.start;
    let outcome = forget_fan8(&mut f, false, start);
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("Nothing was written")),
        "{:?}",
        outcome.reply
    );
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn switching_a_forgotten_alarm_back_on_keeps_a_copy_of_the_settings_it_replaces() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    let off = f.port.settings.as_report().to_vec();
    fs::remove_dir_all(super::copies::kept_folder(&f)).unwrap();
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(super::copies::copies(&f, "-feature-03.bin"), [off]);
}

#[test]
fn a_refused_save_at_sleep_still_reports_the_restored_alarm() {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 500));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.log.clear();
    f.port.refuse_save = true;
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(events.contains(&Event::AlarmRecovery { recovery: None }));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert!(!f.session.alarms_pending());
    f.port.refuse_save = false;
    let due = start + SAVE_DELAY * 2;
    assert_eq!(f.port.log, ["write settings"]);
    f.session.woke();
    f.session.tick(Some(&mut f.port), due).unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn alarm_recovery_on_reconnect_precedes_a_save_of_both_matching_reports() {
    for changed in [false, true] {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        handle(&mut f, set("fan8.power", 500));
        let expected = f.port.settings.clone();
        forget_fan8(&mut f, false, start);
        f.session.disconnected();
        let mut other = FakePort::new();
        other.settings = f.port.settings.clone();
        other.names = f.port.names.clone();
        let info = DeviceInfo {
            serial: "12345-00099".into(),
            ..octo()
        };
        f.session.connected(&mut other, info).unwrap();
        f.session
            .tick(Some(&mut other), start + SAVE_DELAY * 2)
            .unwrap();
        assert!(other.log.is_empty());
        assert_eq!(
            f.session
                .handle(set("fan8.power", 900), Some(&mut other), start)
                .reply,
            [Event::Done]
        );
        f.session
            .tick(Some(&mut other), start + SAVE_DELAY * 3)
            .unwrap();
        assert_eq!(other.log, ["write settings", "save"]);
        assert_eq!(fan8_power(&other), 900);
        assert!(
            State::load(Some(f.session.folders.state.clone()))
                .stored
                .alarms_off
                .contains_key(&octo().serial)
        );
        f.session.disconnected();
        if changed {
            f.port
                .names
                .set(NameSlot::Fan(Fan::from_number(5).unwrap()), "Rear")
                .unwrap();
        }
        let names = f.port.names.clone();
        f.port.log.clear();
        f.session.connected(&mut f.port, octo()).unwrap();
        assert_eq!(f.port.settings, expected);
        assert_eq!(f.port.log, ["write settings"]);
        assert!(
            State::load(Some(f.session.folders.state.clone()))
                .stored
                .alarms_off
                .is_empty()
        );
        for n in 2..=3 {
            f.session
                .tick(Some(&mut f.port), start + SAVE_DELAY * n)
                .unwrap();
        }
        f.session.finish(Some(&mut f.port));
        assert_eq!(f.port.names, names);
        assert_eq!(f.port.settings, expected);
        if changed {
            assert_eq!(f.port.log, ["write settings"]);
            assert!(super::copies::logged(&f).contains("came back with other settings or names"));
        } else {
            assert_eq!(f.port.log, ["write settings", "save"]);
        }
    }
}

fn passive_alarm(open: bool, sustained: bool, refused: bool) {
    let mut f = failed_alarm_restore();
    let alarm = Setting::FanSpeedAlarm(Fan::from_number(8).unwrap());
    f.port.settings.set(alarm, 1).unwrap();
    if open {
        connect_again(&mut f);
    } else {
        f.session.refresh(&mut f.port).unwrap();
    }
    let waiting = |f: &Fixture| {
        assert!(f.session.alarm_recovery().is_some());
        assert!(
            State::load(Some(f.session.folders.state.clone()))
                .stored
                .alarms_off[&octo().serial]
                .failed
        );
        assert!(f.port.log.is_empty());
    };
    waiting(&f);
    if !sustained {
        f.port.settings.set(alarm, 0).unwrap();
    }
    let due = f.start + SAVE_DELAY * 3;
    f.session.tick(Some(&mut f.port), due).unwrap();
    waiting(&f);
    if refused {
        f.port.refuse_names = true;
        sample_report(&mut f, 3, &status_with_alarms(0, 0));
        waiting(&f);
        f.port.refuse_names = false;
    }
    sample_report(&mut f, 4, &status_with_alarms(0, 0));
    sample_report(&mut f, 5, &status_with_alarms(0, 0));
    f.session.tick(Some(&mut f.port), due + SAVE_DELAY).unwrap();
    f.session.save_now(&mut f.port).unwrap();
    if sustained {
        assert!(!f.session.alarms_pending());
        assert!(
            State::load(Some(f.session.folders.state.clone()))
                .stored
                .alarms_off
                .is_empty()
        );
        assert_eq!(f.port.log, ["save"]);
    } else {
        waiting(&f);
        assert!(matches!(
            &from_client(&mut f, 7, set("fan8.power", 700))[..],
            [Event::Failed { .. }]
        ));
        waiting(&f);
    }
}

#[test]
fn paired_an_alarm_must_stay_enabled_after_refresh() {
    for sustained in [false, true] {
        for refused in [false, true] {
            passive_alarm(false, sustained, refused);
        }
    }
}

#[test]
fn paired_an_alarm_must_stay_enabled_after_reconnect() {
    for sustained in [false, true] {
        for refused in [false, true] {
            passive_alarm(true, sustained, refused);
        }
    }
}

#[test]
fn paired_failed_alarm_review_cannot_leave_the_last_route_writable() {
    let mut f = failed_alarm_restore();
    let recovery = f.session.alarm_recovery().unwrap();
    f.port.refuse_names = true;
    let result = handle(
        &mut f,
        Request::ResolveAlarm {
            recovery,
            switch_on: true,
        },
    );
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    assert!(f.session.listening.pending());
    f.port.refuse_names = false;
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert!(!f.session.listening.pending());
    assert!(f.session.alarms_pending());
    assert!(f.port.log.is_empty());
}

#[test]
fn visible_the_five_second_limit_still_applies_while_either_report_is_busy() {
    for settings in [false, true] {
        for switch_on in [false, true] {
            let mut f = fan8_alarm_raised_earlier();
            handle(&mut f, set("fan8.power", 4300));
            let start = f.start;
            forget_fan8(&mut f, false, start);
            f.port.log.clear();
            f.port.refuse_reads = settings;
            f.port.refuse_names = !settings;
            let marked = status_with_alarms(0, FAN8_ALARM);
            f.session.refresh(&mut f.port).unwrap();
            sample_report(&mut f, 2, &marked);
            assert!(f.session.alarm_recovery().is_none());
            f.session.forget_until = Some(start);
            let events = sample_report(&mut f, 3, &marked);
            let recovery = f.session.alarm_recovery().unwrap();
            assert!(events.contains(&Event::AlarmRecovery {
                recovery: Some(recovery.clone())
            }));
            let state = State::load(Some(f.session.folders.state.clone()));
            assert!(state.stored.alarms_off[&octo().serial].failed);
            let request = Request::ResolveAlarm {
                recovery,
                switch_on,
            };
            assert_ne!(handle(&mut f, request.clone()).reply, [Event::Done]);
            sample_report(&mut f, 4, &marked);
            f.session
                .tick(Some(&mut f.port), start + SAVE_DELAY * 2)
                .unwrap();
            assert!(f.port.log.is_empty());
            f.port.refuse_reads = false;
            f.port.refuse_names = false;
            sample_report(&mut f, 5, &marked);
            assert!(f.port.log.is_empty());
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
            assert!(!f.session.alarms_pending());
            f.session.finish(Some(&mut f.port));
            if switch_on {
                assert_eq!(f.port.log, ["write settings", "save"]);
            } else {
                assert!(f.port.log.is_empty());
            }
        }
    }
}

#[test]
fn visible_a_short_refusal_still_restores_the_alarm_automatically() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.log.clear();
    f.port.refuse_names = true;
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    assert!(f.port.log.is_empty());
    f.port.refuse_names = false;
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert_eq!(f.port.log, ["write settings"]);
    assert!(!f.session.alarms_pending());
}

#[test]
fn visible_forget_waits_for_the_current_alarm_history() {
    let mut f = fan8_alarm_raised_earlier();
    let start = f.start;
    connect_again(&mut f);
    assert_ne!(forget_fan8(&mut f, true, start).reply, [Event::Done]);
    assert!(f.port.log.is_empty());
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(forget_fan8(&mut f, true, start).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn visible_a_switch_waits_for_recovery_when_alarm_restoration_fails() {
    for lost in [false, true] {
        let mut f = fan8_alarm_raised_earlier();
        handle(&mut f, set("fan8.power", 4300));
        let start = f.start;
        forget_fan8(&mut f, false, start);
        let off = f.port.settings.clone();
        f.port.log.clear();
        f.port.refuse_write = !lost;
        f.port.lose_answers = lost;
        f.port.unplug_after_settings = lost;
        let answer = handle(
            &mut f,
            Request::SwitchProfile {
                profile: 2,
                alarm_now: false,
                put_back: None,
            },
        );
        assert_ne!(answer.reply, [Event::Done]);
        assert_eq!(f.port.log.len(), usize::from(lost));
        f.session.disconnected();
        f.port = FakePort::new();
        f.port.settings = off;
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session
            .tick(Some(&mut f.port), start + SAVE_DELAY * 2)
            .unwrap();
        assert!(f.port.log.is_empty());
        assert!(f.session.alarm_recovery().is_some());
        assert!(f.session.parked_saves.contains_key(&octo().serial));
    }
}

#[test]
fn visible_a_lost_alarm_reply_at_the_deadline_needs_one_matching_save() {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 4300));
    let start = f.start;
    let expected = f.port.settings.clone();
    forget_fan8(&mut f, false, start);
    f.port.log.clear();
    f.port.lose_answers = true;
    f.session.forget_until = Some(start);
    for second in 2..5 {
        sample_report(&mut f, second, &status_with_alarms(0, FAN8_ALARM));
        f.session
            .tick(Some(&mut f.port), start + SAVE_DELAY * 2)
            .unwrap();
    }
    assert_eq!(f.port.log, ["write settings", "save"]);
    assert_eq!(f.port.settings, expected);
    let device = f.session.device.as_ref().unwrap();
    let stored = Settings::from_report(&device.profiles.load(1).unwrap().unwrap()).unwrap();
    assert_eq!(stored, expected);
    assert!(
        State::load(Some(f.session.folders.state.clone()))
            .stored
            .alarms_off
            .is_empty()
    );
}

fn alarm_packets(open: bool) {
    let mut f = fan8_alarm_raised_earlier();
    assert_eq!(feed(&mut f, 1, "hwmon/cpu/temp1").reply, [Event::Done]);
    let settings = FanOverride {
        output_offset: 10.0,
        ..FanOverride::default()
    };
    assert_eq!(
        handle(&mut f, Request::SetOverride { fan: 1, settings }).reply,
        [Event::Done]
    );
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.log.clear();
    f.port.lose_answers = true;
    f.port.unplug_after_settings = true;
    f.port.sent.clear();
    f.port.overrides.clear();
    let status = status_with_alarms(0, 0);
    if open {
        connect_again(&mut f);
    } else {
        sample_report(&mut f, 2, &status);
    }
    assert!(f.session.alarm_recovery().is_some());
    assert!(f.port.sent.is_empty() && f.port.overrides.is_empty());
    f.port.fail_reads = false;
    f.port.fail_names = false;
    f.port.unplug_after_settings = false;
    f.port.lose_answers = false;
    f.port.refuse_names = true;
    for second in 3..6 {
        sample_report(&mut f, second, &status);
        assert!(f.port.sent.is_empty() && f.port.overrides.is_empty());
        assert!(f.session.alarm_recovery().is_some());
    }
    f.port.refuse_names = false;
    sample_report(&mut f, 6, &status);
    sample_report(&mut f, 7, &status);
    assert_eq!(f.port.sent.len(), 1);
    assert_eq!(f.port.overrides.len(), 1);
    assert!(!f.session.alarms_pending());
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn rechecked_lost_alarm_restoration_pauses_both_feeds() {
    alarm_packets(false);
}

#[test]
fn rechecked_reopening_cannot_clear_uncertainty_after_alarm_restoration() {
    alarm_packets(true);
}
