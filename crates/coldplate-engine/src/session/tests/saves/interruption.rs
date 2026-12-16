use super::*;

fn restart(f: &mut Fixture) {
    f.session = Session::new(
        f.session.config.clone(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer::default()),
    );
}

#[test]
fn an_interrupted_save_waits_for_review_after_each_service_start() {
    let mut f = fixture();
    assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
    for _ in 0..2 {
        restart(&mut f);
        let events = f.session.connected(&mut f.port, octo()).unwrap();
        assert!(held_in(&events));
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log, ["write settings"]);
    }
    let retry = reviewed(&f, Change::RetrySave);
    assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
    restart(&mut f);
    assert!(!held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn only_the_interrupted_octo_waits_even_if_another_has_identical_reports() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.session.disconnected();
    restart(&mut f);
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    let mut other = FakePort::new();
    other.settings = f.port.settings.clone();
    other.names = f.port.names.clone();
    assert!(!held_in(&f.session.connected(&mut other, second).unwrap()));
    f.session.save_now(&mut other).unwrap();
    assert!(other.log.is_empty());
    f.session.disconnected();
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    let mut retry = reviewed(&f, Change::RetrySave);
    if let Request::ApplyOcto { review, .. } = &mut retry {
        review.device.firmware += 1;
    }
    assert!(matches!(
        &handle(&mut f, retry).reply[..],
        [Event::Failed { .. }]
    ));
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn retry_after_service_loss_checks_both_reports_again_and_saves_only_what_was_reviewed() {
    for names in [false, true] {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 500));
        restart(&mut f);
        f.port.fail_reads = true;
        assert!(f.session.connected(&mut f.port, octo()).is_err());
        f.port.fail_reads = false;
        restart(&mut f);
        assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
        let stale = reviewed(&f, Change::RetrySave);
        if names {
            f.port.names.set(NameSlot::Flow, "External").unwrap();
        } else {
            f.port.settings = FakePort::new().settings;
        }
        let result = handle(&mut f, stale);
        assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
        assert!(held_in(&result.broadcast));
        let current = (f.port.settings.clone(), f.port.names.clone());
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log, ["write settings"]);
        let retry = reviewed(&f, Change::RetrySave);
        assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
        assert_eq!(f.port.log, ["write settings", "save"]);
        assert_eq!((f.port.settings, f.port.names), current);
    }
}

#[test]
fn an_unconfirmed_import_survives_a_failed_retry_and_a_second_service_loss() {
    let mut f = fixture();
    let (settings, names) = backup(&f);
    let request = import(&f, &settings, Some(&names));
    f.port.lose_names_reply = true;
    assert!(held_in(&handle(&mut f, request).broadcast));
    f.port.lose_names_reply = false;
    for failed in [true, false] {
        restart(&mut f);
        assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
        assert_eq!(f.port.log, ["write settings", "write names"]);
        let retry = reviewed(&f, Change::RetrySave);
        f.port.fail_saves = failed;
        let outcome = handle(&mut f, retry);
        assert_eq!(held_in(&outcome.broadcast), failed);
    }
    assert_eq!(f.port.log, ["write settings", "write names", "save"]);
}

#[test]
fn a_confirmed_device_restart_ends_recovery_without_replaying_a_profile() {
    let mut f = fixture();
    let original = f.port.settings.clone();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.session.keep_state();
    switch_to(&mut f, 2);
    restart(&mut f);
    f.port.settings = original.clone();
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    sample_report(&mut f, 3, &after_restart());
    let retry = reviewed(&f, Change::RetrySave);
    assert!(matches!(
        &handle(&mut f, retry).reply[..],
        [Event::Failed { .. }]
    ));
    sample_report(&mut f, 4, &later(&after_restart(), 1, None));
    assert!(!f.session.device.as_ref().unwrap().save_held);
    restart(&mut f);
    assert!(!held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings, original);
}

#[test]
fn temporary_alarm_changes_do_not_ask_for_a_save_after_restart() {
    let mut f = fan8_alarm_raised_earlier();
    let now = f.start;
    assert_eq!(forget_fan8(&mut f, false, now).reply, [Event::Done]);
    restart(&mut f);
    assert!(!held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(alarm_flags(&f.port), [0, 0x80]);
    assert_eq!(f.port.log, ["write settings", "write settings"]);
}

#[test]
fn a_rename_without_pending_settings_also_survives_an_interruption() {
    let mut f = fixture();
    f.port.lose_names_reply = true;
    let request = Request::SetName {
        slot: "fan6".into(),
        name: "Rear".into(),
    };
    assert!(held_in(&handle(&mut f, request).broadcast));
    restart(&mut f);
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    assert_eq!(f.port.log, ["write names"]);
}

#[test]
fn saving_reviewed_reports_after_recovery_drops_a_waiting_startup_profile() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    restart(&mut f);
    f.session.sample(1, None, vec![None; 4], None).unwrap();
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    sample_report(&mut f, 2, &status_report());
    assert!(!f.session.pending_profiles.is_empty());
    let retry = reviewed(&f, Change::RetrySave);
    assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
    sample_report(&mut f, 3, &status_report());
    assert_eq!(f.port.log, ["write settings", "save"]);
    assert!(f.session.pending_profiles.is_empty());
}

#[test]
fn an_unusable_pending_file_blocks_changes_before_the_first_transfer() {
    let mut f = fixture();
    let key = hex::encode(octo().serial.as_bytes());
    let path = f
        .session
        .folders
        .state
        .with_file_name(format!("octo-{key}.pending"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"unrelated").unwrap();
    let (settings, names) = backup(&f);
    let apply = import(&f, &settings, Some(&names));
    for request in [
        set("fan8.power", 500),
        Request::SetName {
            slot: "fan6".into(),
            name: "Rear".into(),
        },
        apply,
    ] {
        assert!(matches!(
            &handle(&mut f, request).reply[..],
            [Event::Failed { .. }]
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"unrelated");
    }
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.port.log.is_empty());
}

#[test]
fn an_edit_after_a_restart_survives_loss_of_the_service_before_its_next_state_save() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.session.keep_state();
    sample_report(&mut f, 3, &after_restart());
    sample_report(&mut f, 4, &later(&after_restart(), 1, None));
    assert!(f.session.take_reopen());
    connect_again(&mut f);
    sample_report(&mut f, 5, &later(&after_restart(), 2, None));
    assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
    restart(&mut f);
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    for seconds in 3..=5 {
        let live = later(&after_restart(), seconds, Some(f.port.settings.checksum()));
        sample_report(&mut f, u64::from(seconds) + 3, &live);
    }
    assert!(f.session.device.as_ref().unwrap().save_held);
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn the_saved_question_still_allows_put_back_but_a_lost_reply_never_repeats_it() {
    for lose in [false, true] {
        let (mut f, profile) = held_for_a_change_with_the_question_asked();
        restart(&mut f);
        assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
        f.port.lose_answers = lose;
        let outcome = put_back(&mut f, profile);
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(fan8_power(&f.port), 4300);
        if lose {
            assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
            restart(&mut f);
            assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
            assert!(matches!(
                &put_back(&mut f, profile).reply[..],
                [Event::Failed { .. }]
            ));
            assert_eq!(f.port.log, ["write settings"]);
        } else {
            assert_eq!(outcome.reply, [Event::Done]);
            f.session.save_now(&mut f.port).unwrap();
            assert_eq!(f.port.log, ["write settings", "save"]);
        }
    }
}

#[test]
fn put_back_after_service_loss_keeps_an_external_rename_unsaved() {
    let (mut f, profile) = held_for_a_change_with_the_question_asked();
    restart(&mut f);
    f.port.names.set(NameSlot::Flow, "External").unwrap();
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    assert_eq!(put_back(&mut f, profile).reply, [Event::Done]);
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_retry_cannot_be_overtaken_by_the_first_startup_action() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    restart(&mut f);
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    let early = reviewed(&f, Change::RetrySave);
    assert!(matches!(
        &handle(&mut f, early).reply[..],
        [Event::Failed { .. }]
    ));
    sample_report(&mut f, 1, &status_report());
    let retry = reviewed(&f, Change::RetrySave);
    assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
    sample_report(&mut f, 2, &status_report());
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_parked_save_cannot_resume_under_different_firmware() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.session.disconnected();
    let mut changed = octo();
    changed.firmware += 1;
    let events = f.session.connected(&mut f.port, changed).unwrap();
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events));
}

#[test]
fn a_question_that_arrives_after_reconnect_still_allows_put_back() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    f.port.settings = first.clone();
    let report = later(&before_restart(), 2, Some(first.checksum()));
    f.session.save_now(&mut f.port).unwrap();
    restart(&mut f);
    assert!(held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    f.port.log.clear();
    sample_report(&mut f, 3, &report);
    let events = sample_report(&mut f, 3, &later(&report, 1, None));
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert!(f.port.log.is_empty());
    assert_eq!(put_back(&mut f, notice.profile).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(fan8_power(&f.port), 4300);
}

#[test]
fn an_edit_refused_between_restart_reports_sends_nothing_across_a_service_loss() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.session.keep_state();
    sample_report(&mut f, 3, &after_restart());
    let outcome = handle(&mut f, set("fan8.power", 500));
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(f.port.log.is_empty());
    restart(&mut f);
    assert!(!held_in(&f.session.connected(&mut f.port, octo()).unwrap()));
    for seconds in 3..=5 {
        let live = later(&after_restart(), seconds, Some(f.port.settings.checksum()));
        sample_report(&mut f, u64::from(seconds) + 3, &live);
    }
    assert!(!f.session.device.as_ref().unwrap().save_held);
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.port.log.is_empty());
}
