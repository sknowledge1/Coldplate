use super::*;

#[test]
fn lifecycle_reconnect_compares_the_live_pump_even_at_the_old_checksum() {
    for refuse in [false, true] {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan7.power", 3000));
        let checksum = f.port.settings.checksum();
        sample_report(&mut f, 2, &later(&before_restart(), 1, Some(checksum)));
        f.session.save_now(&mut f.port).unwrap();
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 500)
            .unwrap();
        connect_again(&mut f);
        let boot = later(&after_restart(), 1, Some(checksum));
        f.port.refuse_names = refuse;
        sample_report(&mut f, 3, &boot);
        let mut events = sample_report(&mut f, 4, &later(&boot, 1, None));
        if refuse {
            assert!(notice_in(&events).is_none());
            f.port.refuse_names = false;
            events = sample_report(&mut f, 5, &later(&boot, 2, None));
        }
        assert!(notice_in(&events).flatten().unwrap().restarted);
        assert_eq!(saves(&f), 1);
    }
}

fn external_pump(refuse: bool) -> Fixture {
    let mut f = fan8_alarm_raised_earlier();
    f.session.config.service.restart = RestartChoice::Ask;
    handle(&mut f, set("fan7.power", 3000));
    handle(&mut f, set("fan8.power", 4300));
    let written = later(
        &status_with_alarms(0, FAN8_ALARM),
        1,
        Some(f.port.settings.checksum()),
    );
    sample_report(&mut f, 2, &written);
    if refuse {
        f.port.refuse_names = true;
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.port.refuse_names = false;
    }
    f.port
        .settings
        .set(Setting::PowerPreset(pump()), 500)
        .unwrap();
    let changed = later(&written, 1, Some(f.port.settings.checksum()));
    sample_report(&mut f, 3, &changed);
    sample_report(&mut f, 4, &later(&changed, 1, None));
    assert!(f.session.changed_notice().is_some());
    assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
    f.port.log.clear();
    f
}

fn refuse_unrelated_edit(mut f: Fixture) {
    let reply = from_client(&mut f, 7, set("fan6.power", 700));
    assert!(matches!(&reply[..], [Event::Failed { .. }]));
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 4)
        .unwrap();
    assert!(f.port.log.is_empty());
    assert!(f.session.device.as_ref().unwrap().save_held);
    let retry = reviewed(&f, Change::RetrySave);
    assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
    assert_eq!(saves(&f), 1);
}

#[test]
fn lifecycle_external_settings_after_a_refused_save_stay_held() {
    refuse_unrelated_edit(external_pump(true));
}

#[test]
fn lifecycle_a_new_edit_cannot_replace_the_pair_before_the_first_deadline() {
    refuse_unrelated_edit(external_pump(false));
}

#[test]
fn lifecycle_a_review_of_the_changed_cache_cannot_authorise_a_new_save() {
    let mut f = external_pump(false);
    let mut settings = f.port.settings.clone();
    settings
        .set(Setting::PowerPreset(Fan::from_number(6).unwrap()), 700)
        .unwrap();
    let request = import(&f, &settings, None);
    assert!(matches!(
        &handle(&mut f, request).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty());
}

#[test]
fn lifecycle_forgetting_an_alarm_cannot_park_a_different_pair() {
    let mut f = external_pump(false);
    let start = f.start;
    let answer = forget_fan8(&mut f, true, start);
    assert!(matches!(&answer.reply[..], [Event::Failed { .. }]));
    assert!(!f.session.alarms_pending());
    assert!(f.port.log.is_empty());
}

fn interrupted_import() -> Fixture {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 4300));
    let request = import(&f, &f.port.settings, None);
    f.port.refuse_names = true;
    assert!(matches!(
        &handle(&mut f, request).reply[..],
        [Event::Failed { .. }]
    ));
    f
}

#[test]
fn lifecycle_stop_and_sleep_recheck_both_reports_after_an_incomplete_import() {
    for sleep in [false, true] {
        for mismatch in [false, true] {
            let mut f = interrupted_import();
            f.port.refuse_names = false;
            if mismatch {
                f.port
                    .settings
                    .set(Setting::PowerPreset(pump()), 500)
                    .unwrap();
            }
            if sleep {
                f.session.going_to_sleep(Some(&mut f.port)).unwrap();
            } else {
                f.session.finish(Some(&mut f.port));
            }
            assert_eq!(saves(&f), usize::from(!mismatch));
            assert_eq!(f.session.device.as_ref().unwrap().save_held, mismatch);
        }
    }
}

#[test]
fn lifecycle_an_incomplete_import_cannot_hide_a_refused_shutdown_save() {
    let mut f = interrupted_import();
    assert!(f.session.save_now(&mut f.port).unwrap_err().sent_nothing());
    assert_eq!(saves(&f), 0);
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(saves(&f), 0);
    f.port.refuse_names = false;
    f.session.woke();
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(saves(&f), 1);
}

#[test]
fn lifecycle_refresh_counts_real_failures_across_status_retries() {
    for recover in [false, true] {
        let mut f = fixture();
        sample_report(&mut f, 1, &status_report());
        f.port.corrupt_names = true;
        f.session.refresh(&mut f.port).unwrap();
        sample_report(&mut f, 2, &status_report());
        f.port.corrupt_names = false;
        f.port.refuse_names = true;
        sample_report(&mut f, 3, &status_report());
        f.port.refuse_names = false;
        f.port.corrupt_names = !recover;
        let result = f.session.sample(
            4,
            Some(&status_report()),
            vec![Some(4000); 4],
            Some(&mut f.port),
        );
        assert_eq!(result.is_ok(), recover);
        if recover {
            assert!(!f.session.listening.pending());
            f.port.corrupt_names = true;
            f.session.refresh(&mut f.port).unwrap();
            sample_report(&mut f, 5, &status_report());
            assert!(
                f.session
                    .sample(
                        6,
                        Some(&status_report()),
                        vec![Some(4000); 4],
                        Some(&mut f.port)
                    )
                    .is_err()
            );
        }
    }
}
#[test]
fn lifecycle_a_direct_edit_waits_for_the_original_save_comparison() {
    let mut f = external_pump(false);
    let result = handle(&mut f, set("fan6.power", 700));
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    assert!(f.port.log.is_empty());
    f.port.settings = f
        .session
        .device
        .as_ref()
        .unwrap()
        .owed_settings()
        .unwrap()
        .clone();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["save"]);
    assert!(f.session.changed_notice().is_none());
    assert_eq!(handle(&mut f, set("fan6.power", 700)).reply, [Event::Done]);
}

#[test]
fn lifecycle_a_refused_early_profile_restore_makes_the_hold_visible() {
    let mut f = external_pump(false);
    f.port.refuse_write = true;
    let refused = put_back(&mut f, 1);
    assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
    assert!(held_in(&refused.broadcast));
    assert!(f.session.changed_notice().is_some());
    assert!(f.port.log.is_empty());
    f.port.refuse_write = false;
    assert_eq!(put_back(&mut f, 1).reply, [Event::Done]);
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn lifecycle_a_pending_edit_survives_an_expired_profile_request() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 4300));
    let queued = Instant::now();
    connect_again(&mut f);
    let switch = Request::SwitchProfile {
        profile: 2,
        alarm_now: false,
        put_back: None,
    };
    let result = f
        .session
        .handle_from(7, switch, Some(&mut f.port), Some(queued), Instant::now());
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    assert_eq!(fan8_power(&f.port), 4300);
}

#[test]
fn lifecycle_alarm_recovery_keeps_the_original_edit_across_a_lost_reply() {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 4300));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.unplug_after_settings = true;
    f.port.lose_answers = true;
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
    assert!(f.session.alarms_pending());
    f.port.lose_answers = false;
    f.port.unplug_after_settings = false;
    f.port.fail_reads = false;
    f.port.fail_names = false;
    connect_again(&mut f);
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(saves(&f), 0);
    sample_report(&mut f, 3, &status_with_alarms(0, 0));
    assert!(!f.session.alarms_pending());
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 2)
        .unwrap();
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(
        f.port.log,
        ["write settings", "write settings", "write settings", "save"]
    );
}

#[test]
fn lifecycle_an_alarm_deadline_outlasts_the_save_timer() {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 4300));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.session
        .tick(Some(&mut f.port), start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 0);
    assert_eq!(alarm_flags(&f.port), [0, 0]);
    f.session.forget_until = Some(Instant::now());
    sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
    f.session
        .tick(Some(&mut f.port), start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(saves(&f), 1);
}

#[test]
fn lifecycle_an_alarm_and_its_parked_save_follow_only_the_original_controller() {
    for rename in [false, true] {
        let mut f = fan8_alarm_raised_earlier();
        handle(&mut f, set("fan8.power", 4300));
        let start = f.start;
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
        assert_eq!(alarm_flags(&other), [0, 0]);
        if rename {
            f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        }
        let names = f.port.names.clone();
        f.port.log.clear();
        connect_again(&mut f);
        f.session
            .tick(Some(&mut f.port), start + SAVE_DELAY * 3)
            .unwrap();
        assert_eq!(f.port.names, names);
        assert_eq!(alarm_flags(&f.port), [0, 0x80]);
        assert_eq!(saves(&f), usize::from(!rename));
        assert_eq!(f.port.log.len(), 1 + saves(&f));
        assert!(other.log.is_empty());
    }
}

#[test]
fn renew_a_second_change_before_the_deadline_expires_the_first_answer() {
    for tick in [false, true] {
        let mut f = external_pump(false);
        let notice = f.session.changed_notice().unwrap().clone();
        let answer = Request::SwitchProfile {
            profile: notice.profile,
            alarm_now: false,
            put_back: Some(coldplate_ipc::ShownNotice {
                serial: octo().serial,
                notice,
            }),
        };
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 600)
            .unwrap();
        if tick {
            f.session
                .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 2)
                .unwrap();
        }
        for _ in 0..2 {
            assert_ne!(handle(&mut f, answer.clone()).reply, [Event::Done]);
        }
        assert!(f.port.log.is_empty());
        assert!(f.session.device.as_ref().unwrap().save_held);
        let retry = reviewed(&f, Change::RetrySave);
        assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
        assert_eq!(f.port.log, ["save"]);
    }
}

#[test]
fn renew_an_observed_return_to_the_owed_pair_still_saves_once() {
    let mut f = external_pump(false);
    f.port.settings = f
        .session
        .device
        .as_ref()
        .unwrap()
        .owed_settings()
        .unwrap()
        .clone();
    f.session.read_again(&mut f.port).unwrap();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["save"]);
    assert!(f.session.changed_notice().is_none());
}

#[test]
fn visible_a_second_change_while_unplugged_retires_the_original_answer() {
    for change in 0..3 {
        let mut f = external_pump(false);
        let shown = coldplate_ipc::ShownNotice {
            serial: octo().serial,
            notice: f.session.changed_notice().unwrap().clone(),
        };
        f.session.disconnected();
        match change {
            1 => f.port.names.set(NameSlot::Fan(pump()), "Renamed").unwrap(),
            2 => f
                .port
                .settings
                .set(Setting::PowerPreset(pump()), 600)
                .unwrap(),
            _ => (),
        }
        let settings = f.port.settings.clone();
        let names = f.port.names.clone();
        let events = f.session.connected(&mut f.port, octo()).unwrap();
        let answer = Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
            put_back: Some(shown),
        };
        let reply = handle(&mut f, answer.clone()).reply;
        if change == 0 {
            assert_eq!(reply, [Event::Done]);
            f.session.save_now(&mut f.port).unwrap();
            assert_eq!(f.port.log, ["write settings", "save"]);
        } else {
            assert_ne!(reply, [Event::Done]);
            assert!(held_in(&events));
            assert_ne!(handle(&mut f, answer).reply, [Event::Done]);
            f.session.save_now(&mut f.port).unwrap();
            assert_eq!(f.port.settings, settings);
            assert_eq!(f.port.names, names);
            assert!(f.port.log.is_empty());
            let retry = reviewed(&f, Change::RetrySave);
            assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
            assert_eq!(f.port.log, ["save"]);
        }
    }
}

fn recheck_original(apply: bool) {
    for change in 0..3 {
        let mut f = external_pump(false);
        let request = if apply {
            import(&f, &f.port.settings, None)
        } else {
            Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
                put_back: None,
            }
        };
        let device = f.session.device.as_ref().unwrap();
        f.port.settings = device.owed_settings().unwrap().clone();
        match change {
            1 => f
                .port
                .settings
                .set(Setting::PowerPreset(pump()), 750)
                .unwrap(),
            2 => f.port.names.set(NameSlot::Fan(pump()), "Another").unwrap(),
            _ => (),
        }
        let outcome = handle(&mut f, request);
        assert_ne!(outcome.reply, [Event::Done]);
        assert!(f.port.log.is_empty());
        assert_eq!(held_in(&outcome.broadcast), change != 0);
        let device = f.session.device.as_ref().unwrap();
        assert_eq!(device.settings, f.port.settings);
        assert_eq!(device.names, f.port.names);
        assert_eq!(device.save_held, change != 0);
        for n in 2..=3 {
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY * n)
                .unwrap();
        }
        assert_eq!(saves(&f), usize::from(change == 0));
        assert_eq!(f.session.changed_notice().is_none(), change == 0);
    }
}

#[test]
fn rechecked_an_outdated_import_leaves_a_matching_save_due() {
    recheck_original(true);
}

#[test]
fn rechecked_an_outdated_switch_leaves_a_matching_save_due() {
    recheck_original(false);
}
