use super::*;

#[test]
fn the_start_profile_writes_once_in_either_connection_order() {
    for host_first in [true, false] {
        let mut f = fixture();
        f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
        if host_first {
            f.session.disconnected();
            f.session.sample(1, None, vec![None; 4], None).unwrap();
            assert!(f.port.log.is_empty());
            connect_again(&mut f);
        } else {
            f.session.config.service.modules.profiles = false;
            sample_report(&mut f, 1, &status_report());
            assert!(f.port.log.is_empty());
            f.session.config.service.modules.profiles = true;
        }
        sample_report(&mut f, 2, &status_report());
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
        connect_again(&mut f);
        sample_report(&mut f, 3, &status_report());
        assert_eq!(f.port.log, ["write settings"]);
    }
}

fn choose_away(f: &mut Fixture, profile: u8, again: bool) {
    f.session.disconnected();
    let outcome = f.session.handle(
        Request::SwitchGlobalProfile {
            profile,
            again,
            ask: false,
        },
        None,
        f.start,
    );
    assert_eq!(outcome.reply, [Event::Done]);
}

#[test]
fn only_the_current_choice_reaches_the_matching_octo_when_profiles_resume() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    let target = |profile| Deed::DeviceProfile {
        profile,
        serial: octo().serial,
    };
    profiles.profiles[0].actions = vec![device_profile(2)];
    profiles.profiles[1].actions = vec![target(3)];
    f.session.config.play.profiles = profiles.clone();
    choose_away(&mut f, 1, false);
    choose_away(&mut f, 2, false);
    let other = DeviceInfo {
        serial: "99999-00001".into(),
        ..octo()
    };
    f.session.connected(&mut f.port, other).unwrap();
    sample_report(&mut f, 1, &status_report());
    profiles.profiles[1].actions = vec![target(4)];
    assert_eq!(
        handle(&mut f, Request::SetGlobalProfiles { profiles }).reply,
        [Event::Done]
    );
    connect_again(&mut f);
    f.session.config.service.maintenance = true;
    sample_report(&mut f, 2, &status_report());
    f.session.config.service.maintenance = false;
    f.session.config.service.modules.profiles = false;
    sample_report(&mut f, 3, &status_report());
    assert!(f.port.log.is_empty());
    f.session.config.service.modules.profiles = true;
    f.session
        .sample(4, None, vec![None; 4], Some(&mut f.port))
        .unwrap();
    assert!(f.port.log.is_empty());
    sample_report(&mut f, 5, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
}

#[test]
fn a_manual_device_choice_stands_until_the_global_profile_is_loaded_again() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    for again in [false, true] {
        choose_away(&mut f, 1, again);
        connect_again(&mut f);
        if !again {
            handle(
                &mut f,
                Request::SwitchProfile {
                    profile: 2,
                    alarm_now: false,
                    put_back: None,
                },
            );
        }
        sample_report(&mut f, 2, &status_report());
        connect_again(&mut f);
        sample_report(&mut f, 3, &status_report());
        assert_eq!(
            f.port.settings.get(Setting::ActiveProfile),
            if again { 3 } else { 2 }
        );
        assert_eq!(f.port.log, ["write settings"]);
        f.port.log.clear();
    }
}

#[test]
fn the_restart_question_and_the_settings_as_found_come_before_a_waiting_load() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 500)
        .unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 2, &after_restart());
    assert!(f.port.log.is_empty());
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    assert!(notice_in(&events).flatten().is_some());
    let found = fs::read_dir(f.session.folders.found.join(octo().serial))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(found.path()).unwrap(), f.port.settings.as_report());
    handle(&mut f, Request::KeepDeviceSettings { shown: None });
    sample_report(&mut f, 4, &later(&after_restart(), 2, None));
    assert!(f.port.log.is_empty());
}

#[test]
fn a_waiting_profile_cannot_write_over_an_unresolved_alarm() {
    let mut f = failed_alarm_restore();
    let current = f.port.settings.clone();
    let profiles = |f: &Fixture| {
        let store = &f.session.device.as_ref().unwrap().profiles;
        (1..=4).map(|n| store.load(n).unwrap()).collect::<Vec<_>>()
    };
    let before = profiles(&f);
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    connect_again(&mut f);
    sample_report(&mut f, 3, &status_report());
    sample_report(&mut f, 4, &status_report());
    assert!(f.session.alarm_recovery().is_some());
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 3)
        .unwrap();
    assert_eq!(f.port.settings, current);
    assert_eq!(profiles(&f), before);
    assert!(f.port.log.is_empty());
}

#[test]
fn a_waiting_profile_cannot_replace_a_later_restore_or_import() {
    for restore in [true, false] {
        let mut f = fixture();
        f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
        choose_away(&mut f, 2, false);
        connect_again(&mut f);
        let (settings, _) = backup(&f);
        let request = if restore {
            reviewed(
                &f,
                Change::Restore {
                    settings: hex::encode(settings.as_report()),
                    force: false,
                    alarm_now: false,
                },
            )
        } else {
            import(&f, &settings, None)
        };
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        sample_report(&mut f, 1, &status_report());
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings, settings);
    }
}

#[test]
fn neither_a_removed_profile_nor_a_direct_hotkey_writes_on_connect() {
    let mut f = fixture();
    let profiles = &mut f.session.config.play.profiles.profiles;
    let mut extra = profiles[0].clone();
    extra.actions = vec![device_profile(3)];
    profiles.push(extra);
    choose_away(&mut f, 5, false);
    let removed = f
        .session
        .handle(Request::RemoveGlobalProfile { profile: 5 }, None, f.start);
    assert_eq!(removed.reply, [Event::Done]);
    f.session.config.play.hotkeys.push(Hotkey {
        reading: String::new(),
        id: "test".into(),
        name: "Test".into(),
        keys: String::new(),
        actions: vec![device_profile(2)],
    });
    let pressed = f.session.handle(
        Request::PressHotkey {
            hotkey: "test".into(),
        },
        None,
        f.start,
    );
    assert!(matches!(pressed.reply.as_slice(), [Event::Failed { .. }]));
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    assert!(f.port.log.is_empty());
}

fn hotkeys_without_readings(f: &Fixture) -> Vec<Hotkey> {
    let mut hotkeys = f.session.config.play.hotkeys.clone();
    for hotkey in &mut hotkeys {
        hotkey.reading.clear();
    }
    hotkeys
}

#[test]
fn a_hotkey_keeps_or_drops_a_direct_device_action_but_never_gains_one() {
    fn set(f: &mut Fixture, hotkeys: Vec<Hotkey>) -> Vec<Event> {
        handle(f, Request::SetHotkeys { hotkeys }).reply
    }
    let refused = |reply: Vec<Event>| matches!(reply.as_slice(), [Event::Failed { .. }]);
    let mut f = fixture();
    let old = Hotkey {
        reading: String::new(),
        id: "old".into(),
        name: "Old".into(),
        keys: "CTRL+ALT+1".into(),
        actions: vec![
            device_profile(2),
            Deed::DesktopPage {
                page: String::new(),
            },
        ],
    };
    let mut other = Hotkey {
        reading: String::new(),
        id: "other".into(),
        name: "Other".into(),
        keys: "CTRL+ALT+2".into(),
        actions: Vec::new(),
    };
    sample_report(&mut f, 1, &status_report());
    f.session.config.play.hotkeys = vec![old.clone(), other.clone()];
    other.name = "Renamed".into();
    assert_eq!(set(&mut f, vec![old.clone(), other.clone()]), [Event::Done]);
    let kept = [old.clone(), other.clone()];
    assert_eq!(hotkeys_without_readings(&f), kept);
    let mut renamed = old.clone();
    renamed.name = "Changed".into();
    let mut rekeyed = old.clone();
    rekeyed.keys = "CTRL+ALT+9".into();
    let mut swapped = old.clone();
    swapped.actions[0] = device_profile(3);
    let mut reordered = old.clone();
    reordered.actions.reverse();
    let mut gaining = other.clone();
    gaining.actions.push(device_profile(3));
    let mut taking = other.clone();
    taking.actions.clone_from(&old.actions);
    let mut namesake = other.clone();
    namesake.name.clone_from(&old.name);
    let mut alias = other.clone();
    alias.name.clone_from(&old.id);
    for hotkeys in [
        vec![old.clone(), alias],
        vec![renamed, other.clone()],
        vec![old.clone(), namesake],
        vec![rekeyed, other.clone()],
        vec![swapped, other.clone()],
        vec![reordered, other.clone()],
        vec![old.clone(), gaining],
        vec![old.clone(), old.clone(), other.clone()],
        vec![taking],
    ] {
        assert!(refused(set(&mut f, hotkeys)));
        assert_eq!(hotkeys_without_readings(&f), kept);
    }
    let press = || Request::PressHotkey {
        hotkey: "Old".into(),
    };
    assert!(f.port.log.is_empty());
    handle(&mut f, press());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
    f.port.log.clear();
    let mut dropped = old.clone();
    dropped.actions.remove(0);
    assert_eq!(
        set(&mut f, vec![dropped.clone(), other.clone()]),
        [Event::Done]
    );
    assert_eq!(hotkeys_without_readings(&f), [dropped, other.clone()]);
    assert!(refused(set(&mut f, vec![old.clone(), other.clone()])));
    handle(&mut f, press());
    assert_eq!(set(&mut f, vec![other.clone()]), [Event::Done]);
    assert!(refused(set(&mut f, vec![old, other])));
    assert!(f.port.log.is_empty());
}

#[test]
fn an_edit_never_hands_a_name_to_a_direct_device_action() {
    fn set(f: &mut Fixture, hotkeys: Vec<Hotkey>) -> Vec<Event> {
        handle(f, Request::SetHotkeys { hotkeys }).reply
    }
    fn press(f: &mut Fixture, text: &str) {
        handle(
            f,
            Request::PressHotkey {
                hotkey: text.into(),
            },
        );
    }
    let hotkey = |id: &str, name: &str, keys: &str, actions: Vec<Deed>| Hotkey {
        reading: String::new(),
        id: id.into(),
        name: name.into(),
        keys: keys.into(),
        actions,
    };
    let refused = |reply: Vec<Event>| matches!(reply.as_slice(), [Event::Failed { .. }]);
    let mut f = fixture();
    sample_report(&mut f, 1, &status_report());
    let plain = hotkey("plain", "Dup", "CTRL+ALT+1", Vec::new());
    let direct = hotkey("direct", "Dup", "CTRL+ALT+2", vec![device_profile(2)]);
    let alias = hotkey("hotkey-9", "Other", "CTRL+ALT+3", Vec::new());
    let aliased = hotkey("aliased", "hotkey-9", "CTRL+ALT+4", vec![device_profile(3)]);
    let kept = vec![
        plain.clone(),
        direct.clone(),
        alias.clone(),
        aliased.clone(),
    ];
    f.session.config.play.hotkeys = kept.clone();
    let mut renamed = plain.clone();
    renamed.name = "Renamed".into();
    let mut rekeyed = alias.clone();
    rekeyed.keys = "CTRL+ALT+9".into();
    for hotkeys in [
        vec![direct.clone(), alias.clone(), aliased.clone()],
        vec![renamed, direct.clone(), alias.clone(), aliased.clone()],
        vec![
            direct.clone(),
            plain.clone(),
            alias.clone(),
            aliased.clone(),
        ],
        vec![plain.clone(), direct.clone(), aliased.clone()],
        vec![plain.clone(), direct.clone(), rekeyed, aliased.clone()],
    ] {
        assert!(refused(set(&mut f, hotkeys)));
        assert_eq!(f.session.config.play.hotkeys, kept);
    }
    press(&mut f, "Dup");
    press(&mut f, "hotkey-9");
    assert!(f.port.log.is_empty());
    let mut dropped = direct;
    dropped.actions.clear();
    let without = vec![dropped.clone(), alias.clone(), aliased.clone()];
    assert_eq!(
        set(&mut f, vec![plain, dropped, alias, aliased]),
        [Event::Done]
    );
    assert_eq!(set(&mut f, without), [Event::Done]);
    press(&mut f, "Dup");
    assert!(f.port.log.is_empty());
    let first = hotkey("first", "Twin", "CTRL+ALT+5", vec![device_profile(2)]);
    let second = hotkey("second", "Twin", "CTRL+ALT+6", vec![device_profile(3)]);
    f.session.config.play.hotkeys = vec![first, second.clone()];
    assert!(refused(set(&mut f, vec![second])));
    press(&mut f, "Twin");
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
}

#[test]
fn the_latest_rule_runs_before_a_waiting_device_write() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[0].actions = vec![device_profile(4)];
    profiles.profiles[1].actions = vec![device_profile(3)];
    profiles.automatic = true;
    profiles.rules = vec![rule_on_load(2)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    f.session.disconnected();
    for (time, load) in [(1, None), (2, Some(8000))] {
        f.session
            .sample(time, None, vec![None, None, load, None], None)
            .unwrap();
    }
    assert_eq!(f.session.active_profile, 2);
    connect_again(&mut f);
    sample_report(&mut f, 3, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
}

#[test]
fn a_lost_reply_does_not_repeat_the_profile_write_on_reconnect() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    connect_again(&mut f);
    let original = f.port.settings.clone();
    f.port.lose_answers = true;
    sample_report(&mut f, 1, &status_report());
    f.port.lose_answers = false;
    f.port.settings = original;
    connect_again(&mut f);
    sample_report(&mut f, 2, &status_report());
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 1);
}

#[test]
fn a_global_profile_does_nothing_again_and_writes_only_what_differs() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(3)];
    profiles.profiles[2].actions = vec![Deed::DeviceProfile {
        profile: 2,
        serial: "99999-00001".into(),
    }];
    profiles.profiles[3].actions = vec![Deed::DeviceProfile {
        profile: 2,
        serial: "12345-00042".into(),
    }];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    sample_report(&mut f, 1, &status_report());
    let switch = |f: &mut Fixture, profile: u8, again: bool| {
        let ask = false;
        handle(
            f,
            Request::SwitchGlobalProfile {
                profile,
                again,
                ask,
            },
        )
    };
    f.port.log.clear();
    switch(&mut f, 2, false);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert_eq!(f.port.log, ["write settings"]);
    f.port.log.clear();
    f.port.looked.clear();
    switch(&mut f, 2, false);
    assert!(f.port.log.is_empty());
    switch(&mut f, 2, true);
    assert!(f.port.log.is_empty());
    switch(&mut f, 3, false);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert!(f.port.log.is_empty());
    assert!(f.port.looked.is_empty(), "{:?}", f.port.looked);
    switch(&mut f, 4, false);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
    assert_eq!(f.port.log, ["write settings"]);
}

fn rule_on_load(profile: u8) -> coldplate_ipc::AutoRule {
    coldplate_ipc::AutoRule {
        profile,
        conditions: vec![coldplate_ipc::RuleCondition::Compare {
            value: "host/cpu/load".into(),
            test: coldplate_ipc::Compare::Greater,
            than: 50.0,
            to: 0.0,
            delay: 0,
            band: 0.0,
            release: 0,
        }],
    }
}

#[test]
fn at_a_start_the_rules_wait_for_a_value_not_yet_read_before_they_load_a_profile() {
    let start = |f: &mut Fixture| {
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[0].actions = vec![device_profile(4)];
        profiles.profiles[1].actions = vec![device_profile(3)];
        profiles.automatic = true;
        profiles.rules = vec![rule_on_load(2)];
        handle(f, Request::SetGlobalProfiles { profiles });
        f.port.log.clear();
    };
    let load = |percent: Option<i64>| vec![None, None, percent, None];

    let mut f = fixture();
    start(&mut f);
    f.session
        .sample(1000, Some(&status_report()), load(None), Some(&mut f.port))
        .unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session
        .sample(
            1001,
            Some(&status_report()),
            load(Some(8000)),
            Some(&mut f.port),
        )
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);

    let mut f = fixture();
    start(&mut f);
    for second in 0..10 {
        f.session
            .sample(
                1000 + second,
                Some(&status_report()),
                load(None),
                Some(&mut f.port),
            )
            .unwrap();
    }
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session
        .sample(1010, Some(&status_report()), load(None), Some(&mut f.port))
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
}

#[test]
fn a_pressed_hotkey_loads_its_device_profile_at_once_only_while_hotkeys_run() {
    let mut f = fixture();
    f.session.config.play.hotkeys.push(Hotkey {
        reading: String::new(),
        id: "test".into(),
        name: "Test".into(),
        keys: String::new(),
        actions: vec![device_profile(2)],
    });
    sample_report(&mut f, 1, &status_report());
    f.port.log.clear();
    let press = |f: &mut Fixture| {
        handle(
            f,
            Request::PressHotkey {
                hotkey: "test".into(),
            },
        )
    };
    f.session.config.service.modules.hotkeys = false;
    assert!(matches!(
        press(&mut f).reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    f.session.config.service.modules.hotkeys = true;
    assert_eq!(press(&mut f).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
}

#[test]
fn the_start_profile_loads_before_an_output_action_of_the_same_sample() {
    let mut f = fixture();
    let profiles = &mut f.session.config.play.profiles.profiles;
    profiles[0].actions = vec![device_profile(3)];
    profiles[1].actions = vec![device_profile(4)];
    let always = graph_of(vec![Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0)]);
    let switching = OutputAction {
        action: Action::SwitchProfile { profile: 2 },
        ..shutting_down("Switch", always)
    };
    assert_eq!(
        handle(
            &mut f,
            Request::SetActions {
                protocol: PROTOCOL,
                actions: vec![switching],
            },
        )
        .reply,
        [Event::Done]
    );
    f.port.writes.clear();
    sample_report(&mut f, 1, &status_report());
    let loaded: Vec<i32> = f
        .port
        .writes
        .iter()
        .filter_map(|write| match write {
            DeviceWrite::Settings(settings) => Some(settings.get(Setting::ActiveProfile)),
            _ => None,
        })
        .collect();
    assert_eq!(loaded, [3, 4]);
}

#[test]
fn the_rules_act_after_the_output_actions_of_the_same_sample() {
    let mut f = fixture();
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![boost()],
        },
    );
    link_fan1_to_boost(&mut f);
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![Deed::Press {
        input: "boost".into(),
        control: "high".into(),
    }];
    profiles.automatic = true;
    profiles.rules = vec![rule_on_load(2)];
    assert_eq!(
        handle(&mut f, Request::SetGlobalProfiles { profiles }).reply,
        [Event::Done]
    );
    let always = graph_of(vec![Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0)]);
    let lower = OutputAction {
        action: Action::SetInput {
            input: "boost".into(),
            value: 30.0,
            control: String::new(),
        },
        active: false,
        ..shutting_down("Lower", always)
    };
    assert_eq!(
        handle(
            &mut f,
            Request::SetActions {
                protocol: PROTOCOL,
                actions: vec![lower],
            },
        )
        .reply,
        [Event::Done]
    );
    let load = |percent| vec![None, None, Some(percent), None];
    assert_eq!(fan1_offset_sent(&mut f, 1, load(1000)), Some(1000));
    f.session.config.play.actions[0].active = true;
    assert_eq!(fan1_offset_sent(&mut f, 2, load(8000)), Some(1000));
    assert_eq!(f.session.active_profile, 2);
    assert_eq!(fan1_offset_sent(&mut f, 3, load(8000)), Some(5000));
}

#[test]
fn the_start_profile_is_checked_for_alarms_against_the_status_of_its_own_sample() {
    for (water, warned) in [(3400, false), (6000, true)] {
        let mut f = fixture();
        let sensor = TemperatureSensor::from_number(1).unwrap();
        let mut stored = f.port.settings.clone();
        stored.set(Setting::SignalOutput, 2).unwrap();
        stored.set(Setting::TemperatureAlarm(sensor), 1).unwrap();
        stored
            .set(Setting::TemperatureAlarmLimit(sensor), 5000)
            .unwrap();
        let device = f.session.device.as_ref().unwrap();
        device.profiles.save(3, stored.as_report()).unwrap();
        f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
        sample_report(&mut f, 1, &status_with_water(water));
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::SignalOutput), 2);
        let warning = f
            .done
            .borrow()
            .iter()
            .any(|done| done.contains("from profile-alarms"));
        assert_eq!(warning, warned, "{water}: {:?}", f.done.borrow());
    }
}

#[test]
fn readback_a_lost_pending_profile_reply_is_shown_and_never_saved() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
    choose_away(&mut f, 2, false);
    connect_again(&mut f);
    f.port.lose_answers = true;
    let events = sample_report(&mut f, 1, &status_report());
    f.port.lose_answers = false;
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::OctoSaveHeld { held: true }))
    );
    assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
    sample_report(&mut f, 2, &status_report());
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_service_that_hands_over_keeps_a_rule_through_its_delay_and_hysteresis() {
    for on_virtual in [false, true] {
        keeps_a_rule_over_a_hand_over(on_virtual);
    }
}

fn keeps_a_rule_over_a_hand_over(on_virtual: bool) {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[0].actions = vec![device_profile(4)];
    profiles.profiles[1].actions = vec![device_profile(3)];
    profiles.automatic = true;
    let mut rule = rule_on_load(2);
    if let coldplate_ipc::RuleCondition::Compare {
        value, delay, band, ..
    } = &mut rule.conditions[0]
    {
        *delay = 60;
        *band = 20.0;
        if on_virtual {
            *value = "host/virtual/water".into();
        }
    }
    let mut source = reading(2, "host/cpu/load");
    if let Kind::Source { fallback, .. } = &mut source.kind {
        *fallback = 0.0;
    }
    let sensors = vec![VirtualSensor {
        id: "water".into(),
        name: "Water".into(),
        active: true,
        unit: Unit::Percent,
        keep: false,
        graph: graph_of(vec![source]),
    }];
    profiles.rules = vec![rule];
    let mut config = f.session.config.clone();
    config.play.profiles = profiles.clone();
    config.play.sensors = sensors.clone();
    handle(
        &mut f,
        Request::SetVirtualSensors {
            sensors,
            protocol: PROTOCOL,
        },
    );
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    let sample = |f: &mut Fixture, time, load| {
        f.session
            .sample(
                time,
                Some(&status_report()),
                vec![None, None, load, None],
                Some(&mut f.port),
            )
            .unwrap();
    };
    for (time, load) in [(1, 8000), (61, 8000), (62, 4000)] {
        sample(&mut f, time, Some(load));
    }
    assert_eq!(f.session.active_profile, 2);
    f.session.carry_over();
    f.session.finish(Some(&mut f.port));
    f.port.log.clear();

    f.session = Session::new(
        config,
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer {
            done: Rc::clone(&f.done),
        }),
    );
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session.started();
    for (time, load) in [(63, None), (64, None), (65, Some(4000)), (80, Some(4000))] {
        sample(&mut f, time, load);
        assert_eq!(f.session.active_profile, 2, "at {time}");
    }
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    sample(&mut f, 81, Some(2000));
    assert_eq!(f.session.active_profile, 1);
}

fn on_quadro(profile: u8) -> Deed {
    Deed::DeviceProfile {
        profile,
        serial: "quadro/00001-00002".into(),
    }
}

fn lines(f: &Fixture, text: &str) -> usize {
    super::copies::logged(f).matches(text).count()
}

fn waits_for_quadro(f: &Fixture) -> bool {
    f.session.profile_status().waiting_for_quadro
}

fn step(f: &mut Fixture, bench: &mut crate::quadro::tests::Bench, now: Instant) -> Vec<Event> {
    let (watch, folders) = (&mut bench.watch, &bench.folders);
    let changed = watch.profiles_loaded(&mut f.session, folders, now);
    watch.load_profiles(&mut f.session, folders, now);
    changed
}

#[test]
fn a_start_profile_reads_the_quadro_after_its_first_status_and_loads_once() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[0].actions = vec![on_quadro(3)];
    assert_eq!(f.session.start_profile, Some(1));
    let mut bench = crate::quadro::tests::Bench::new();
    bench.silent();
    let now = f.start;
    step(&mut f, &mut bench, now);
    sample_report(&mut f, 1, &status_report());
    assert_eq!(f.session.active_profile, 1);
    for _ in 0..3 {
        step(&mut f, &mut bench, now);
        assert!(bench.idle(), "no reading has come yet");
    }
    assert_eq!(f.session.quadros_to_load().len(), 1);
    assert!(waits_for_quadro(&f));
    let told = f.session.profile_status().notice(1).unwrap();
    assert!(told.contains("waiting for its QUADRO"), "{told}");

    bench.sends_readings();
    step(&mut f, &mut bench, now);
    assert!(!bench.idle());
    assert_eq!(bench.loading(), None, "it reads first");
    bench.read();
    let before = f.session.profile_status();
    step(&mut f, &mut bench, now);
    assert!(!waits_for_quadro(&f));
    let news = f.session.profile_news(before);
    assert!(
        matches!(&news[..], [Event::GlobalProfiles { status, .. }] if status.notice(1).is_none()),
        "{news:?}"
    );
    assert_eq!(f.session.profile_news(f.session.profile_status()), []);
    assert_eq!(
        bench.change(),
        [1, 3].map(crate::quadro::tests::Bench::bytes)
    );
    bench.wrote();
    assert_eq!(step(&mut f, &mut bench, now).len(), 1);
    assert_eq!(lines(&f, "is on profile 3"), 1);
    for time in 2..5 {
        sample_report(&mut f, time, &status_report());
        assert_eq!(step(&mut f, &mut bench, now), []);
        assert!(bench.idle(), "loaded once");
    }
}

#[test]
fn a_hotkey_reaches_a_quadro_through_a_global_profile_only() {
    let mut f = fixture();
    let quiet = &mut f.session.config.play.profiles.profiles[1];
    quiet.actions = vec![on_quadro(2)];
    let hotkey = |name: &str, deed| Hotkey {
        reading: String::new(),
        id: name.into(),
        name: name.into(),
        keys: String::new(),
        actions: vec![deed],
    };
    let direct = hotkey("direct", on_quadro(3));
    let global = hotkey("global", Deed::GlobalProfile { profile: 2 });
    let set = |hotkeys| Request::SetHotkeys { hotkeys };
    let failed = |reply: Vec<Event>| matches!(reply.as_slice(), [Event::Failed { .. }]);
    assert!(failed(handle(&mut f, set(vec![direct.clone()])).reply));
    assert_eq!(
        handle(&mut f, set(vec![global])).reply,
        [Event::Done],
        "as for an OCTO"
    );
    // A settings file someone edited.
    f.session.config.play.hotkeys.push(direct);
    let press = |f: &mut Fixture, hotkey: &str| {
        let hotkey = hotkey.into();
        handle(f, Request::PressHotkey { hotkey }).reply
    };
    let mut bench = crate::quadro::tests::Bench::new();
    for ready in [true, false] {
        if !ready {
            bench.silent();
        }
        let now = f.start;
        let reply = press(&mut f, "direct");
        assert!(
            matches!(reply.as_slice(), [Event::Failed { message }] if message.contains("Let it choose a global profile")),
            "{reply:?}"
        );
        step(&mut f, &mut bench, now);
        assert!(bench.idle(), "nothing waits after a direct action");
    }
    assert_eq!(press(&mut f, "global"), [Event::Done]);
    let now = f.start;
    step(&mut f, &mut bench, now);
    assert!(bench.idle());
    bench.sends_readings();
    step(&mut f, &mut bench, now);
    bench.read();
    step(&mut f, &mut bench, now);
    assert_eq!(bench.loading(), Some(2));
}

#[test]
fn a_global_profile_loads_a_quadro_profile_once_the_quadro_sends_readings() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[0].actions = vec![on_quadro(2)];
    profiles.profiles[1].actions = vec![on_quadro(3), device_profile(2)];
    let set = |profiles| Request::SetGlobalProfiles { profiles };
    assert_eq!(handle(&mut f, set(profiles.clone())).reply, [Event::Done]);
    choose_away(&mut f, 1, false);
    assert!(!f.session.profile_status().waiting_for_octo);

    let now = f.start;
    let mut absent = crate::quadro::Watch::default();
    let mut bench = crate::quadro::tests::Bench::new();
    absent.load_profiles(&mut f.session, &bench.folders, now);
    absent.load_profiles(&mut f.session, &bench.folders, now);
    assert_eq!(lines(&f, "is waiting for QUADRO"), 1);

    assert_eq!(step(&mut f, &mut bench, now), []);
    bench.end();
    step(&mut f, &mut bench, now);
    assert_eq!(bench.loading(), None, "the read failed, so nothing is sent");
    let later = now + Duration::from_secs(3);
    step(&mut f, &mut bench, later);
    choose_away(&mut f, 2, false);
    bench.read();
    step(&mut f, &mut bench, later);
    assert_eq!(bench.loading(), Some(3), "the profile that is active now");
    assert!(f.session.quadros_to_load().is_empty());
    assert!(f.session.profile_status().waiting_for_octo && !waits_for_quadro(&f));
    bench.end();
    let again = Event::ReadAgain {
        serial: "00001-00002".into(),
    };
    assert_eq!(step(&mut f, &mut bench, later), [again]);
    assert_eq!(lines(&f, "Could not confirm profile 3"), 1);
    assert!(f.port.log.is_empty(), "the OCTO got nothing");
}

#[test]
fn a_quadro_profile_that_waits_is_dropped_by_another_choice_and_blocked_by_safe_mode() {
    let mut f = fixture();
    let profiles = &mut f.session.config.play.profiles.profiles;
    profiles[0].actions = vec![on_quadro(2)];
    profiles[1].actions = Vec::new();
    let waiting = |f: &Fixture| f.session.quadros_to_load().len();
    choose_away(&mut f, 1, false);
    assert_eq!(waiting(&f), 1);
    f.session.config.service.maintenance = true;
    assert_eq!(waiting(&f), 0);
    f.session.config.service.maintenance = false;
    for block in [
        |f: &mut Fixture, on| f.session.config.service.safe_mode = on,
        |f: &mut Fixture, on: bool| f.session.config.service.monitor.quadro = !on,
    ] {
        block(&mut f, true);
        assert_eq!(waiting(&f), 0);
        assert_eq!(f.session.quadro_profile("00001-00002"), None);
        block(&mut f, false);
        assert_eq!(waiting(&f), 1);
    }
    f.session.stand_by(true);
    assert_eq!(waiting(&f), 0);
    assert!(waits_for_quadro(&f), "it loads after standby");
    f.session.stand_by(false);
    assert_eq!(f.session.quadro_profile("00001-00002"), Some(2));
    f.session.quadro_profile_chosen("00001-00002");
    assert_eq!(waiting(&f), 0, "chosen by hand");
    assert!(!waits_for_quadro(&f));
    choose_away(&mut f, 1, true);
    assert_eq!(waiting(&f), 1);
    choose_away(&mut f, 2, false);
    assert_eq!(waiting(&f), 0);
    choose_away(&mut f, 1, false);
    assert!(waits_for_quadro(&f));
    f.session.config.service.monitor.quadro = false;
    assert!(!waits_for_quadro(&f), "switched off");
    choose_away(&mut f, 2, false);
    choose_away(&mut f, 1, false);
    assert_eq!(waiting(&f), 0);
}

#[test]
fn an_action_names_a_quadro_by_a_serial_number_that_can_exist() {
    let mut f = fixture();
    for (serial, taken) in [
        ("quadro/00001-00002", true),
        ("quadro/", false),
        ("quadro/../x", false),
        ("quadro/abc", false),
        ("quadro/99999-99999", false),
        ("quadro/1-2", false),
        ("quadro/00001-00002-00003", false),
        ("quadro/+0001-00002", false),
        ("other/00001-00002", false),
    ] {
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[0].actions = vec![Deed::DeviceProfile {
            profile: 1,
            serial: serial.into(),
        }];
        let reply = handle(&mut f, Request::SetGlobalProfiles { profiles }).reply;
        assert_eq!(reply == [Event::Done], taken, "{serial}");
    }
}
