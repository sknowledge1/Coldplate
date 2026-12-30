use super::*;

fn asked() -> (Fixture, Settings) {
    let mut f = fixture();
    let mut found = f.port.settings.clone();
    found.set(Setting::PowerPreset(pump()), 500).unwrap();
    let stored = load_waiting_behind_the_restart_question(&mut f, found);
    (f, stored)
}

fn answer(f: &Fixture, keep: bool) -> Request {
    let notice = f.session.changed_notice().expect("still asked").clone();
    let profile = notice.profile;
    let shown = Some(coldplate_ipc::ShownNotice {
        serial: octo().serial,
        notice,
    });
    if keep {
        Request::KeepDeviceSettings { shown }
    } else {
        Request::SwitchProfile {
            profile,
            alarm_now: false,
            put_back: shown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Edit,
    Import,
    ImportWithNames,
}

fn change_a_fan(f: &mut Fixture, way: Way) {
    let edit = if way == Way::Edit {
        set("fan6.power", 4200)
    } else {
        let mut settings = f.port.settings.clone();
        settings
            .set(Setting::PowerPreset(Fan::from_number(6).unwrap()), 4200)
            .unwrap();
        let mut names = f.port.names.clone();
        names
            .set(NameSlot::Fan(Fan::from_number(6).unwrap()), "Rear")
            .unwrap();
        import(
            f,
            &settings,
            (way == Way::ImportWithNames).then_some(&names),
        )
    };
    assert_eq!(handle(f, edit).reply, [Event::Done]);
}

fn saved_and_unplugged(f: &mut Fixture) {
    let log: &[&str] = if f.port.log.contains(&"write names".to_string()) {
        &["write settings", "write names", "save"]
    } else {
        &["write settings", "save"]
    };
    let checksum = f.port.settings.checksum();
    sample_report(f, 4, &later(&after_restart(), 2, Some(checksum)));
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, log);
    connect_again(f);
}

#[test]
fn a_fan_changed_while_asked_leaves_both_answers_open() {
    for way in [Way::Edit, Way::Import, Way::ImportWithNames] {
        for reconnected in [false, true] {
            for keep in [false, true] {
                let (mut f, stored) = asked();
                change_a_fan(&mut f, way);
                if reconnected {
                    saved_and_unplugged(&mut f);
                }
                let case = format!("{way:?}, reconnect {reconnected}, keep {keep}");
                let edited = f.port.settings.clone();
                assert!(!f.session.ready_for_profile(), "{case}");
                let request = answer(&f, keep);
                assert_eq!(handle(&mut f, request).reply, [Event::Done], "{case}");
                assert!(f.session.unresolved_profile().is_none(), "{case}");
                let wanted = if keep { &edited } else { &stored };
                assert_eq!(f.port.settings, *wanted, "{case}");
            }
        }
    }
}

#[test]
fn a_waiting_profile_loads_once_the_question_is_answered_after_a_fan_change() {
    let (mut f, _) = asked();
    change_a_fan(&mut f, Way::Edit);
    saved_and_unplugged(&mut f);
    let request = answer(&f, true);
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    let chosen = Request::SwitchGlobalProfile {
        profile: 2,
        again: true,
        ask: false,
    };
    assert_eq!(handle(&mut f, chosen).reply, [Event::Done]);
    let checksum = f.port.settings.checksum();
    for time in [5, 6] {
        let report = later(&after_restart(), time as u32 - 2, Some(checksum));
        sample_report(&mut f, time, &report);
    }
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
}

#[test]
fn another_program_after_a_fan_change_still_ends_the_question() {
    for (reconnected, renamed) in [(false, false), (false, true), (true, false)] {
        let (mut f, _) = asked();
        change_a_fan(&mut f, Way::Edit);
        f.session.save_now(&mut f.port).unwrap();
        let request = answer(&f, false);
        if renamed {
            f.port.names.set(NameSlot::Fan(pump()), "Other").unwrap();
        } else {
            let power = Setting::PowerPreset(pump());
            f.port.settings.set(power, 1200).unwrap();
        }
        if reconnected {
            connect_again(&mut f);
        }
        let found = (f.port.settings.clone(), f.port.names.clone());
        f.port.log.clear();
        let reply = handle(&mut f, request).reply;
        assert!(matches!(reply[..], [Event::Failed { .. }]));
        assert_eq!((f.port.settings.clone(), f.port.names.clone()), found);
        assert!(f.port.log.is_empty());
        assert!(!f.session.ready_for_profile());
    }
}

#[test]
fn an_import_of_another_profile_can_be_kept_and_a_later_switch_still_confirms_alarms() {
    for (keep, renamed) in [(true, false), (true, true), (false, false)] {
        let (mut f, mut stored) = asked();
        for (setting, value) in [
            ("alarm.signal-output", 1),
            ("alarm.flow.limit", 1000),
            ("alarm.flow", 1),
        ] {
            stored.set(setting.parse().unwrap(), value).unwrap();
        }
        let profiles = &f.session.device.as_ref().unwrap().profiles;
        profiles.save(1, stored.as_report()).unwrap();
        let mut other = f.port.settings.clone();
        other.set(Setting::ActiveProfile, 2).unwrap();
        let mut names = f.port.names.clone();
        names.set(NameSlot::Fan(pump()), "Pump loop").unwrap();
        let request = import(&f, &other, renamed.then_some(&names));
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        f.session.save_now(&mut f.port).unwrap();
        f.port.log.clear();
        if keep {
            let request = answer(&f, true);
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
            assert!(f.session.unresolved_profile().is_none());
        } else {
            let switch = Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
                put_back: None,
            };
            let reply = handle(&mut f, switch).reply;
            assert!(matches!(
                reply[..],
                [Event::ProfileAlarms { profile: 1, .. }, Event::Done]
            ));
        }
        assert_eq!(f.port.settings, other);
        assert!(f.port.log.is_empty());
        if !keep {
            let last = f.session.device.as_ref().unwrap().last.settings().cloned();
            let request = answer(&f, false);
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
            assert_eq!(Some(&f.port.settings), last.as_ref());
            assert_ne!(f.port.settings, other);
        }
    }
}
