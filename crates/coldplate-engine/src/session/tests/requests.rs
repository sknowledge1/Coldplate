use coldplate_ipc::{AccountKind, Accounts};

use super::*;

#[test]
fn a_bad_request_is_refused_and_nothing_reaches_the_device() {
    let mut f = fixture();
    for request in [
        set("fan8.power", 10_001),
        Request::SetSettings {
            changes: vec![
                SettingChange {
                    name: "fan8.power".into(),
                    value: 500,
                },
                SettingChange {
                    name: "fan8.mode".into(),
                    value: 99,
                },
            ],
        },
        Request::WriteSettings {
            report: "0300".into(),
        },
        Request::SwitchProfile {
            profile: 5,
            alarm_now: false,
            put_back: None,
        },
    ] {
        let outcome = f
            .session
            .handle(request.clone(), Some(&mut f.port), f.start);
        assert!(
            matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
            "{request:?} was not refused"
        );
    }
    assert!(f.port.log.is_empty());
    assert_eq!(fan8_power(&f.port), 0);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(
        f.port.log.is_empty(),
        "a refused request must not lead to a save"
    );
}

#[test]
fn an_output_that_was_a_pump_by_its_name_stays_one_when_it_is_renamed() {
    let mut f = fixture();
    let rename = |f: &mut Fixture, name: &str| {
        let request = Request::SetName {
            slot: "fan8".into(),
            name: name.into(),
        };
        f.session.handle(request, Some(&mut f.port), f.start)
    };
    let marked = |outcome: &Outcome| {
        outcome.broadcast.iter().find_map(|event| match event {
            Event::PumpMarks { marks } => Some(marks[7]),
            _ => None,
        })
    };
    let outcome = rename(&mut f, "Loop pump");
    assert_eq!(marked(&outcome), Some(Some(true)));
    assert_eq!(f.port.log, ["write names", "save"]);
    assert_eq!(
        f.port
            .names
            .get(NameSlot::Fan(Fan::from_number(8).unwrap())),
        "Loop pump"
    );
    let outcome = rename(&mut f, "Loop");
    assert_eq!(marked(&outcome), None, "the mark stays as it is");
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write names", "save", "write names", "save"]);
}

#[test]
fn a_failed_query_prevents_manual_and_scheduled_profile_writes() {
    let mut f = fixture();
    f.port.fail_reads = true;
    let profile = if f.port.settings.get(Setting::ActiveProfile) == 1 {
        2
    } else {
        1
    };
    let request = Request::SwitchProfile {
        profile,
        alarm_now: false,
        put_back: None,
    };
    let outcome = handle(&mut f, request);
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(profile)];
    sample_report(&mut f, 1, &status_report());
    assert_eq!(f.port.looked.iter().filter(|s| *s == "query").count(), 2);
    assert!(f.port.log.is_empty());
}

#[test]
fn choosing_the_profile_the_device_is_in_writes_nothing_and_keeps_unsaved_changes() {
    let mut f = fixture();
    let active = u8::try_from(f.port.settings.get(Setting::ActiveProfile)).unwrap();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    f.port.log.clear();

    f.session.handle(
        Request::SwitchProfile {
            profile: active,
            alarm_now: false,
            put_back: None,
        },
        Some(&mut f.port),
        f.start + SAVE_DELAY,
    );
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 3)
        .unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(fan8_power(&f.port), 500);
}

fn copy_fan8(f: &mut Fixture, confirmed: bool) -> Outcome {
    handle(f, Request::CopyFanToProfiles { fan: 8, confirmed })
}

#[test]
fn a_fan_copied_into_the_other_profiles_is_written_at_the_next_switch_and_nothing_else() {
    let mut f = fixture();
    let mut expected = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 700));
    handle(&mut f, set("fan3.power", 400));
    copy_fan8(&mut f, true);

    switch_to(&mut f, 2);
    expected.set(Setting::ActiveProfile, 2).unwrap();
    expected
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 700)
        .unwrap();
    assert_eq!(f.port.settings, expected);
}

#[test]
fn a_copy_that_lowers_a_pump_stores_nothing_unless_confirmed() {
    let mut f = fixture();
    let fan8 = Fan::from_number(8).unwrap();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    confirmed_set(&mut f, "fan7.mode", i32::from(FanMode::Follows(fan8)));
    confirmed_set(&mut f, "fan8.power", 5000);
    for profile in 2..=4 {
        handle(&mut f, Request::SaveProfile { profile });
    }
    confirmed_set(&mut f, "fan8.power", 2000);

    let outcome = copy_fan8(&mut f, false);
    let Some(Event::FanCopy {
        lowered,
        stored: false,
        ..
    }) = outcome.reply.first()
    else {
        panic!("expected a warning before copying a lower pump speed");
    };
    let first = &lowered[0];
    assert!(first.pump && first.fan == 7, "{lowered:?}");
    assert_eq!((first.lowest, first.kept), (2000, 5000));
    switch_to(&mut f, 2);
    assert_eq!(fan8_power(&f.port), 5000, "nothing was stored");
}

fn subscribed_octo(f: &mut Fixture, client: u64) -> Request {
    from_client(f, client, Request::Subscribe)
        .into_iter()
        .find_map(|event| {
            if let Event::Device {
                connection,
                device: Some(info),
            } = event
            {
                Some(Request::UseOcto {
                    connection,
                    serial: Some(info.serial),
                })
            } else {
                None
            }
        })
        .unwrap()
}

#[test]
fn an_octo_edit_needs_the_connection_seen_by_that_client() {
    for serial in ["12345-00042", "12345-00099"] {
        let mut f = fixture();
        let original = subscribed_octo(&mut f, 1);
        assert_eq!(subscribed_octo(&mut f, 2), original);
        let name = Request::SetName {
            slot: "fan8".into(),
            name: "Rear".into(),
        };
        f.session
            .connected(
                &mut f.port,
                DeviceInfo {
                    serial: serial.into(),
                    ..octo()
                },
            )
            .unwrap();

        let fresh = subscribed_octo(&mut f, 1);
        let wrong = Request::UseOcto {
            connection: f.session.octo_connection,
            serial: Some("12345-00077".into()),
        };
        for request in [name.clone(), original, name.clone(), wrong, name.clone()] {
            assert!(matches!(
                from_client(&mut f, 1, request).as_slice(),
                [Event::Failed { .. }]
            ));
        }
        assert_eq!(from_client(&mut f, 1, fresh), [Event::Done]);
        assert!(matches!(
            from_client(&mut f, 2, name.clone()).as_slice(),
            [Event::Failed { .. }]
        ));
        assert!(f.port.log.is_empty());
        assert_eq!(from_client(&mut f, 1, name), [Event::Done]);
        assert_eq!(f.port.log, ["write names", "save"]);
    }
}

#[test]
fn a_client_waiting_for_its_first_octo_can_write_only_to_that_connection() {
    let mut f = fixture();
    f.session.disconnected();
    from_client(&mut f, 1, Request::Subscribe);
    f.session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(
        from_client(&mut f, 1, set("fan8.power", 500)),
        [Event::Done]
    );
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    assert!(matches!(
        from_client(&mut f, 1, set("fan8.power", 800)).as_slice(),
        [Event::Failed { .. }]
    ));
    assert_eq!(fan8_power(&f.port), 500);
    assert_eq!(
        from_client(&mut f, 2, set("fan8.power", 800)),
        [Event::Done]
    );
    assert_eq!(fan8_power(&f.port), 800);
}

#[test]
fn queued_edits_expire_even_when_the_same_octo_reopens_with_identical_reports() {
    let mut f = fixture();
    let rename = reviewed(
        &f,
        Change::Rename {
            changes: vec![("fan8".into(), "Rear".into())],
        },
    );
    let queued = f.start;
    f.session.connected(&mut f.port, octo()).unwrap();
    let now = Instant::now();
    for request in [rename.clone(), set("fan8.power", 500)] {
        let refused = f
            .session
            .handle_from(1, request, Some(&mut f.port), Some(queued), now);
        assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
    }
    f.session.tick(Some(&mut f.port), now + SAVE_DELAY).unwrap();
    assert!(f.port.log.is_empty());

    let fresh = now + SAVE_DELAY;
    let done = f
        .session
        .handle_from(1, rename, Some(&mut f.port), Some(fresh), fresh);
    assert!(done.reply.contains(&Event::Done));
    assert_eq!(f.port.log, ["write names", "save"]);
}

#[test]
fn a_queued_sensor_feed_cannot_follow_a_disconnect() {
    let mut f = fixture();
    let feed = Request::SetSoftwareSensor {
        sensor: 1,
        source: Some("hwmon/cpu/temp1".into()),
        confirmed: false,
    };
    f.session.disconnected();
    let refused = f
        .session
        .handle_from(1, feed.clone(), None, Some(f.start), Instant::now());
    assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
    assert!(f.session.config.software_sensors[0].is_none());

    let queued = Instant::now();
    let mut other = FakePort::new();
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    f.session.connected(&mut other, second).unwrap();
    let now = Instant::now();
    let refused = f
        .session
        .handle_from(1, feed.clone(), Some(&mut other), Some(queued), now);
    assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
    assert!(f.session.config.software_sensors[0].is_none());
    assert!(other.log.is_empty());

    let done = f
        .session
        .handle_from(1, feed, Some(&mut other), Some(now), now);
    assert!(done.reply.contains(&Event::Done));
    assert_eq!(other.log, ["write names", "save"]);
}

#[test]
fn a_whole_settings_write_drops_a_waiting_device_profile_and_a_change_keeps_it() {
    let fan8 = Setting::PowerPreset(Fan::from_number(8).unwrap());
    for (whole, switched) in [(true, false), (false, true)] {
        let mut f = fixture();
        sample_report(&mut f, 1, &status_report());
        let mut stored = f.port.settings.clone();
        stored.set(fan8, 700).unwrap();
        let device = f.session.device.as_ref().unwrap();
        device.profiles.save(3, stored.as_report()).unwrap();
        f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
        f.session.pending_profiles.insert(String::new());
        let mut next = f.port.settings.clone();
        next.set(fan8, 500).unwrap();
        let request = if whole {
            Request::WriteSettings {
                report: hex::encode(next.as_report()),
            }
        } else {
            set("fan8.power", 500)
        };
        f.port.log.clear();
        assert!(handle(&mut f, request).reply.contains(&Event::Done));
        sample_report(&mut f, 2, &status_report());
        let written = if switched { 2 } else { 1 };
        assert_eq!(f.port.log.len(), written, "{whole}: {:?}", f.port.log);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile) == 3, switched);
        assert_eq!(fan8_power(&f.port), if switched { 700 } else { 500 });
    }
}

#[test]
fn a_failed_automatic_pump_mark_warns_and_retries_on_reconnect() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
    let slot = NameSlot::Fan(fan);
    f.port.names.set(slot, "Loop pump").unwrap();
    fs::create_dir_all(&f.config_path).unwrap();
    let events = connect_again(&mut f);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::PumpMarks { marks } if marks[7].is_none()))
    );
    assert_eq!(
        f.session
            .reaching_pumps(f.session.device.as_ref().unwrap(), &[fan]),
        [(fan, fan)]
    );
    let rename = Request::SetName {
        slot: "fan8".into(),
        name: "Loop".into(),
    };
    assert!(matches!(
        handle(&mut f, rename.clone()).reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert_eq!(f.port.names.get(slot), "Loop pump");
    assert!(f.port.log.is_empty());
    let warning = |s: &str| {
        s.contains("Warning")
            && s.contains("output 8")
            && s.contains("…042")
            && !s.contains("12345-00042")
            && s.contains("name")
    };
    assert!(
        f.done
            .borrow()
            .iter()
            .any(|s| s.contains("stays") && warning(s)),
        "{:?}",
        f.done.borrow()
    );
    assert!(
        copies::logged(&f)
            .lines()
            .any(|s| warning(s) && s.contains("engine.toml"))
    );

    fs::remove_dir(&f.config_path).unwrap();
    f.done.borrow_mut().clear();
    connect_again(&mut f);
    assert_eq!(f.session.pump_mark_list()[7], Some(true));
    assert_eq!(handle(&mut f, rename).reply, [Event::Done]);
    f.session = Session::new(
        Config::load(&f.config_path).unwrap(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer {
            done: Rc::clone(&f.done),
        }),
    );
    f.session.connected(&mut f.port, octo()).unwrap();
    assert_eq!(f.port.names.get(slot), "Loop");
    assert_eq!(f.session.pump_mark_list()[7], Some(true));
    assert!(!f.done.borrow().iter().any(|s| warning(s)));
}

#[test]
fn one_warning_lists_only_the_automatic_pump_marks_that_failed() {
    let mut f = fixture();
    f.session
        .config
        .pump_marks
        .entry(octo().serial)
        .or_default()
        .insert(7, false);
    for number in [2, 7, 8] {
        let slot = NameSlot::Fan(Fan::from_number(number).unwrap());
        f.port.names.set(slot, "Pump").unwrap();
    }
    fs::create_dir_all(&f.config_path).unwrap();
    connect_again(&mut f);
    let done = f.done.borrow();
    let notes: Vec<_> = done.iter().filter(|s| s.contains("Warning")).collect();
    assert_eq!(notes.len(), 1, "{done:?}");
    assert!(notes[0].contains("outputs 2, 8"), "{notes:?}");
    assert_eq!(f.session.pump_mark_list()[6], Some(false));
    assert!(f.port.log.is_empty());
}

#[test]
fn unreviewed_settings_cannot_stop_an_output_marked_after_the_edit_was_prepared() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
    f.port
        .settings
        .set(Setting::PowerPreset(fan), 3700)
        .unwrap();
    connect_again(&mut f);
    let edit = set("fan8.power", 0);
    let mark = Request::MarkPump {
        fan: 8,
        pump: Some(true),
    };
    assert_eq!(handle(&mut f, mark).reply, [Event::Done]);
    assert_eq!(f.session.pump_mark_list()[7], Some(true));
    f.port.log.clear();
    let outcome = handle(&mut f, edit);
    assert!(
        matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
        "{:?} {:?} power {}",
        outcome.reply,
        f.port.log,
        fan8_power(&f.port)
    );
    assert_eq!(fan8_power(&f.port), 3700);
    assert!(f.port.log.is_empty());
}

#[test]
fn unreviewed_settings_cannot_arm_the_signal_output_without_a_reading() {
    let mut f = fixture();
    let mut proposed = f.port.settings.clone();
    proposed.set(Setting::SignalOutput, 3).unwrap();
    assert!(
        !coldplate_proto::octo::alarms_raised_at_once(&f.port.settings, &proposed, None).is_empty()
    );
    let outcome = handle(&mut f, set("alarm.signal-output", 3));
    assert!(
        matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
        "{:?} {:?} signal {}",
        outcome.reply,
        f.port.log,
        f.port.settings.get(Setting::SignalOutput)
    );
    assert!(f.port.log.is_empty());
}

#[test]
fn unreviewed_settings_report_cannot_change_a_pump_leader() {
    let mut f = fixture();
    let pump = Fan::from_number(7).unwrap();
    let leader = Fan::from_number(8).unwrap();
    f.port
        .settings
        .set_mode(pump, FanMode::Follows(leader))
        .unwrap();
    f.port
        .settings
        .set(Setting::PowerPreset(leader), 3700)
        .unwrap();
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
    connect_again(&mut f);
    let mut next = f.port.settings.clone();
    next.set(Setting::PowerPreset(leader), 0).unwrap();
    let request = Request::WriteSettings {
        report: hex::encode(next.as_report()),
    };
    f.port.log.clear();
    let outcome = handle(&mut f, request);
    assert!(
        matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
        "{:?} {:?} power {}",
        outcome.reply,
        f.port.log,
        fan8_power(&f.port)
    );
    assert!(f.port.log.is_empty());
}

#[test]
fn starting_a_pump_through_its_leader_needs_both_answers_for_the_same_edit() {
    let mut f = fixture();
    let pump = pump();
    let leader = Fan::from_number(8).unwrap();
    f.port
        .settings
        .set_mode(pump, FanMode::Follows(leader))
        .unwrap();
    f.port
        .settings
        .set(Setting::FanSpeedAlarm(pump), 1)
        .unwrap();
    f.port.settings.set(Setting::SignalOutput, 1).unwrap();
    f.port.names.set(NameSlot::Fan(pump), "Pump").unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    f.port.log.clear();

    let request = |f: &Fixture| {
        reviewed_edit(
            f,
            vec![SettingChange {
                name: "fan8.power".into(),
                value: 5000,
            }],
        )
    };
    let mut pump_only = request(&f);
    let mut alarm_only = request(&f);
    let mut changed = request(&f);
    if let Request::EditOcto { review, .. } = &mut pump_only {
        assert_eq!(review.pumps, [7]);
        assert!(!review.alarms.is_empty());
        review.alarms.clear();
    }
    if let Request::EditOcto { review, .. } = &mut alarm_only {
        review.pumps.clear();
    }
    if let Request::EditOcto { changes, .. } = &mut changed {
        changes[0].value = 3500;
    }
    for edit in [pump_only, alarm_only, changed] {
        assert!(matches!(
            handle(&mut f, edit).reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }
    let Request::EditOcto { changes, review } = request(&f) else {
        unreachable!()
    };
    let unasked = review.unasked(changes);
    assert!(matches!(
        handle(&mut f, unasked).reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty());
    let confirmed = request(&f);
    assert_eq!(handle(&mut f, confirmed).reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 5000);
    assert_eq!(f.port.log, ["write settings"]);
}

fn two_accounts_with_an_alarm_each() -> Fixture {
    let mut f = fixture();
    let accounts = Accounts {
        mail: vec![MailAccount {
            name: "mail".into(),
            server: "mail.example.org".into(),
            password: "correct horse".into(),
            ..MailAccount::default()
        }],
        mqtt: vec![MqttAccount {
            name: "mqtt".into(),
            server: "broker.example.org".into(),
            password: "battery staple".into(),
            ..MqttAccount::default()
        }],
        ..Accounts::default()
    };
    accounts_shown(&mut f, accounts);
    let never = graph_of(vec![Block::new(2, Kind::Constant { value: 0.0 }, 0.0, 0.0)]);
    let mail = OutputAction {
        action: Action::Email {
            account: "mail".into(),
            to: "me@example.org".into(),
            to_name: String::new(),
            subject: "Water too warm".into(),
            text: String::new(),
            data: Vec::new(),
        },
        ..shutting_down("Mail me", never)
    };
    let mqtt = OutputAction {
        name: "Publish".into(),
        action: Action::Mqtt {
            account: "mqtt".into(),
            topic: "alarm".into(),
            payload: "Water too warm".into(),
            retain: false,
            form: Default::default(),
            data: Vec::new(),
        },
        ..mail.clone()
    };
    let actions = vec![mail, mqtt];
    let reply = handle(
        &mut f,
        Request::SetActions {
            actions,
            protocol: PROTOCOL,
        },
    )
    .reply;
    assert_eq!(reply, [Event::Done]);
    f
}

fn accounts_shown(f: &mut Fixture, accounts: Accounts) -> Vec<Event> {
    let outcome = handle(f, Request::SetAccounts { accounts });
    assert_eq!(outcome.reply, [Event::Done]);
    outcome.broadcast
}

fn sent_by_hand(f: &mut Fixture) -> Vec<String> {
    f.done.borrow_mut().clear();
    for index in [0, 1] {
        handle(f, Request::RunAction { index });
    }
    f.done.borrow().clone()
}

#[test]
fn a_renamed_account_keeps_its_password_and_its_alarm_messages() {
    let mut f = two_accounts_with_an_alarm_each();
    let sent = [
        "mail via mail.example.org: Water too warm",
        "mqtt via broker.example.org alarm",
    ];
    assert_eq!(sent_by_hand(&mut f), sent);

    let mut seen = f.session.config.accounts.without_passwords();
    seen.mail[0].name = "Home mail".into();
    let events = accounts_shown(&mut f, seen.clone());
    assert!(matches!(
        events.as_slice(),
        [Event::Accounts { .. }, Event::Actions { .. }]
    ));
    seen.mqtt[0].name = "Home broker".into();
    accounts_shown(&mut f, seen);

    let stored = Config::load(&f.config_path).unwrap().accounts;
    assert_eq!(stored.mail[0].name, "Home mail");
    assert_eq!(stored.mail[0].password, "correct horse");
    assert_eq!(stored.mqtt[0].name, "Home broker");
    assert_eq!(stored.mqtt[0].password, "battery staple");
    assert_eq!(sent_by_hand(&mut f), sent);
}

#[test]
fn a_changed_server_or_user_name_forgets_the_password_until_it_is_entered_again() {
    let mut f = two_accounts_with_an_alarm_each();
    let mut seen = f.session.config.accounts.without_passwords();
    seen.mail[0].user = "me".into();
    seen.mqtt[0].user = "me".into();
    accounts_shown(&mut f, seen.clone());
    let stored = |f: &Fixture| Config::load(&f.config_path).unwrap().accounts;
    assert_eq!(stored(&f).mail[0].password, "correct horse");

    seen.mail[0].server = "mail.example.com".into();
    seen.mqtt[0].user = "you".into();
    let events = accounts_shown(&mut f, seen.clone());
    let [Event::Accounts { accounts: shown }] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert!(shown.mail[0].password_forgotten && shown.mqtt[0].password_forgotten);
    seen.mail[0].name = "Work".into();
    accounts_shown(&mut f, seen.clone());
    seen.mail[0].server = "mail.example.org".into();
    accounts_shown(&mut f, seen.clone());
    for (password, forgotten) in [
        (
            &stored(&f).mail[0].password,
            stored(&f).mail[0].password_forgotten,
        ),
        (
            &stored(&f).mqtt[0].password,
            stored(&f).mqtt[0].password_forgotten,
        ),
    ] {
        assert_eq!((password.as_str(), forgotten), ("", true));
    }

    seen.mail[0].password = "new horse".into();
    accounts_shown(&mut f, seen);
    let mail = &stored(&f).mail[0];
    assert_eq!(
        (mail.password.as_str(), mail.password_forgotten),
        ("new horse", false)
    );
}

#[test]
fn a_new_account_never_gets_a_name_an_action_still_uses() {
    let f = two_accounts_with_an_alarm_each();
    let actions = &f.session.config.play.actions;
    let mut accounts = Accounts::default();
    for kind in [AccountKind::Mail, AccountKind::Mqtt] {
        let stem = accounts.unused_name(kind, &[]);
        assert_eq!(accounts.unused_name(kind, actions), format!("{stem}-2"));
    }
    accounts.mail.push(MailAccount {
        name: "mail-2".into(),
        ..MailAccount::default()
    });
    assert_eq!(accounts.unused_name(AccountKind::Mail, actions), "mail-3");
}

#[test]
fn another_account_in_the_place_of_a_removed_one_gets_no_password() {
    let mut f = two_accounts_with_an_alarm_each();
    let mut seen = f.session.config.accounts.without_passwords();
    seen.mail[0].name = "Work".into();
    seen.mail[0].server = "mail.example.com".into();
    accounts_shown(&mut f, seen);
    assert!(f.session.config.accounts.mail[0].password.is_empty());
    assert_eq!(sent_by_hand(&mut f), ["mqtt via broker.example.org alarm"]);
}

#[test]
fn a_sensor_offset_that_moves_a_pump_needs_an_answer() {
    let mut f = fixture();
    let sensors: Vec<TemperatureSensor> = TemperatureSensor::all().collect();
    let leader = Fan::from_number(8).unwrap();
    let settings = &mut f.port.settings;
    settings.set_mode(pump(), FanMode::Follows(leader)).unwrap();
    settings.set_mode(leader, FanMode::Curve).unwrap();
    settings.set(Setting::Source(leader), 0).unwrap();
    let other = Fan::from_number(1).unwrap();
    settings.set_mode(other, FanMode::Curve).unwrap();
    settings.set(Setting::Source(other), 1).unwrap();
    connect_again(&mut f);
    let marked = handle(
        &mut f,
        Request::MarkPump {
            fan: 7,
            pump: Some(true),
        },
    );
    assert_eq!(marked.reply.last(), Some(&Event::Done));
    sample_report(&mut f, 1, &status_with_water(3400));
    let edit = |f: &mut Fixture, sensor: usize, value, reviewed: bool| {
        let changes = vec![SettingChange {
            name: Setting::TemperatureOffset(sensors[sensor]).to_string(),
            value,
        }];
        let device = f.session.device.as_ref().unwrap();
        let after = Session::edited_settings(&device.settings, &changes).unwrap();
        let review = coldplate_ipc::octo::EditReview::new(
            &device.info,
            &device.settings,
            &after,
            &device.names,
            &f.session.pump_mark_list(),
            f.session.reading.0.as_ref(),
        );
        let pumps = review.pumps.clone();
        let since = review.since(&device.settings, &after);
        let request = if reviewed {
            Request::EditOcto {
                changes,
                review: Box::new(review),
            }
        } else {
            Request::SetSettings { changes }
        };
        ((pumps, since), handle(f, request).reply)
    };
    let offset = |f: &Fixture, sensor: usize| {
        let device = f.session.device.as_ref().unwrap();
        device
            .settings
            .get(Setting::TemperatureOffset(sensors[sensor]))
    };
    let (asked, unasked) = edit(&mut f, 0, -1000, false);
    assert_eq!(asked, (vec![7], coldplate_ipc::OCTO_OFFSET_REVIEW_SINCE));
    assert!(
        matches!(&unasked[..], [Event::Failed { .. }]),
        "{unasked:?}"
    );
    assert_eq!(offset(&f, 0), 0);
    let (_, answered) = edit(&mut f, 0, -1000, true);
    assert_eq!(answered.last(), Some(&Event::Done), "{answered:?}");
    assert_eq!(offset(&f, 0), -1000);
    let changes = vec![SettingChange {
        name: Setting::TemperatureOffset(sensors[0]).to_string(),
        value: -1200,
    }];
    let Request::EditOcto { changes, review } = reviewed_edit(&f, changes) else {
        unreachable!()
    };
    let window = handle(&mut f, review.unasked(changes)).reply;
    assert_eq!(window.last(), Some(&Event::Done), "{window:?}");
    assert_eq!(offset(&f, 0), -1200);
    let (asked, other) = edit(&mut f, 1, -1000, false);
    assert_eq!(asked, (vec![], coldplate_ipc::OCTO_EDIT_REVIEW_SINCE));
    assert_eq!(other.last(), Some(&Event::Done), "{other:?}");
}
