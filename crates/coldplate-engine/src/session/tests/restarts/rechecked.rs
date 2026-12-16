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
