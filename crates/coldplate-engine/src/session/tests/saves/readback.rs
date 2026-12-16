use super::*;

#[test]
fn readback_put_back_preserves_the_names_from_the_refused_save() {
    for renamed in [true, false] {
        let (mut f, events, names) =
            changed_during_refusal(RestartChoice::PutBack, renamed, false, false);
        assert_eq!(fan8_power(&f.port), 4300);
        f.session
            .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 3)
            .unwrap();
        assert_eq!(saves(&f), usize::from(!renamed));
        assert_eq!(f.session.device.as_ref().unwrap().save_held, renamed);
        if renamed {
            assert!(held_in(&events));
            let retry = reviewed(&f, Change::RetrySave);
            assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
        }
        assert_eq!(saves(&f), 1);
        assert_eq!(f.port.names, names);
    }
}

fn resumed_write() -> Fixture {
    let mut f = fixture();
    let old = later(&before_restart(), 0, Some(f.port.settings.checksum()));
    sample_report(&mut f, 1, &old);
    handle(&mut f, set("fan8.power", 3700));
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    sample_report(&mut f, 2, &later(&old, 1, None));
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 1);
    f
}

#[test]
fn readback_delayed_echo_of_a_resumed_write_allows_both_undo_requests() {
    let mut f = resumed_write();
    let rename = |name: &str| Request::SetName {
        slot: "fan8".into(),
        name: name.into(),
    };
    assert_eq!(from_client(&mut f, 7, rename("Spare")), [Event::Done]);
    let echo = later(&before_restart(), 2, Some(f.port.settings.checksum()));
    sample_report(&mut f, 3, &echo);
    assert_eq!(from_client(&mut f, 7, set("fan8.power", 0)), [Event::Done]);
    assert_eq!(from_client(&mut f, 7, rename("Fan 8")), [Event::Done]);
    assert_eq!(saves(&f), 3);
    assert_eq!(fan8_power(&f.port), 0);
}

#[test]
fn readback_resuming_a_save_does_not_trust_an_unrelated_checksum() {
    let mut f = resumed_write();
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4200)
        .unwrap();
    let changed = later(&before_restart(), 2, Some(f.port.settings.checksum()));
    sample_report(&mut f, 3, &changed);
    assert!(matches!(
        &from_client(&mut f, 7, set("fan8.power", 0))[..],
        [Event::Failed { .. }]
    ));
    sample_report(&mut f, 4, &later(&changed, 1, None));
    assert!(f.session.changed_notice().is_some());
    assert_eq!(fan8_power(&f.port), 4200);
}

fn return_to_a_previous_write(reconnect: bool) {
    let mut f = fixture();
    let old = later(&before_restart(), 0, Some(f.port.settings.checksum()));
    sample_report(&mut f, 1, &old);
    assert_eq!(handle(&mut f, set("fan7.power", 3000)).reply, [Event::Done]);
    if reconnect {
        connect_again(&mut f);
        sample_report(&mut f, 2, &later(&old, 1, None));
    }
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 1);
    let saved = f.port.settings.clone();
    let echo = later(&old, 2, Some(saved.checksum()));
    sample_report(&mut f, 3, &echo);
    f.port
        .settings
        .set(Setting::PowerPreset(pump()), 500)
        .unwrap();
    let other = later(&echo, 1, Some(f.port.settings.checksum()));
    sample_report(&mut f, 4, &other);
    sample_report(&mut f, 5, &later(&other, 1, None));
    assert!(f.session.changed_notice().is_some());
    let queued = Instant::now();
    f.port.settings = saved.clone();
    sample_report(&mut f, 6, &later(&echo, 3, None));
    let edit = set("fan8.power", 700);
    let reply = from_client(&mut f, 7, edit.clone());
    assert_eq!(f.port.settings, saved);
    assert!(matches!(&reply[..], [Event::Failed { .. }]));
    sample_report(&mut f, 7, &later(&echo, 4, None));
    let stale = f.session.handle_from(
        7,
        edit.clone(),
        Some(&mut f.port),
        Some(queued),
        Instant::now(),
    );
    assert!(matches!(&stale.reply[..], [Event::Failed { .. }]));
    assert_eq!(from_client(&mut f, 7, edit), [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn readback_a_return_to_the_saved_pump_power_is_an_external_change() {
    return_to_a_previous_write(false);
}

#[test]
fn readback_a_return_to_the_resumed_pump_power_is_an_external_change() {
    return_to_a_previous_write(true);
}

fn changed_during_refusal(
    choice: RestartChoice,
    renamed: bool,
    fail: bool,
    lose: bool,
) -> (Fixture, Vec<Event>, Names) {
    let mut f = fixture();
    f.session.config.service.restart = choice;
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4300));
    let written = later(&before_restart(), 1, Some(f.port.settings.checksum()));
    sample_report(&mut f, 2, &written);
    f.port.refuse_names = true;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    f.port.refuse_names = false;
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4200)
        .unwrap();
    if renamed {
        f.port
            .names
            .set(NameSlot::Fan(Fan::from_number(5).unwrap()), "Other")
            .unwrap();
    }
    let names = f.port.names.clone();
    let changed = later(&written, 1, Some(f.port.settings.checksum()));
    sample_report(&mut f, 3, &changed);
    f.port.fail_writes = fail;
    f.port.lose_answers = lose;
    let events = sample_report(&mut f, 4, &later(&changed, 1, None));
    f.port.fail_writes = false;
    (f, events, names)
}

#[test]
fn readback_a_new_edit_cannot_authorise_a_save_of_external_names() {
    let (mut f, events, _) = changed_during_refusal(RestartChoice::Ask, true, false, false);
    assert!(f.session.changed_notice().is_some());
    let reply = from_client(&mut f, 7, set("fan6.power", 700));
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 3)
        .unwrap();
    assert_eq!(saves(&f), 0);
    assert!(matches!(&reply[..], [Event::Failed { .. }]));
    assert!(held_in(&events));
    let retry = reviewed(&f, Change::RetrySave);
    assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
    assert_eq!(saves(&f), 1);
}

#[test]
fn readback_a_failed_automatic_restore_keeps_the_question_and_hold() {
    let (f, events, _) = changed_during_refusal(RestartChoice::PutBack, true, true, false);
    assert_eq!(fan8_power(&f.port), 4200);
    assert!(held_in(&events));
    let log = copies::logged(&f);
    assert!(!log.contains("was put back on the OCTO"), "{log}");
    assert!(log.contains("could not be put back"), "{log}");
    assert!(notice_in(&events).flatten().is_some());
    assert!(f.session.changed_notice().is_some());
    assert_eq!(saves(&f), 0);
}

fn saved_pump() -> (Fixture, Vec<u8>) {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    assert_eq!(handle(&mut f, set("fan7.power", 3000)).reply, [Event::Done]);
    let status = later(&before_restart(), 1, Some(f.port.settings.checksum()));
    sample_report(&mut f, 2, &status);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 1);
    (f, status)
}

#[test]
fn readback_a_transient_refresh_cannot_lower_a_pump_when_status_stays_normal() {
    for odd in [false, true] {
        let (mut f, status) = saved_pump();
        let saved = f.port.settings.clone();
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 500)
            .unwrap();
        if odd {
            let transient = later(&status, 1, Some(f.port.settings.checksum()));
            sample_report(&mut f, 3, &transient);
        }
        f.session.refresh(&mut f.port).unwrap();
        f.port.settings = saved;
        let queued = Instant::now();
        sample_report(&mut f, 4, &later(&status, 2, None));
        let edit = set("fan8.power", 700);
        assert_eq!(from_client(&mut f, 7, edit), [Event::Done]);
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
        assert!(f.session.octo_changed_since(queued));
        assert!(f.session.changed_notice().is_none());
    }
}

#[test]
fn readback_a_confirmed_refresh_checks_names_and_settings_before_a_fresh_edit() {
    let (mut f, status) = saved_pump();
    f.port.looked.clear();
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 3, &later(&status, 1, None));
    assert_eq!(f.port.looked, ["read names"]);
    f.port
        .settings
        .set(Setting::PowerPreset(pump()), 2700)
        .unwrap();
    f.session.refresh(&mut f.port).unwrap();
    let queued = Instant::now();
    let edit = set("fan8.power", 700);
    assert!(matches!(
        &from_client(&mut f, 7, edit.clone())[..],
        [Event::Failed { .. }]
    ));
    f.port.refuse_names = true;
    sample_report(&mut f, 4, &later(&status, 2, None));
    assert!(matches!(
        &from_client(&mut f, 7, edit.clone())[..],
        [Event::Failed { .. }]
    ));
    f.port.refuse_names = false;
    sample_report(&mut f, 5, &later(&status, 3, None));
    assert!(f.session.changed_notice().is_some());
    let stale = f.session.handle_from(
        7,
        edit.clone(),
        Some(&mut f.port),
        Some(queued),
        Instant::now(),
    );
    assert!(matches!(&stale.reply[..], [Event::Failed { .. }]));
    assert_eq!(from_client(&mut f, 7, edit), [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 2700);
}

#[test]
fn readback_a_restart_can_change_the_pump_before_the_checksum_catches_up() {
    for refuse in [false, true] {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan7.power", 3000));
        let checksum = f.port.settings.checksum();
        sample_report(&mut f, 2, &later(&before_restart(), 1, Some(checksum)));
        f.port.refuse_names = true;
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.port.refuse_names = refuse;
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 500)
            .unwrap();
        let boot = later(&after_restart(), 1, Some(checksum));
        sample_report(&mut f, 3, &boot);
        let mut events = sample_report(&mut f, 4, &later(&boot, 1, None));
        if refuse {
            assert!(notice_in(&events).is_none());
            f.port.refuse_names = false;
            events = sample_report(&mut f, 5, &later(&boot, 2, None));
        }
        assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
        assert!(notice_in(&events).flatten().unwrap().restarted);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 3)
            .unwrap();
        assert_eq!(saves(&f), 0);
    }
}

fn check_lost_write(mut f: Fixture, events: &[Event], expected: i32) {
    f.port.lose_answers = false;
    assert_eq!(fan8_power(&f.port), expected);
    let reply = from_client(&mut f, 7, set("fan6.power", 700));
    assert_eq!(fan8_power(&f.port), expected);
    assert!(matches!(&reply[..], [Event::Failed { .. }]));
    assert!(held_in(events));
    assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 3)
        .unwrap();
    assert_eq!(saves(&f), 0);
    connect_again(&mut f);
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert_eq!(saves(&f), 0);
}

#[test]
fn readback_a_lost_automatic_profile_reply_without_a_rename_blocks_saving() {
    let (f, events, _) = changed_during_refusal(RestartChoice::PutBack, false, false, true);
    check_lost_write(f, &events, 4300);
}

#[test]
fn readback_a_lost_manual_profile_reply_without_a_rename_blocks_saving() {
    let (mut f, _, _) = changed_during_refusal(RestartChoice::Ask, false, false, false);
    assert!(f.session.changed_notice().is_some());
    f.port.lose_answers = true;
    let result = put_back(&mut f, 1);
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    check_lost_write(f, &result.broadcast, 4300);
}

#[test]
fn readback_a_lost_edit_reply_blocks_later_writes_with_or_without_both_reports() {
    for unplug in [false, true] {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 4300));
        f.port.lose_answers = true;
        f.port.unplug_after_settings = unplug;
        let result = handle(&mut f, set("fan8.power", 4200));
        assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
        if unplug {
            assert!(f.session.take_reopen());
            assert!(held_in(&result.broadcast));
            f.port.unplug_after_settings = false;
            f.port.fail_reads = false;
            f.port.fail_names = false;
            connect_again(&mut f);
        }
        check_lost_write(f, &result.broadcast, 4200);
    }
}

#[test]
fn readback_a_rejected_edit_leaves_the_prior_save_and_needs_no_extra_read() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 4300));
    f.port.looked.clear();
    let result = handle(&mut f, set("fan8.power", 10001));
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    assert!(f.port.looked.is_empty());
    assert!(!f.session.device.as_ref().unwrap().save_held);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 1);
}

fn lost_save(caught_up: bool) -> Fixture {
    let (mut f, second, reported) = intermediate_pump_setting();
    let intermediate = f.port.settings.checksum();
    f.port.settings = second;
    f.port.lose_save_reply = true;
    assert!(
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .is_err()
    );
    f.port.lose_save_reply = false;
    connect_again(&mut f);
    let status = later(&reported, 4, (!caught_up).then_some(intermediate));
    sample_report(&mut f, 6, &status);
    sample_report(&mut f, 7, &later(&status, 1, None));
    assert_eq!(f.session.changed_notice().is_some(), !caught_up);
    assert_eq!(saves(&f), 1);
    f
}

#[test]
fn readback_a_reviewed_retry_clears_a_matching_question_on_disk() {
    for caught_up in [true, false] {
        let mut f = lost_save(caught_up);
        let retry = reviewed(&f, Change::RetrySave);
        let outcome = handle(&mut f, retry);
        assert_eq!(outcome.reply, [Event::Done]);
        assert_eq!(saves(&f), 2);
        assert!(!f.session.device.as_ref().unwrap().save_held);
        assert!(f.session.changed_notice().is_none());
        if !caught_up {
            assert_eq!(notice_in(&outcome.broadcast), Some(None));
        }
        f.session.finish(Some(&mut f.port));
        let state = State::load(Some(f.session.folders.state.clone()));
        assert!(state.stored.devices[&octo().serial].notice.is_none());
    }
}

#[test]
fn readback_a_retry_requires_both_reviewed_reports_and_keeps_a_real_question() {
    for rename in [false, true] {
        let mut f = lost_save(false);
        let stale = reviewed(&f, Change::RetrySave);
        if rename {
            f.port.names.set(NameSlot::Fan(pump()), "Pump B").unwrap();
        } else {
            f.port
                .settings
                .set(Setting::PowerPreset(pump()), 2400)
                .unwrap();
        }
        assert!(matches!(
            &handle(&mut f, stale).reply[..],
            [Event::Failed { .. }]
        ));
        assert_eq!(saves(&f), 1);
        assert!(f.session.changed_notice().is_some());
        assert!(f.session.device.as_ref().unwrap().save_held);
        if !rename {
            let retry = reviewed(&f, Change::RetrySave);
            assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
            assert!(f.session.changed_notice().is_some());
        }
    }
}

#[test]
fn readback_a_clock_refusal_preserves_a_due_save_or_a_change_hold() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 4300));
    f.port.looked.clear();
    f.port.refuse_write = true;
    let result = handle(&mut f, set("fan8.power", 4200));
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    assert!(f.port.looked.is_empty());
    assert_eq!(fan8_power(&f.port), 4300);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 1);

    let (mut f, profile) = held_for_a_change_with_the_question_asked();
    f.port.refuse_write = true;
    assert!(matches!(
        &put_back(&mut f, profile).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert!(f.session.changed_notice().is_some());
    f.port.refuse_write = false;
    assert_eq!(put_back(&mut f, profile).reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 4300);
}
