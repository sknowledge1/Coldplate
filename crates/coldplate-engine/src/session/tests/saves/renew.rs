use super::*;

fn changed_again(variant: u8, queued: bool) {
    let (mut f, profile) = held_for_a_change_with_the_question_asked();
    let shown = coldplate_ipc::ShownNotice {
        serial: octo().serial,
        notice: f.session.changed_notice().unwrap().clone(),
    };
    let request = Request::SwitchProfile {
        profile,
        alarm_now: false,
        put_back: Some(shown),
    };
    let stamp = Instant::now();
    let old = reviewed(&f, Change::RetrySave);
    match variant {
        0 => f.port.settings.set(Setting::ActiveProfile, 2).unwrap(),
        1 => f
            .port
            .settings
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4100)
            .unwrap(),
        _ => f.port.names.set(NameSlot::Fan(pump()), "Updated").unwrap(),
    }
    let settings = f.port.settings.clone();
    let names = f.port.names.clone();
    if queued {
        f.session.refresh(&mut f.port).unwrap();
        let status = later(&before_restart(), 5, Some(f.port.settings.checksum()));
        sample_report(&mut f, 5, &status);
        sample_report(&mut f, 6, &later(&status, 1, None));
        let stale = f.session.handle_from(
            7,
            request.clone(),
            Some(&mut f.port),
            Some(stamp),
            Instant::now(),
        );
        assert_ne!(stale.reply, [Event::Done]);
    }
    for _ in 0..2 {
        assert_ne!(handle(&mut f, request.clone()).reply, [Event::Done]);
        assert_ne!(from_client(&mut f, 7, request.clone()), [Event::Done]);
        assert_ne!(put_back(&mut f, profile).reply, [Event::Done]);
    }
    assert_ne!(handle(&mut f, old).reply, [Event::Done]);
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.settings, settings);
    assert_eq!(f.port.names, names);
    assert!(f.port.log.is_empty());
    assert!(f.session.device.as_ref().unwrap().save_held);
    let retry = reviewed(&f, Change::RetrySave);
    assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn renew_an_old_profile_answer_cannot_be_repeated_after_a_second_change() {
    for variant in 0..3 {
        changed_again(variant, false);
    }
}

#[test]
fn renew_a_passive_read_cannot_transfer_a_change_hold_to_another_pair() {
    for variant in 0..3 {
        changed_again(variant, true);
    }
}

#[test]
fn renew_a_suspect_start_at_sleep_or_stop_cannot_hide_a_disabled_alarm() {
    for sleeping in [false, true] {
        for parked in [false, true] {
            let mut f = fan8_alarm_raised_earlier();
            let mut report = Status::parse(&status_with_alarms(0, FAN8_ALARM)).unwrap();
            for (index, uptime) in [100, 110].into_iter().enumerate() {
                report.uptime_deciseconds = uptime;
                sample_report(&mut f, index as u64 + 2, &report.to_report());
            }
            if parked {
                assert_eq!(handle(&mut f, set("fan8.power", 4300)).reply, [Event::Done]);
            }
            let start = f.start;
            assert_eq!(forget_fan8(&mut f, false, start).reply, [Event::Done]);
            report.uptime_deciseconds = 80;
            sample_report(&mut f, 4, &report.to_report());
            assert!(!f.session.restart_pending.unwrap().settled());
            assert_eq!(alarm_flags(&f.port), [0, 0]);
            f.port.log.clear();
            if sleeping {
                let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
                assert!(
                    events
                        .iter()
                        .any(|event| matches!(event, Event::AlarmRecovery { recovery: Some(_) }))
                );
            } else {
                f.session.finish(Some(&mut f.port));
            }
            assert!(f.port.log.is_empty());
            let recovery = f.session.alarm_recovery().expect("visible recovery");
            let state = fs::read(&f.session.folders.state).unwrap();
            let stored: coldplate_ipc::state::Stored = serde_json::from_slice(&state).unwrap();
            assert!(stored.alarms_off[&octo().serial].failed);
            if sleeping {
                f.session.woke();
            }
            report.uptime_deciseconds = 120;
            sample_report(&mut f, 5, &report.to_report());
            assert!(f.port.log.is_empty());
            let request = Request::ResolveAlarm {
                recovery,
                switch_on: true,
            };
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
            f.session.save_now(&mut f.port).unwrap();
            assert_eq!(alarm_flags(&f.port), [0, 0x80]);
            assert_eq!(saves(&f), usize::from(parked));
        }
    }
}
