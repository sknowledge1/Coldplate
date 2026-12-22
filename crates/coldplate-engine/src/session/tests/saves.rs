use super::*;
mod boundaries;
mod lifecycle;
mod readback;
mod renew;

mod interruption;

#[test]
fn the_window_sees_the_pending_save_until_the_octo_is_saved() {
    let mut f = fixture();
    let pending = |f: &mut Fixture, time| {
        sample_report(f, time, &status_report())
            .into_iter()
            .find_map(|event| match event {
                Event::Sample(sample) => Some(sample.octo_save_pending),
                _ => None,
            })
            .unwrap()
    };
    assert!(!pending(&mut f, 1));
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    assert!(pending(&mut f, 2));
    f.session.save_now(&mut f.port).unwrap();
    assert!(!pending(&mut f, 3));
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_setting_change_is_written_and_saved_once_things_are_quiet() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    assert_eq!(fan8_power(&f.port), 500);
    assert_eq!(f.port.log, ["write settings"]);

    f.session
        .tick(
            Some(&mut f.port),
            f.start + SAVE_DELAY - Duration::from_millis(1),
        )
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_pending_save_stays_with_each_octo_across_disconnects() {
    let mut f = fixture();
    let mut other = FakePort::new();
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    let later = f.start + Duration::from_secs(1);
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.disconnected();
    other.settings = f.port.settings.clone();
    other.names = f.port.names.clone();
    f.session.connected(&mut other, second.clone()).unwrap();
    f.session.save_now(&mut other).unwrap();
    assert!(other.log.is_empty(), "identical reports from another OCTO");
    f.session
        .handle(set("fan8.power", 700), Some(&mut other), later);
    f.session.disconnected();

    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    f.session.disconnected();
    f.session.connected(&mut other, second).unwrap();
    f.session
        .tick(Some(&mut other), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(other.log, ["write settings"]);
    f.session
        .tick(Some(&mut other), later + SAVE_DELAY)
        .unwrap();
    assert_eq!(other.log, ["write settings", "save"]);
}

#[test]
fn a_change_to_either_report_while_disconnected_cancels_the_pending_save() {
    for names in [false, true] {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 700));
        f.session.disconnected();
        let fan = Fan::from_number(8).unwrap();
        if names {
            f.port.names.set(NameSlot::Fan(fan), "Rear").unwrap();
        } else {
            f.port.settings.set(Setting::PowerPreset(fan), 500).unwrap();
        }
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert_eq!(f.port.log, ["write settings"], "names changed: {names}");
    }
}

#[test]
fn a_save_blocked_by_a_failed_read_before_sleep_is_sent_when_the_device_is_back() {
    let mut f = fixture();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty());
    f.session.woke();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.port.fail_reads = true;
    assert!(f.session.going_to_sleep(Some(&mut f.port)).is_err());
    f.session.disconnected();
    f.port.fail_reads = false;
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_save_stays_owed_when_the_device_comes_back_but_its_profiles_cannot_be_read() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.disconnected();
    let profile = f._dir.path().join("data/profiles/12345-00042/profile1.bin");
    fs::remove_file(&profile).unwrap();
    fs::create_dir(&profile).unwrap();
    assert!(f.session.connected(&mut f.port, octo()).is_err());
    fs::remove_dir(&profile).unwrap();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

fn held_in(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::OctoSaveHeld { held: true }))
}

#[test]
fn a_due_save_is_held_when_the_octo_holds_other_settings_than_were_written() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    let events = f
        .session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
    assert_eq!(
        f.session.device.as_ref().unwrap().settings,
        f.port.settings,
        "the window is shown what the OCTO holds"
    );
    assert!(matches!(
        &handle(&mut f, set("fan8.power", 600)).reply[..],
        [Event::Failed { .. }]
    ));
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_due_save_is_held_when_only_the_names_changed_since_the_write() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
        .unwrap();
    let events = f
        .session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
}

#[test]
fn a_stale_rename_keeps_the_names_from_the_pending_write_for_profile_recovery() {
    let mut f = fixture();
    let original = f.port.names.clone();
    handle(&mut f, set("fan8.power", 500));
    f.port.names.set(NameSlot::Flow, "Other").unwrap();
    f.session.read_again(&mut f.port).unwrap();
    let request = reviewed(
        &f,
        Change::Rename {
            changes: vec![("flow".into(), "Loop".into())],
        },
    );
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    let outcome = handle(&mut f, request);
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(held_in(&outcome.broadcast));
    let device = f.session.device.as_ref().unwrap();
    assert_eq!(
        device.held_by_change,
        Some(super::super::saves::fingerprint(original.as_report()))
    );
    assert_eq!(device.settings, f.port.settings);
    assert_eq!(device.names, f.port.names);
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_save_at_sleep_is_held_when_the_octo_holds_other_settings_than_were_written() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
}

#[test]
fn a_due_save_whose_reports_cannot_be_read_is_not_sent() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port.fail_reads = true;
    assert!(
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .is_err()
    );
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_write_whose_answer_was_lost_is_not_saved() {
    let mut f = fixture();
    assert_eq!(
        handle(&mut f, set("fan8.power", 4200)).reply,
        vec![Event::Done]
    );
    f.port.lose_answers = true;
    let result = handle(&mut f, set("fan8.power", 4300));
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    assert_eq!(fan8_power(&f.port), 4300);
    f.port.lose_answers = false;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(
        !f.port.log.iter().any(|op| op == "save"),
        "saved an unconfirmed change: {:?}",
        f.port.log
    );
}

#[test]
fn a_rename_while_a_save_is_owed_holds_it_when_the_settings_changed() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    f.port.log.clear();
    let outcome = handle(
        &mut f,
        Request::SetName {
            slot: "fan6".into(),
            name: "Rear".into(),
        },
    );
    assert!(
        !f.port.log.iter().any(|op| op == "save"),
        "saved settings the service did not write: {:?}",
        f.port.log
    );
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    assert!(held_in(&outcome.broadcast), "{:?}", outcome.broadcast);
}

#[test]
fn a_rename_while_a_save_is_owed_saves_both_when_nothing_changed() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    let outcome = handle(
        &mut f,
        Request::SetName {
            slot: "fan6".into(),
            name: "Rear".into(),
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings", "write names", "save"]);
}

#[test]
fn a_save_at_sleep_is_held_when_only_the_names_changed() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
        .unwrap();
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
}

fn held_for_a_change_with_the_question_asked() -> (Fixture, u8) {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    f.port.settings = first.clone();
    let report = later(&before_restart(), 2, Some(first.checksum()));
    sample_report(&mut f, 3, &report);
    let events = sample_report(&mut f, 3, &later(&report, 1, None));
    let notice = notice_in(&events).flatten().expect("the user is asked");
    let events = f
        .session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(held_in(&events), "{events:?}");
    f.port.log.clear();
    (f, notice.profile)
}

#[test]
fn a_save_held_for_a_change_lets_the_profile_be_put_back() {
    let (mut f, profile) = held_for_a_change_with_the_question_asked();
    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile,
            alarm_now: false,
            put_back: None,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 4300);
    assert!(
        outcome
            .broadcast
            .iter()
            .any(|event| matches!(event, Event::OctoSaveHeld { held: false })),
        "{:?}",
        outcome.broadcast
    );
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_save_held_for_a_change_stays_held_when_the_settings_are_kept() {
    let (mut f, _) = held_for_a_change_with_the_question_asked();
    let outcome = handle(&mut f, Request::KeepDeviceSettings { shown: None });
    assert_eq!(outcome.reply, [Event::Done]);
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

fn put_back(f: &mut Fixture, profile: u8) -> Outcome {
    handle(
        f,
        Request::SwitchProfile {
            profile,
            alarm_now: false,
            put_back: None,
        },
    )
}

fn saves(f: &Fixture) -> usize {
    f.port.log.iter().filter(|op| *op == "save").count()
}

#[test]
fn a_save_held_after_a_failed_transfer_still_refuses_the_put_back() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    f.port.lose_names_reply = true;
    let rename = Request::SetName {
        slot: "fan6".into(),
        name: "Rear".into(),
    };
    let outcome = handle(&mut f, rename);
    f.port.lose_names_reply = false;
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    f.port.settings = first.clone();
    let report = later(&before_restart(), 2, Some(first.checksum()));
    sample_report(&mut f, 3, &report);
    let events = sample_report(&mut f, 3, &later(&report, 1, None));
    let profile = notice_in(&events)
        .flatten()
        .expect("the user is asked")
        .profile;
    f.port.log.clear();
    let outcome = put_back(&mut f, profile);
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn a_put_back_whose_write_fails_after_passing_a_change_hold_is_held_as_a_failed_transfer() {
    let (mut f, profile) = held_for_a_change_with_the_question_asked();
    f.port.fail_writes = true;
    let outcome = put_back(&mut f, profile);
    f.port.fail_writes = false;
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    let device = f.session.device.as_ref().unwrap();
    assert!(device.save_held && device.held_by_change.is_none());
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 0, "{:?}", f.port.log);
    assert!(matches!(
        &put_back(&mut f, profile).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn a_put_back_whose_answer_is_lost_after_passing_a_change_hold_is_not_written_again() {
    let (mut f, profile) = held_for_a_change_with_the_question_asked();
    f.port.lose_answers = true;
    let outcome = put_back(&mut f, profile);
    f.port.lose_answers = false;
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    let device = f.session.device.as_ref().unwrap();
    assert!(device.save_held && device.held_by_change.is_none());
    assert_eq!(device.settings, f.port.settings);
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert!(matches!(
        &put_back(&mut f, profile).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

fn held_with_names_another_program_wrote() -> (Fixture, u8) {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    f.port.settings = first.clone();
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(5).unwrap()), "Other")
        .unwrap();
    let report = later(&before_restart(), 2, Some(first.checksum()));
    sample_report(&mut f, 3, &report);
    let events = sample_report(&mut f, 3, &later(&report, 1, None));
    let profile = notice_in(&events)
        .flatten()
        .expect("the user is asked")
        .profile;
    assert!(held_in(&events), "{events:?}");
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert_eq!(saves(&f), 0);
    f.port.log.clear();
    (f, profile)
}

#[test]
fn a_put_back_past_a_change_hold_is_not_saved_with_names_another_program_wrote() {
    let (mut f, profile) = held_with_names_another_program_wrote();
    let outcome = put_back(&mut f, profile);
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 4300);
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert!(
        !outcome
            .broadcast
            .iter()
            .any(|event| matches!(event, Event::OctoSaveHeld { held: false }))
    );
    assert!(
        super::copies::logged(&f).contains("another program changed the OCTO's names"),
        "{}",
        super::copies::logged(&f)
    );
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_rename_whose_save_is_held_says_the_names_were_written() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    let rename = Request::SetName {
        slot: "fan6".into(),
        name: "Rear".into(),
    };
    let outcome = handle(&mut f, rename);
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("names were written")),
        "{:?}",
        outcome.reply
    );
}

#[test]
fn a_clock_refusal_leaves_the_save_owed_and_checks_both_reports_again() {
    for sleep in [false, true] {
        for refused in 0..3 {
            let mut f = fixture();
            handle(&mut f, set("fan8.power", 500));
            f.port.refuse_reads = refused == 0;
            f.port.refuse_names = refused == 1;
            f.port.refuse_save = refused == 2;
            let due = f.start + SAVE_DELAY;
            if sleep {
                f.session.going_to_sleep(Some(&mut f.port)).unwrap();
                f.session.woke();
            } else {
                f.session.tick(Some(&mut f.port), due).unwrap();
            }
            f.session.tick(Some(&mut f.port), due + SAVE_DELAY).unwrap();
            assert!(f.session.device.as_ref().unwrap().save_at.is_some());
            assert_eq!(f.port.log, ["write settings"]);
            f.port.refuse_reads = false;
            f.port.refuse_names = false;
            f.port.refuse_save = false;
            f.port.looked.clear();
            f.session
                .tick(
                    Some(&mut f.port),
                    due + SAVE_DELAY + Duration::from_millis(50),
                )
                .unwrap();
            assert!(f.port.looked.is_empty());
            assert_eq!(saves(&f), 0);
            f.session
                .tick(Some(&mut f.port), due + SAVE_DELAY * 2)
                .unwrap();
            f.session
                .tick(Some(&mut f.port), due + SAVE_DELAY * 3)
                .unwrap();
            assert_eq!(f.port.looked, ["read names"]);
            assert_eq!(f.port.log, ["write settings", "save"]);
        }
    }
}

#[test]
fn a_clock_refusal_before_sleep_cannot_save_a_later_change() {
    for names in [false, true] {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 500));
        f.port.refuse_save = true;
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        f.session.woke();
        f.port.refuse_save = false;
        let fan = Fan::from_number(8).unwrap();
        if names {
            f.port.names.set(NameSlot::Fan(fan), "Rear").unwrap();
        } else {
            f.port.settings.set(Setting::PowerPreset(fan), 700).unwrap();
        }
        let events = f
            .session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert!(held_in(&events));
        assert_eq!(f.port.log, ["write settings"]);
    }
}

#[test]
fn a_failed_transfer_or_a_refusal_at_stop_still_reports_the_failure() {
    for sleep in [false, true] {
        for read in [false, true] {
            let mut f = fixture();
            handle(&mut f, set("fan8.power", 500));
            f.port.fail_reads = read;
            f.port.fail_saves = !read;
            let result = if sleep {
                f.session.going_to_sleep(Some(&mut f.port))
            } else {
                f.session.tick(Some(&mut f.port), f.start + SAVE_DELAY)
            };
            assert!(!result.unwrap_err().sent_nothing());
            assert_eq!(saves(&f), 0);
        }
    }
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port.refuse_save = true;
    assert!(f.session.save_now(&mut f.port).unwrap_err().sent_nothing());
}

#[test]
fn an_unconfirmed_save_is_not_sent_again_when_the_device_returns() {
    for sleep in [false, true] {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 500));
        f.port.lose_save_reply = true;
        let due = f.start + SAVE_DELAY;
        let result = if sleep {
            f.session.going_to_sleep(Some(&mut f.port))
        } else {
            f.session.tick(Some(&mut f.port), due)
        };
        assert!(!result.unwrap_err().sent_nothing());
        assert_eq!(saves(&f), 1);
        f.session.disconnected();
        if sleep {
            f.session.woke();
        }
        f.port.lose_save_reply = false;
        let events = f.session.connected(&mut f.port, octo()).unwrap();
        f.session.tick(Some(&mut f.port), due + SAVE_DELAY).unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(saves(&f), 1);
        assert!(held_in(&events));
        let retry = reviewed(&f, Change::RetrySave);
        assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
        assert_eq!(saves(&f), 2);
    }
}

#[test]
fn a_refused_save_read_cannot_leave_old_settings_writable() {
    for (sleep, names) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut f = fixture();
        sample_report(&mut f, 1, &status_report());
        handle(&mut f, set("fan8.power", 500));
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 3000)
            .unwrap();
        f.port.refuse_reads = !names;
        f.port.refuse_names = names;
        let due = f.start + SAVE_DELAY;
        if sleep {
            f.session.going_to_sleep(Some(&mut f.port)).unwrap();
            f.session.woke();
        } else {
            f.session.tick(Some(&mut f.port), due).unwrap();
        }
        f.port.refuse_names = false;
        f.port.refuse_reads = false;
        sample_report(&mut f, 2, &status_report());
        let queued = Instant::now();
        let reply = from_client(&mut f, 7, set("fan8.power", 700));
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
        assert!(matches!(&reply[..], [Event::Failed { .. }]));
        assert!(!f.session.ready_for_profile());
        let events = f.session.tick(Some(&mut f.port), due + SAVE_DELAY).unwrap();
        assert!(held_in(&events));
        let outcome = f.session.handle_from(
            7,
            set("fan8.power", 700),
            Some(&mut f.port),
            Some(queued),
            Instant::now(),
        );
        assert!(
            matches!(&outcome.reply[..], [Event::Failed {message}] if message.contains("current settings and names"))
        );
        assert_eq!(f.port.log, ["write settings"]);
    }
}

fn intermediate_pump_setting() -> (Fixture, Settings, Vec<u8>) {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan7.power", 500));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan7.power", 3000));
    let second = f.port.settings.clone();
    let reported = later(&before_restart(), 1, Some(second.checksum()));
    sample_report(&mut f, 2, &reported);
    f.port.settings = first.clone();
    let changed = later(&reported, 1, Some(first.checksum()));
    sample_report(&mut f, 3, &changed);
    sample_report(&mut f, 4, &later(&changed, 1, None));
    assert_eq!(f.session.device.as_ref().unwrap().settings, first);
    assert!(f.session.changed_notice().is_some());
    (f, second, reported)
}

#[test]
fn readback_sleep_persists_only_unresolved_profile_questions() {
    for (mismatch, failed) in [(true, false), (false, true), (false, false)] {
        let (mut f, second, _) = intermediate_pump_setting();
        if !mismatch {
            f.port.settings = second;
        }
        f.port.fail_saves = failed;
        let result = f.session.going_to_sleep(Some(&mut f.port));
        assert_eq!(result.is_err(), failed);
        let expected = mismatch || failed;
        assert_eq!(f.session.changed_notice().is_some(), expected);
        let mut loaded = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        loaded.connected(&mut f.port, octo()).unwrap();
        assert_eq!(loaded.changed_notice().is_some(), expected);
    }
}

#[test]
fn a_save_retry_cannot_leave_an_intermediate_pump_setting_for_the_next_edit() {
    for (refused, changed_profile) in [(true, false), (false, false), (true, true)] {
        let (mut f, second, reported) = intermediate_pump_setting();
        if refused {
            f.port.refuse_names = true;
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY)
                .unwrap();
            f.port.refuse_names = false;
        }
        if changed_profile {
            let mut different = second.clone();
            different.set(Setting::PowerPreset(pump()), 2700).unwrap();
            f.session
                .device
                .as_ref()
                .unwrap()
                .profiles
                .save(1, different.as_report())
                .unwrap();
        }
        f.port.settings = second.clone();
        let queued = Instant::now();
        let events = f
            .session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert!(events.iter().any(|event| matches!(event, Event::Settings { report } if *report == hex::encode(second.as_report()))));
        assert_eq!(f.session.device.as_ref().unwrap().settings, second);
        if changed_profile {
            assert!(f.session.changed_notice().is_some());
            assert!(!f.session.ready_for_profile());
            continue;
        }
        assert_eq!(notice_in(&events), Some(None));
        assert!(f.session.changed_notice().is_none());
        assert!(f.session.ready_for_profile());
        assert!(f.session.octo_changed_since(queued));
        sample_report(&mut f, 6, &later(&reported, 4, None));
        let reply = from_client(&mut f, 8, set("fan8.power", 700));
        assert_eq!(reply, [Event::Done]);
        assert_eq!(fan8_power(&f.port), 700);
        assert_eq!(
            f.port.settings.get(Setting::PowerPreset(pump())),
            3000,
            "refusal {refused}, log {:?}, reply {reply:?}",
            f.port.log
        );
    }
}

fn with_uptime(f: &Fixture, uptime: u32) -> Status {
    let mut status = Status::parse(&status_report()).unwrap();
    status.uptime_deciseconds = uptime;
    status.settings_checksum = f.port.settings.checksum();
    status
}

#[test]
fn a_single_low_uptime_during_save_readback_does_not_cancel_the_save() {
    let mut f = fixture();
    assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
    for (time, uptime) in [100, 110, 80, 120].into_iter().enumerate() {
        let report = with_uptime(&f, uptime).to_report();
        if uptime == 80 {
            f.port.refuse_names = true;
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY)
                .unwrap();
            f.port.refuse_names = false;
        }
        sample_report(&mut f, time as u64 + 1, &report);
    }
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn only_a_confirmed_restart_discards_the_save_before_reconnection() {
    for (confirmed, failed, unplugged) in [
        (false, false, true),
        (true, false, true),
        (true, false, false),
        (true, true, true),
        (true, true, false),
    ] {
        let mut f = fixture();
        assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
        for (time, uptime) in [100, 110, 80].into_iter().enumerate() {
            let report = with_uptime(&f, uptime).to_report();
            sample_report(&mut f, time as u64 + 1, &report);
        }
        if confirmed {
            f.port.refuse_names = true;
            let report = with_uptime(&f, 90).to_report();
            sample_report(&mut f, 4, &report);
            f.port.refuse_names = false;
            if failed {
                f.port.fail_reads = true;
                let report = with_uptime(&f, 100).to_report();
                assert!(
                    f.session
                        .sample(5, Some(&report), vec![], Some(&mut f.port))
                        .is_err()
                );
                f.port.fail_reads = false;
            }
        }
        let info = f.session.device.as_ref().unwrap().info.clone();
        if unplugged {
            f.session.disconnected();
        }
        f.session.connected(&mut f.port, info).unwrap();
        let report = with_uptime(&f, 100).to_report();
        sample_report(&mut f, 6, &report);
        f.port.log.clear();
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(
            f.port.log.contains(&"save".to_string()),
            !confirmed,
            "confirmed {confirmed}, failed {failed}, unplugged {unplugged}"
        );
    }
}

#[test]
fn readback_boundary_only_a_confirmed_restart_clears_the_hold_across_reconnect() {
    for confirmed in [false, true] {
        let mut f = fixture();
        assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
        f.port.lose_save_reply = true;
        assert!(
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY)
                .is_err()
        );
        f.port.lose_save_reply = false;
        assert!(f.session.device.as_ref().unwrap().save_held);
        for (time, uptime) in [100, 110, 80].into_iter().enumerate() {
            let report = with_uptime(&f, uptime).to_report();
            sample_report(&mut f, time as u64 + 1, &report);
        }
        if confirmed {
            f.port.refuse_names = true;
            let report = with_uptime(&f, 90).to_report();
            sample_report(&mut f, 4, &report);
            assert!(f.session.listening.reports.is_some());
            f.port.refuse_names = false;
        }
        connect_again(&mut f);
        let report = with_uptime(&f, 100).to_report();
        sample_report(&mut f, 5, &report);
        let device = f.session.device.as_ref().unwrap();
        assert_eq!(device.save_held, !confirmed, "confirmed {confirmed}");
        assert_eq!(
            f.session.held_saves.contains(&device.info.serial),
            !confirmed
        );
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert_eq!(saves(&f), 1);
    }
}
