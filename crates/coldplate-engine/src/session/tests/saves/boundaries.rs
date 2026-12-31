use super::*;

fn temporary_alarm() -> Fixture {
    let mut f = fan8_alarm_raised_earlier();
    handle(&mut f, set("fan8.power", 4300));
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.refuse_names = true;
    f.session.refresh(&mut f.port).unwrap();
    assert!(f.session.listening.pending());
    f.port.refuse_names = false;
    f.port.log.clear();
    f
}

#[test]
fn boundary_an_interrupted_refresh_cannot_skip_alarm_restoration_at_stop_or_sleep() {
    for sleep in [false, true] {
        let mut f = temporary_alarm();
        if sleep {
            f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        } else {
            f.session.finish(Some(&mut f.port));
        }
        assert_eq!(alarm_flags(&f.port), [0, 0x80]);
        assert!(!f.session.alarms_pending());
        assert_eq!(f.port.log, ["write settings", "save"]);
    }
}

#[test]
fn boundary_an_unverified_alarm_still_needs_recovery_on_shutdown() {
    for refuse in [false, true] {
        let mut f = temporary_alarm();
        if refuse {
            f.port.refuse_names = true;
        } else {
            f.port
                .settings
                .set(Setting::PowerPreset(pump()), 500)
                .unwrap();
        }
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert!(f.port.log.is_empty());
        assert!(f.session.alarm_recovery().is_some());
        assert_eq!(alarm_flags(&f.port), [0, 0]);
    }
}

fn old_checksum(hard: bool, confirm: bool) -> (Fixture, Status) {
    let mut f = fixture();
    handle(&mut f, set("fan7.power", 3000));
    f.session.save_now(&mut f.port).unwrap();
    let mut status = with_uptime(&f, 100);
    for (index, uptime) in [100, 110, 80].into_iter().enumerate() {
        if uptime == 80 {
            f.port
                .settings
                .set(Setting::PowerPreset(pump()), 500)
                .unwrap();
        }
        status.uptime_deciseconds = uptime;
        sample_report(&mut f, index as u64 + 1, &status.to_report());
    }
    if confirm {
        status.uptime_deciseconds = 90;
        f.port.refuse_names = !hard;
        f.port.corrupt_names = hard;
        let result = f.session.sample(
            4,
            Some(&status.to_report()),
            vec![Some(4000); 4],
            Some(&mut f.port),
        );
        assert_eq!(result.is_err(), hard);
        f.port.refuse_names = false;
        f.port.corrupt_names = false;
    }
    f.session.disconnected();
    status.uptime_deciseconds = 120;
    (f, status)
}

fn after_gap(hard: bool, confirm: bool) {
    let (mut f, mut status) = old_checksum(hard, confirm);
    let mut other = FakePort::new();
    f.session
        .connected(
            &mut other,
            DeviceInfo {
                serial: "12345-00099".into(),
                ..octo()
            },
        )
        .unwrap();
    f.session
        .sample(
            5,
            Some(&status.to_report()),
            vec![Some(4000); 4],
            Some(&mut other),
        )
        .unwrap();
    assert!(f.session.changed_notice().is_none());
    assert!(other.log.is_empty());
    connect_again(&mut f);
    f.port.refuse_names = true;
    let waiting = sample_report(&mut f, 6, &status.to_report());
    assert!(notice_in(&waiting).is_none());
    f.port.refuse_names = false;
    status.uptime_deciseconds += 10;
    let events = sample_report(&mut f, 7, &status.to_report());
    assert_eq!(
        notice_in(&events)
            .flatten()
            .is_some_and(|notice| notice.restarted),
        confirm
    );
    assert_eq!(f.session.changed_notice().is_some(), confirm);
    assert_eq!(saves(&f), 1);
    if confirm {
        let result = handle(&mut f, Request::KeepDeviceSettings { shown: None });
        assert_eq!(result.reply, [Event::Done]);
        connect_again(&mut f);
        status.uptime_deciseconds += 10;
        sample_report(&mut f, 8, &status.to_report());
        assert!(f.session.changed_notice().is_none());
    }
}

#[test]
fn boundary_confirmed_restart_survives_a_refusal_and_a_late_checksum() {
    after_gap(false, false);
    after_gap(false, true);
}

#[test]
fn boundary_confirmed_restart_survives_a_hard_read_failure() {
    after_gap(true, true);
}

#[test]
fn boundary_a_new_state_cannot_inherit_an_unfinished_restart() {
    let (mut f, status) = old_checksum(false, true);
    f.session.state.stored.devices.clear();
    connect_again(&mut f);
    sample_report(&mut f, 5, &status.to_report());
    assert!(f.session.changed_notice().is_none());
    assert!(!f.session.listening.pending());
}

fn save_profile(f: &mut Fixture, queued: Instant) -> bool {
    f.session
        .handle_from(
            7,
            Request::SaveProfile { profile: 1 },
            Some(&mut f.port),
            Some(queued),
            Instant::now(),
        )
        .reply
        == [Event::Done]
}

#[test]
fn boundary_a_first_due_mismatch_invalidates_the_queued_profile_save() {
    for names in [false, true] {
        let mut f = fixture();
        let profiles = &f.session.device.as_ref().unwrap().profiles;
        let old = profiles.load(1).unwrap();
        handle(&mut f, set("fan7.power", 3000));
        let queued = Instant::now();
        if names {
            f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        } else {
            f.port
                .settings
                .set(Setting::PowerPreset(pump()), 500)
                .unwrap();
        }
        let events = f
            .session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert!(held_in(&events));
        assert!(!save_profile(&mut f, queued));
        let device = f.session.device.as_ref().unwrap();
        assert_eq!(device.profiles.load(1).unwrap(), old);
        assert!(save_profile(&mut f, Instant::now()));
    }
}

#[test]
fn boundary_only_a_changed_refresh_invalidates_a_queued_profile_save() {
    for changed in [false, true] {
        let mut f = fixture();
        let queued = Instant::now();
        if changed {
            f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        }
        f.session.refresh(&mut f.port).unwrap();
        assert_eq!(save_profile(&mut f, queued), !changed);
        assert!(save_profile(&mut f, Instant::now()));
    }
}

#[test]
fn boundary_a_change_hold_can_only_be_restored_on_an_identical_reconnect() {
    for change in 0..4 {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan7.power", 3000));
        let old = later(&before_restart(), 1, Some(f.port.settings.checksum()));
        sample_report(&mut f, 2, &old);
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 500)
            .unwrap();
        f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        let changed = later(&old, 1, Some(f.port.settings.checksum()));
        sample_report(&mut f, 3, &changed);
        sample_report(&mut f, 4, &later(&changed, 1, None));
        assert!(f.session.changed_notice().is_some());
        assert!(f.session.device.as_ref().unwrap().held_by_change.is_some());
        if change == 3 {
            let retry = reviewed(&f, Change::RetrySave);
            f.port.lose_save_reply = true;
            assert_ne!(handle(&mut f, retry).reply, [Event::Done]);
            f.port.lose_save_reply = false;
            assert!(f.session.device.as_ref().unwrap().held_by_change.is_none());
        }
        f.session.disconnected();
        let mut other = FakePort::new();
        other.settings = f.port.settings.clone();
        other.names = f.port.names.clone();
        f.session
            .connected(
                &mut other,
                DeviceInfo {
                    serial: "12345-00099".into(),
                    ..octo()
                },
            )
            .unwrap();
        assert!(!f.session.device.as_ref().unwrap().save_held);
        assert!(f.session.device.as_ref().unwrap().held_by_change.is_none());
        if change == 1 {
            f.port
                .settings
                .set(Setting::PowerPreset(pump()), 700)
                .unwrap();
        }
        if change == 2 {
            f.port.names.set(NameSlot::Fan(pump()), "Updated").unwrap();
        }
        connect_again(&mut f);
        f.port.log.clear();
        let outcome = put_back(&mut f, 1);
        assert_eq!(outcome.reply == [Event::Done], change == 0);
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(saves(&f), 0);
        assert!(f.session.device.as_ref().unwrap().save_held);
        if change == 0 {
            assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
            assert_eq!(f.port.log, ["write settings"]);
            let retry = reviewed(&f, Change::RetrySave);
            assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
            assert_eq!(saves(&f), 1);
        } else {
            assert!(f.port.log.is_empty());
        }
    }
}
