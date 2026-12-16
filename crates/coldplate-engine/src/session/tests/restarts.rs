use super::*;

fn sample_change(f: &mut Fixture, time: u64, report: &[u8]) -> Vec<Event> {
    let held = sample_report(f, time, report);
    assert_eq!(notice_in(&held), None, "one report is not enough");
    sample_report(f, time, &later(report, 1, None))
}

fn pump_kept_in_profile_1(f: &mut Fixture) -> Settings {
    handle(
        f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    preset_kept_in_profile_1(f)
}

fn preset_kept_in_profile_1(f: &mut Fixture) -> Settings {
    handle(f, set("fan7.mode", 0));
    handle(f, set("fan7.power", 3000));
    handle(f, Request::SaveProfile { profile: 1 });
    let mut older = f.port.settings.clone();
    let fan = pump();
    older.set_mode(fan, FanMode::Curve).unwrap();
    older.set(Setting::MinimumPower(fan), 300).unwrap();
    older.set(Setting::MaximumPower(fan), 10_000).unwrap();
    older.set(Setting::FallbackPower(fan), 10_000).unwrap();
    for point in coldplate_proto::octo::CurvePoint::all() {
        let at = point.index() as i32;
        older
            .set(Setting::CurvePower(fan, point), 500 + 8500 * at / 15)
            .unwrap();
    }
    older
}

#[test]
fn a_device_that_started_again_with_other_settings_than_its_profile_is_asked_about() {
    let mut f = fixture();
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    assert!(f.done.borrow().is_empty());

    f.port.settings = older;
    let writes = f.port.log.len();
    let events = sample_change(&mut f, 3, &after_restart());
    assert_eq!(f.port.log.len(), writes);
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert!(notice.restarted);
    assert_eq!(notice.profile, 1);
    assert_eq!(
        notice.pumps,
        [coldplate_ipc::PumpFloor {
            fan: 7,
            lowest: 0,
            kept: 3000,
        }]
    );
    let done = f.done.borrow().clone();
    assert_eq!(done.len(), 1, "{done:?}");
    let events = sample_report(&mut f, 4, &later(&after_restart(), 1, None));
    assert_eq!(notice_in(&events), None);
    assert_eq!(f.done.borrow().len(), 1);

    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
            put_back: None,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(notice_in(&outcome.broadcast), Some(None));
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    assert_eq!(f.port.settings.mode(pump()), FanMode::PowerPreset);
}

fn pump_marks_in(events: &[Event]) -> Option<Vec<Option<bool>>> {
    events.iter().find_map(|event| match event {
        Event::PumpMarks { marks } => Some(marks.clone()),
        _ => None,
    })
}

#[test]
fn a_pump_known_by_its_name_stays_one_when_the_device_comes_back_with_other_names() {
    let mut f = fixture();
    f.port
        .names
        .set(NameSlot::Fan(pump()), "Loop pump")
        .unwrap();
    connect_again(&mut f);
    let older = preset_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());

    f.port.settings = older;
    f.port.names.set(NameSlot::Fan(pump()), "Fan 7").unwrap();
    let fan = |number| Fan::from_number(number).unwrap();
    f.port.names.set(NameSlot::Fan(fan(5)), "Pump 2").unwrap();
    let events = sample_change(&mut f, 2, &after_restart());
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert_eq!(
        notice.pumps,
        [coldplate_ipc::PumpFloor {
            fan: 7,
            lowest: 0,
            kept: 3000,
        }]
    );
    assert_eq!(pump_marks_in(&events).unwrap()[4], Some(true));

    f.session.device.as_mut().unwrap().save_at = None;
    f.port.names.set(NameSlot::Fan(fan(3)), "Pump 3").unwrap();
    let events = f.session.refresh(&mut f.port).unwrap();
    assert_eq!(pump_marks_in(&events).unwrap()[2], Some(true));
}

#[test]
fn an_output_switched_off_as_a_pump_stays_off_when_the_device_is_opened_again() {
    let mut f = fixture();
    f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
    connect_again(&mut f);
    handle(
        &mut f,
        Request::MarkPump {
            fan: 7,
            pump: Some(false),
        },
    );

    connect_again(&mut f);
    assert_eq!(
        f.session.config.pump_marks[&octo().serial].get(&7),
        Some(&false)
    );
    let outcome = handle(&mut f, Request::MarkPump { fan: 7, pump: None });
    assert_eq!(pump_marks_in(&outcome.broadcast).unwrap()[6], Some(true));
}

#[test]
fn a_restart_puts_no_profile_back_when_the_choice_is_nothing() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::Nothing;
    handle(&mut f, Request::SetService { settings: service });
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.port.settings = older.clone();
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings, older);
}

fn stored(f: &Fixture, profile: u8) -> Settings {
    let device = f.session.device.as_ref().unwrap();
    Settings::from_report(&device.profiles.load(profile).unwrap().unwrap()).unwrap()
}

#[test]
fn a_change_not_saved_by_hand_comes_back_when_the_device_starts_with_older_settings() {
    let mut f = fixture();
    let first = f.port.settings.clone();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(&mut f, set("fan7.mode", 0));
    handle(&mut f, set("fan7.power", 3000));
    assert_eq!(stored(&f, 1), f.port.settings);
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));

    f.port.settings = first;
    let events = sample_change(&mut f, 3, &after_restart());
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert_eq!(notice.profile, 1);
    assert_eq!(
        notice.pumps,
        [coldplate_ipc::PumpFloor {
            fan: 7,
            lowest: 0,
            kept: 3000,
        }]
    );
    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
            put_back: None,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_change_goes_into_the_active_profile_only_while_the_device_holds_it() {
    let mut f = fixture();
    let fan8 = Setting::PowerPreset(Fan::from_number(8).unwrap());
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 500));
    let in_2 = stored(&f, 2);
    assert_eq!(stored(&f, 1).get(fan8), 500);
    assert_eq!(in_2.get(fan8), 0);

    handle(&mut f, set("profile", 3));
    assert_eq!(stored(&f, 1).get(fan8), 500);
    assert_eq!(stored(&f, 3).get(fan8), 0);
    handle(&mut f, set("fan8.power", 600));
    assert_eq!(
        stored(&f, 3).get(fan8),
        0,
        "profile 3 was not on the device"
    );

    handle(
        &mut f,
        Request::SwitchProfile {
            profile: 2,
            alarm_now: false,
            put_back: None,
        },
    );
    assert_eq!(stored(&f, 2), in_2);
    let mut theirs = f.port.settings.clone();
    theirs.set(Setting::PowerPreset(pump()), 2000).unwrap();
    f.port.settings = theirs.clone();
    sample_change(
        &mut f,
        2,
        &later(&before_restart(), 2, Some(theirs.checksum())),
    );
    handle(&mut f, set("fan8.power", 700));
    assert_eq!(fan8_power(&f.port), 700);
    assert_eq!(stored(&f, 2), in_2, "settings from elsewhere stay out");
}

#[test]
fn an_import_goes_into_the_active_profile_and_a_forgotten_alarm_stays_on_in_it() {
    let mut f = fan8_alarm_raised_earlier();
    let (settings, names) = backup(&f);
    let request = import(&f, &settings, Some(&names));
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(stored(&f, 1), settings);

    let start = f.start;
    forget_fan8(&mut f, false, start);
    assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
    assert_eq!(stored(&f, 1), settings);
    handle(&mut f, set("fan8.power", 900));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(stored(&f, 1), f.port.settings);
}

#[test]
fn a_profile_put_back_is_written_even_when_it_acts_on_the_signal_output_at_once() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    handle(&mut f, set("alarm.signal-output", 1));
    handle(&mut f, set("alarm.flow.limit", 1000));
    handle(&mut f, set("alarm.flow", 1));
    let mut older = preset_kept_in_profile_1(&mut f);
    older.set(Setting::FlowAlarm, 0).unwrap();
    sample_report(&mut f, 1, &before_restart());
    f.port.settings = older;
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings.get(Setting::FlowAlarm), 1);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_profile_put_back_is_kept_when_the_device_is_opened_afresh() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    f.port.settings = older;
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    assert!(f.session.take_reopen());
    let put_back = f.port.settings.checksum();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["save"]);
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, Some(put_back)));
    assert_eq!(notice_in(&events), None);
}

#[test]
fn a_restart_whose_settings_cannot_be_read_is_seen_once_the_device_is_back() {
    let mut f = fixture();
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.port.settings = older;
    f.port.fail_reads = true;
    sample_report(&mut f, 2, &after_restart());
    let failed = f.session.sample(
        2,
        Some(&later(&after_restart(), 1, None)),
        vec![Some(4000); 4],
        Some(&mut f.port),
    );
    assert!(failed.is_err());
    f.session.disconnected();
    f.port.fail_reads = false;
    f.session.connected(&mut f.port, octo()).unwrap();
    let events = sample_change(&mut f, 3, &later(&after_restart(), 2, None));
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert!(notice.restarted);
}

#[test]
fn a_profile_is_put_back_three_times_in_ten_minutes_and_then_asked_about() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    for round in 1..=4u32 {
        let mut theirs = f.port.settings.clone();
        theirs
            .set(Setting::PowerPreset(pump()), 1000 + 100 * round as i32)
            .unwrap();
        f.port.settings = theirs.clone();
        let events = sample_change(
            &mut f,
            u64::from(round) + 1,
            &later(&before_restart(), 2 * round, Some(theirs.checksum())),
        );
        if round <= 3 {
            assert_eq!(
                f.port.settings.get(Setting::PowerPreset(pump())),
                3000,
                "round {round}"
            );
        } else {
            assert_eq!(f.port.settings, theirs, "not written a fourth time");
            assert!(notice_in(&events).flatten().is_some(), "the user is asked");
        }
    }

    for at in &mut f.session.put_backs {
        *at -= PUT_BACK_SPAN + Duration::from_secs(1);
    }
    let round = 5u32;
    let mut theirs = f.port.settings.clone();
    theirs
        .set(Setting::PowerPreset(pump()), 1000 + 100 * round as i32)
        .unwrap();
    f.port.settings = theirs.clone();
    let events = sample_change(
        &mut f,
        u64::from(round) + 1,
        &later(&before_restart(), 2 * round, Some(theirs.checksum())),
    );
    assert_eq!(f.port.settings, theirs, "round {round}: not written");
    assert!(notice_in(&events).flatten().is_some(), "round {round}");
}

#[test]
fn settings_with_the_checksum_of_an_older_write_of_coldplates_are_not_taken_for_its_own() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    let events = sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    assert_eq!(notice_in(&events), None);
    f.port.settings = first.clone();
    let events = sample_change(
        &mut f,
        3,
        &later(&before_restart(), 2, Some(first.checksum())),
    );
    assert!(notice_in(&events).flatten().is_some());
}

#[test]
fn a_device_seen_before_the_service_stopped_is_watched_across_its_restart() {
    let mut f = fixture();
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.session.keep_state();
    let mut session = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    f.port.settings = older;
    let info = DeviceInfo {
        name: "OCTO".into(),
        serial: "12345-00042".into(),
        firmware: 1021,
        hardware: 1000,
    };
    session.connected(&mut f.port, info.clone()).unwrap();
    let held = session
        .sample(2, Some(&after_restart()), Vec::new(), Some(&mut f.port))
        .unwrap();
    assert_eq!(notice_in(&held), None, "one report is not enough");
    let events = session
        .sample(
            2,
            Some(&later(&after_restart(), 1, None)),
            Vec::new(),
            Some(&mut f.port),
        )
        .unwrap();
    assert!(notice_in(&events).flatten().is_some());
    assert!(!session.take_reopen());
    session.keep_state();
    let mut again = Session::new(
        Config::default(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    let events = again.connected(&mut f.port, info).unwrap();
    assert!(notice_in(&events).flatten().is_some());
}

#[test]
fn an_answer_to_a_question_no_longer_asked_writes_nothing() {
    let mut f = fixture();
    let fan8 = Setting::PowerPreset(Fan::from_number(8).unwrap());
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.port.settings.set(fan8, 500).unwrap();
    let events = sample_change(&mut f, 3, &after_restart());
    let notice = notice_in(&events).flatten().expect("the user is asked");
    let writes = f.port.log.len();
    let shown = |serial: &str, notice: &ChangedNotice| {
        Some(coldplate_ipc::ShownNotice {
            serial: serial.into(),
            notice: notice.clone(),
        })
    };
    let mut other = notice.clone();
    other.differences += 1;
    let mut pumps = notice.clone();
    pumps.pumps.push(coldplate_ipc::PumpFloor {
        fan: 7,
        lowest: 0,
        kept: 2000,
    });
    let put_back = |profile, put_back| Request::SwitchProfile {
        profile,
        alarm_now: false,
        put_back,
    };
    let stale = [
        put_back(notice.profile, shown(&octo().serial, &other)),
        put_back(notice.profile, shown(&octo().serial, &pumps)),
        put_back(notice.profile, shown("99999-00001", &notice)),
        put_back(notice.profile + 1, shown(&octo().serial, &notice)),
        Request::KeepDeviceSettings {
            shown: shown(&octo().serial, &other),
        },
        Request::KeepDeviceSettings {
            shown: shown(&octo().serial, &pumps),
        },
        Request::KeepDeviceSettings {
            shown: shown("99999-00001", &notice),
        },
    ];
    for request in stale {
        let outcome = handle(&mut f, request.clone());
        assert!(
            matches!(outcome.reply[..], [Event::Failed { .. }]),
            "{request:?}"
        );
        assert_eq!(f.port.log.len(), writes, "{request:?}");
        assert_eq!(f.session.changed_notice(), Some(&notice), "{request:?}");
    }
    assert_eq!(f.port.settings.get(fan8), 500);
    let fresh = put_back(notice.profile, shown(&octo().serial, &notice));
    assert_eq!(handle(&mut f, fresh.clone()).reply, [Event::Done]);
    assert_eq!(f.port.settings.get(fan8), 0);
    assert_eq!(f.session.changed_notice(), None);
    let writes = f.port.log.len();
    for answered in [
        fresh,
        Request::KeepDeviceSettings {
            shown: shown(&octo().serial, &notice),
        },
    ] {
        let outcome = handle(&mut f, answered);
        assert!(matches!(outcome.reply[..], [Event::Failed { .. }]));
        assert_eq!(f.port.log.len(), writes);
    }
}

#[test]
fn an_answer_to_keep_the_question_shown_clears_it_and_writes_nothing() {
    let mut f = fixture();
    let fan8 = Setting::PowerPreset(Fan::from_number(8).unwrap());
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.port.settings.set(fan8, 500).unwrap();
    let events = sample_change(&mut f, 3, &after_restart());
    let notice = notice_in(&events).flatten().expect("the user is asked");
    let writes = f.port.log.len();
    let keep = Request::KeepDeviceSettings {
        shown: Some(coldplate_ipc::ShownNotice {
            serial: octo().serial,
            notice,
        }),
    };
    assert_eq!(handle(&mut f, keep).reply, [Event::Done]);
    assert_eq!(f.session.changed_notice(), None);
    assert_eq!(f.port.log.len(), writes);
    assert_eq!(f.port.settings.get(fan8), 500);
}

#[test]
fn a_restart_before_the_save_drops_it_and_the_restart_answer_is_written() {
    let mut f = fixture();
    let first = f.port.settings.clone();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(&mut f, set("fan7.mode", 0));
    handle(&mut f, set("fan7.power", 3000));
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.port.settings = first;
    let events = sample_change(&mut f, 3, &after_restart());
    assert!(notice_in(&events).flatten().is_some());
    assert!(f.session.take_reopen());
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.port.log.clear();
    let events = f
        .session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert!(events.is_empty(), "{events:?}");
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
            put_back: None,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_save_is_not_sent_after_another_program_changed_the_settings() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    handle(&mut f, set("fan8.power", 4200));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4300));
    let second = f.port.settings.checksum();
    let events = sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
    assert_eq!(notice_in(&events), None);
    f.port.settings = first.clone();
    let events = sample_change(
        &mut f,
        3,
        &later(&before_restart(), 2, Some(first.checksum())),
    );
    assert!(notice_in(&events).flatten().is_some());

    assert_eq!(f.session.device.as_ref().unwrap().settings, first);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(
        !f.port.log.iter().any(|op| op == "save"),
        "unexpected command while the device change is unresolved: {:?}",
        f.port.log
    );
}

fn pump_written_then_restarted_once(f: &mut Fixture) {
    let first = f.port.settings.clone();
    handle(
        f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(f, set("fan7.mode", 0));
    handle(f, set("fan7.power", 3000));
    sample_report(f, 1, &before_restart());
    sample_report(f, 2, &later(&before_restart(), 1, None));
    f.port.settings = first;
    let once = sample_report(f, 3, &after_restart());
    assert_eq!(notice_in(&once), None, "one report is not enough");
    f.port.log.clear();
    let events = f
        .session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(events.is_empty(), "{events:?}");
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    sample_report(f, 3, &later(&after_restart(), 1, None));
    if f.session.take_reopen() {
        f.session.disconnected();
        f.session.connected(&mut f.port, octo()).unwrap();
    }
}

#[test]
fn a_restart_seen_once_before_the_save_holds_nothing_and_the_profile_goes_back() {
    let mut f = fixture();
    pump_written_then_restarted_once(&mut f);
    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: 1,
            alarm_now: false,
            put_back: None,
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_restart_seen_once_before_the_save_lets_the_automatic_put_back_through() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    pump_written_then_restarted_once(&mut f);
    sample_report(&mut f, 4, &later(&after_restart(), 2, None));
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_save_held_at_sleep_is_released_by_a_restart() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
        .unwrap();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    f.session.woke();
    assert!(f.session.device.as_ref().unwrap().save_held);
    f.port.settings = first;
    let events = sample_change(&mut f, 3, &after_restart());
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::OctoSaveHeld { held: false })),
        "{events:?}"
    );
    assert!(!f.session.device.as_ref().unwrap().save_held);
    assert!(f.session.held_saves.is_empty());
    assert!(
        super::copies::logged(&f).contains("no unsaved change is held any more"),
        "{}",
        super::copies::logged(&f)
    );
}

#[test]
fn an_automatic_put_back_goes_ahead_and_logs_when_no_copy_can_be_kept() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    let older = pump_kept_in_profile_1(&mut f);
    sample_report(&mut f, 1, &before_restart());
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    super::copies::no_room_for_copies(&f);
    f.port.settings = older;
    sample_change(&mut f, 2, &after_restart());
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    assert!(super::copies::logged(&f).contains("before an automatic change"));
}

#[test]
fn a_save_at_sleep_waits_while_a_restart_is_being_confirmed() {
    let mut f = fixture();
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 500));
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.port.settings = first;
    sample_report(&mut f, 3, &after_restart());
    f.port.log.clear();
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::OctoSaveHeld { held: true })),
        "{events:?}"
    );
}

#[test]
fn an_automatic_put_back_passes_a_save_held_for_a_change() {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    handle(&mut f, set("fan8.power", 500));
    let written = f.port.settings.checksum();
    sample_report(&mut f, 3, &later(&before_restart(), 2, Some(written)));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(f.session.device.as_ref().unwrap().save_held);
    let other = f.port.settings.checksum();
    sample_change(&mut f, 4, &later(&before_restart(), 3, Some(other)));
    assert_eq!(fan8_power(&f.port), 500);
    assert!(!f.session.device.as_ref().unwrap().save_held);
}

fn held_for_a_change_with_put_back_chosen() -> Fixture {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = RestartChoice::PutBack;
    handle(&mut f, Request::SetService { settings: service });
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    handle(&mut f, set("fan8.power", 500));
    let written = f.port.settings.checksum();
    sample_report(&mut f, 3, &later(&before_restart(), 2, Some(written)));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(f.session.device.as_ref().unwrap().save_held);
    f
}

#[test]
fn an_automatic_put_back_that_fails_after_passing_a_change_hold_is_held_as_a_failed_transfer() {
    let mut f = held_for_a_change_with_put_back_chosen();
    let other = f.port.settings.checksum();
    f.port.fail_writes = true;
    sample_change(&mut f, 4, &later(&before_restart(), 3, Some(other)));
    f.port.fail_writes = false;
    let device = f.session.device.as_ref().unwrap();
    assert!(device.save_held && device.held_by_change.is_none());
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn a_stop_while_a_restart_is_unconfirmed_logs_the_save_it_skips() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    let written = f.port.settings.checksum();
    sample_report(&mut f, 1, &later(&before_restart(), 0, Some(written)));
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(written)));
    sample_report(&mut f, 3, &later(&after_restart(), 0, Some(written)));
    f.port.log.clear();
    f.session.finish(Some(&mut f.port));
    assert!(
        !f.port.log.iter().any(|op| op == "save"),
        "{:?}",
        f.port.log
    );
    assert!(
        super::copies::logged(&f).contains("that was not yet confirmed"),
        "{}",
        super::copies::logged(&f)
    );
}

#[test]
fn a_parked_save_dropped_at_a_reconnect_is_logged() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 700));
    f.session.disconnected();
    let mut restarted = FakePort::new();
    f.session.connected(&mut restarted, octo()).unwrap();
    assert!(
        super::copies::logged(&f).contains("did not save its last change"),
        "{}",
        super::copies::logged(&f)
    );
}

#[test]
fn refreshes_the_clock_refused_unsent_keep_the_device_and_real_failures_lose_it() {
    let mut f = fixture();
    f.session.device.as_mut().unwrap().save_at = None;
    f.port.refuse_reads = true;
    for _ in 0..3 {
        assert!(f.session.refresh(&mut f.port).is_ok());
    }
    f.port.refuse_reads = false;
    f.port.fail_reads = true;
    assert!(f.session.refresh(&mut f.port).is_ok());
    assert!(f.session.refresh(&mut f.port).is_ok());
    assert!(f.session.refresh(&mut f.port).is_err());
}

#[test]
fn a_clock_refusal_keeps_both_reports_until_the_restart_can_be_checked() {
    for names in [false, true] {
        let mut f = fixture();
        let older = pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        sample_report(&mut f, 2, &later(&before_restart(), 1, None));
        let before = f.port.settings.clone();
        f.port.refuse_reads = true;
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.port.refuse_reads = false;
        f.port.settings = older;
        f.port.refuse_reads = !names;
        f.port.refuse_names = names;
        f.port.log.clear();
        for time in 3..6 {
            let events = sample_report(&mut f, time, &later(&after_restart(), time as u32, None));
            assert_eq!(notice_in(&events), None);
            assert_eq!(f.session.device.as_ref().unwrap().settings, before);
            assert!(!f.session.restart_pending.unwrap().settled());
        }
        f.port.refuse_reads = false;
        f.port.refuse_names = false;
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert!(f.port.log.is_empty());
        let events = sample_report(&mut f, 6, &later(&after_restart(), 6, None));
        assert!(notice_in(&events).flatten().unwrap().restarted);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Settings { .. }))
        );
        assert!(f.session.device.as_ref().unwrap().save_at.is_none());
    }
}

#[test]
fn a_queued_edit_cannot_use_the_old_reports_after_a_clock_refusal() {
    for rename in [false, true] {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        sample_report(&mut f, 2, &later(&before_restart(), 1, None));
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 3000)
            .unwrap();
        f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        let changed = later(&before_restart(), 2, Some(f.port.settings.checksum()));
        let queued = Instant::now();
        sample_report(&mut f, 3, &changed);
        f.port.refuse_names = true;
        sample_report(&mut f, 4, &later(&changed, 1, None));
        f.port.refuse_names = false;
        f.port.log.clear();
        let request = if rename {
            Request::SetName {
                slot: "fan6".into(),
                name: "Rear".into(),
            }
        } else {
            set("fan8.power", 500)
        };
        let outcome = f.session.handle_from(
            7,
            request.clone(),
            Some(&mut f.port),
            Some(queued),
            Instant::now(),
        );
        assert!(
            f.port.log.is_empty(),
            "{:?}, pump power {}",
            f.port.log,
            f.port.settings.get(Setting::PowerPreset(pump()))
        );
        assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
        for waiting in [
            request.clone(),
            Request::SetSoftwareSensor {
                sensor: 1,
                source: Some("hwmon/cpu/temp1".into()),
            },
            Request::ForgetAlarms {
                alarms: FAN8_ALARM,
                confirmed: true,
            },
        ] {
            assert!(matches!(
                &from_client(&mut f, 7, waiting)[..],
                [Event::Failed { message }] if message.contains("current settings and names")
            ));
        }
        assert!(f.port.log.is_empty());
        let queued = Instant::now();
        let next = if rename {
            later(&before_restart(), 4, None)
        } else {
            later(&changed, 2, None)
        };
        let events = sample_report(&mut f, 5, &next);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Settings { .. }))
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Names { .. }))
        );
        let stale = f.session.handle_from(
            7,
            request.clone(),
            Some(&mut f.port),
            Some(queued),
            Instant::now(),
        );
        assert!(matches!(&stale.reply[..], [Event::Failed { .. }]));
        assert!(f.port.log.is_empty());
        assert_eq!(from_client(&mut f, 7, request), [Event::Done]);
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    }
}

#[test]
fn a_save_retry_cannot_leave_an_intermediate_pump_setting_for_the_next_edit() {
    for refused in [true, false] {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan7.power", 500));
        let first = f.port.settings.clone();
        handle(&mut f, set("fan7.power", 3000));
        let second = f.port.settings.clone();
        let reported = later(&before_restart(), 1, Some(second.checksum()));
        sample_report(&mut f, 2, &reported);
        f.port.settings = first.clone();
        sample_change(&mut f, 3, &later(&reported, 1, Some(first.checksum())));
        assert_eq!(f.session.device.as_ref().unwrap().settings, first);
        if refused {
            f.port.refuse_names = true;
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY)
                .unwrap();
            f.port.refuse_names = false;
        }
        f.port.settings = second.clone();
        let queued = Instant::now();
        let events = f
            .session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert!(events.iter().any(|event| matches!(event, Event::Settings { report } if *report == hex::encode(second.as_report()))));
        assert_eq!(f.session.device.as_ref().unwrap().settings, second);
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
