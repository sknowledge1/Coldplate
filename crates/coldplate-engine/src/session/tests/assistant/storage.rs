use super::*;

#[test]
fn storage_a_known_sensor_route_resumes_even_when_clearing_the_alarm_record_fails() {
    let mut f = failed_alarm_restore();
    assert_eq!(feed(&mut f, 1, "hwmon/cpu/temp1").reply, [Event::Done]);
    let temporary = f.session.folders.state.with_extension("json.tmp");
    fs::create_dir(&temporary).unwrap();
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
        .unwrap();
    connect_again(&mut f);
    f.port.sent.clear();
    let status = status_with_alarms(0, 0);
    f.port.refuse_names = true;
    for time in 3..6 {
        sample_report(&mut f, time, &status);
    }
    assert!(f.port.sent.is_empty());
    f.port.refuse_names = false;
    for time in 6..23 {
        sample_report(&mut f, time, &status);
        assert_eq!(f.port.sent.len() as u64, time - 5);
        assert_eq!(
            f.port.sent.last().unwrap()[0],
            Some(SoftwareSensorValue::Temperature(Temperature(4000)))
        );
        assert!(f.session.alarms_pending());
        assert!(f.session.device.as_ref().unwrap().save_at.is_none());
        assert!(f.port.log.is_empty());
    }
    f.port.refuse_names = true;
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 23, &status);
    assert_eq!(f.port.sent.len(), 17);
    f.port.refuse_names = false;
    sample_report(&mut f, 24, &status);
    assert_eq!(f.port.sent.len(), 18);
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.port.log.is_empty());
    fs::remove_dir(temporary).unwrap();
    f.session.refresh(&mut f.port).unwrap();
    sample_report(&mut f, 25, &status);
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["save"]);
    assert!(!f.session.alarms_pending());
}

#[test]
fn storage_only_an_unsent_alarm_disable_releases_the_earlier_save_at_stop() {
    for kind in 0..4 {
        let mut f = fan8_alarm_raised_earlier();
        assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
        f.port.log.clear();
        f.port.refuse_write = kind != 2;
        f.port.fail_writes = kind == 2;
        let start = f.start;
        assert!(matches!(
            &forget_fan8(&mut f, false, start).reply[..],
            [Event::Failed { .. }]
        ));
        f.port.refuse_write = false;
        f.port.fail_writes = false;
        if kind == 1 {
            f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        }
        f.port.refuse_names = kind == 3;
        f.session.finish(Some(&mut f.port));
        assert_eq!(alarm_flags(&f.port), [0, 0x80]);
        assert_eq!(f.session.alarms_pending(), kind == 2);
        match kind {
            0 => assert_eq!(f.port.log, ["save"]),
            2 => assert_eq!(f.port.log, ["refused settings"]),
            _ => assert!(f.port.log.is_empty()),
        }
        if kind == 1 {
            assert!(f.session.device.as_ref().unwrap().save_held);
        }
    }
}

#[derive(Clone, Copy)]
enum Route {
    Manual,
    Global,
    Remote,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Read {
    Match,
    Renamed,
    BusyNames,
    BadNames,
    SettingsChanged,
    BusySettings,
}

fn switching(route: Route, variant: Read) {
    let mut f = remote_fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(2)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    f.session
        .config
        .accounts
        .home_assistant
        .get_mut("demo")
        .unwrap()
        .access
        .profiles
        .insert(2);
    sample_report(&mut f, 1, &status_report());
    assert_eq!(handle(&mut f, set("fan8.power", 4300)).reply, [Event::Done]);
    f.port.log.clear();
    match variant {
        Read::Renamed => f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap(),
        Read::BusyNames => f.port.refuse_names = true,
        Read::BadNames => f.port.corrupt_names = true,
        Read::SettingsChanged => f
            .port
            .settings
            .set(Setting::PowerPreset(pump()), 500)
            .unwrap(),
        Read::BusySettings => f.port.refuse_reads = true,
        Read::Match => {}
    }
    let events = match route {
        Route::Manual => {
            let result = handle(
                &mut f,
                Request::SwitchProfile {
                    profile: 2,
                    alarm_now: false,
                    put_back: None,
                },
            );
            assert_eq!(result.reply == [Event::Done], variant == Read::Match);
            result.broadcast
        }
        Route::Global => {
            handle(
                &mut f,
                Request::SwitchGlobalProfile {
                    profile: 2,
                    again: false,
                    ask: false,
                },
            )
            .broadcast
        }
        Route::Remote => {
            let cmd = serde_json::from_value(
                serde_json::json!({"do":"load-profile","seen":1,"profile":2}),
            )
            .unwrap();
            let (events, reply) = f
                .session
                .apply_home_assistant(cmd, Some(&mut f.port), f.start);
            assert_eq!(
                reply.contains("write-failed"),
                variant != Read::Match,
                "{reply}"
            );
            events
        }
    };
    if variant == Read::Match {
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);
        return;
    }
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 1);
    assert!(f.port.log.is_empty());
    if matches!(variant, Read::Renamed | Read::SettingsChanged) {
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::OctoSaveHeld { held: true }))
        );
        f.session.save_now(&mut f.port).unwrap();
        assert!(f.port.log.is_empty());
        assert!(f.session.device.as_ref().unwrap().save_held);
    } else {
        assert!(f.session.listening.pending());
        f.port.refuse_names = false;
        f.port.corrupt_names = false;
        f.port.refuse_reads = false;
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log, ["save"]);
    }
}

fn check_switches(route: Route) {
    for kind in [
        Read::Match,
        Read::Renamed,
        Read::BusyNames,
        Read::BadNames,
        Read::SettingsChanged,
        Read::BusySettings,
    ] {
        switching(route, kind);
    }
}

#[test]
fn storage_manual_switch_checks_the_pending_pair() {
    check_switches(Route::Manual);
}

#[test]
fn storage_global_switch_checks_the_pending_pair() {
    check_switches(Route::Global);
}

#[test]
fn storage_remote_switch_checks_the_pending_pair() {
    check_switches(Route::Remote);
}

#[test]
fn storage_a_settled_manual_switch_keeps_the_query_and_checks_names() {
    for variant in [Read::Match, Read::Renamed, Read::BusyNames, Read::BadNames] {
        let mut f = fixture();
        f.port.looked.clear();
        match variant {
            Read::Renamed => f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap(),
            Read::BadNames => f.port.corrupt_names = true,
            Read::BusyNames => f.port.refuse_names = true,
            _ => {}
        }
        let switch = Request::SwitchProfile {
            profile: 2,
            alarm_now: false,
            put_back: None,
        };
        f.port.refuse_reads = true;
        let result = handle(&mut f, switch.clone());
        f.port.refuse_reads = false;
        if variant == Read::Match {
            assert_eq!(result.reply, [Event::Done]);
            assert_eq!(f.port.looked, ["query", "read names"]);
        } else {
            assert_ne!(result.reply, [Event::Done]);
            assert!(f.port.log.is_empty());
            assert!(f.session.listening.pending());
            f.port.refuse_names = false;
            f.port.corrupt_names = false;
            sample_report(&mut f, 1, &status_report());
            assert_eq!(handle(&mut f, switch).reply, [Event::Done]);
        }
        assert_eq!(f.port.log, ["write settings"]);
    }
}
