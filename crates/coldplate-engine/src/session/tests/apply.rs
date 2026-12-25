use super::*;

#[test]
fn an_import_writes_one_names_report_preserving_the_second_flow_and_unknown_bytes() {
    let mut f = fixture();
    let (settings, mut names) = backup(&f);
    let mut raw = names.as_report().to_vec();
    raw[1] = 119;
    seal_report(&mut raw);
    let incoming = Names::from_report(&raw).unwrap();
    assert_eq!(NameSlot::all().len(), 42);
    let request = import(&f, &settings, Some(&incoming));
    let outcome = handle(&mut f, request);
    assert_eq!(outcome.reply, [Event::Done]);
    names.set(NameSlot::SecondFlow, "").unwrap();
    assert_eq!(f.port.names, names);
    assert_eq!(f.port.settings, settings);
    assert_eq!(f.port.log, ["write settings", "write names", "save"]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    f.session.save_now(&mut f.port).unwrap();
    let again = import(&f, &settings, Some(&incoming));
    assert_eq!(handle(&mut f, again).reply, [Event::Done]);
    assert_eq!(f.port.log.len(), 3);
}

#[test]
fn neither_report_is_written_for_a_stale_import_or_a_bad_last_name() {
    let mut f = fixture();
    let (settings, names) = backup(&f);
    let mut changes = vec![("fan8".into(), "Rear".into())];
    changes.push(("flow".into(), "x".repeat(MAX_NAME_LEN + 1)));
    let mut invalid = names.as_report().to_vec();
    invalid[3 + 41 * 24] = 1;
    seal_report(&mut invalid);
    let bad = Names::from_report(&invalid).unwrap();
    for request in [
        import(&f, &settings, Some(&bad)),
        reviewed(&f, Change::Rename { changes }),
    ] {
        assert!(matches!(
            handle(&mut f, request).reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }
    let stale = import(&f, &settings, Some(&names));
    f.port.names.set(NameSlot::Flow, "Changed").unwrap();
    let outcome = handle(&mut f, stale);
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(
        outcome
            .broadcast
            .contains(&Event::OctoSaveHeld { held: false })
    );
    assert!(outcome.broadcast.iter().any(
        |e| matches!(e, Event::Names { report } if report == &hex::encode(f.port.names.as_report()))
    ));
    let mut wrong = import(&f, &settings, Some(&names));
    if let Request::ApplyOcto { review, .. } = &mut wrong {
        review.device.serial.push('1');
    }
    assert!(matches!(
        handle(&mut f, wrong).reply.as_slice(),
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty());
}

#[test]
fn a_stale_edit_keeps_the_pending_save_for_a_fresh_review() {
    let original = hex::encode(FakePort::new().settings.as_report());
    for change in [
        Change::Import {
            settings: original.clone(),
            names: None,
            lower: true,
            floors: Vec::new(),
            alarms: Vec::new(),
        },
        Change::Restore {
            settings: original,
            force: false,
            alarm_now: false,
        },
        Change::Rename {
            changes: vec![("flow".into(), "Loop".into())],
        },
    ] {
        let mut f = fixture();
        assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
        let stale = reviewed(&f, change);
        let old_retry = reviewed(&f, Change::RetrySave);
        f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        let outcome = handle(&mut f, stale);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert!(outcome.broadcast.contains(&Event::Settings {
            report: hex::encode(f.port.settings.as_report()),
        }));
        assert!(outcome.broadcast.contains(&Event::Names {
            report: hex::encode(f.port.names.as_report()),
        }));
        assert_eq!(fan7_mark(&f), Some(true));
        assert!(
            outcome
                .broadcast
                .contains(&Event::OctoSaveHeld { held: true })
        );
        assert!(matches!(
            handle(&mut f, set("fan8.power", 600)).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert!(matches!(
            handle(&mut f, old_retry).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        assert_eq!(f.port.log, ["write settings"]);
        let retry = reviewed(&f, Change::RetrySave);
        let saved = handle(&mut f, retry.clone());
        assert_eq!(saved.reply, [Event::Done]);
        assert!(
            saved
                .broadcast
                .contains(&Event::OctoSaveHeld { held: false })
        );
        assert!(matches!(
            handle(&mut f, retry).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        assert_eq!(f.port.log, ["write settings", "save"]);
    }
}

#[test]
fn a_bad_setting_or_an_unreviewed_alarm_keeps_both_reports_unchanged() {
    let mut f = fixture();
    let (mut settings, names) = backup(&f);
    let mut bad = settings.as_report().to_vec();
    bad[6..8].copy_from_slice(&1001u16.to_be_bytes());
    seal_report(&mut bad);
    let bad = Settings::from_report(&bad).unwrap();
    settings.set(Setting::SignalOutput, 3).unwrap();
    for candidate in [bad, settings] {
        let request = import(&f, &candidate, Some(&names));
        assert!(matches!(
            handle(&mut f, request).reply.as_slice(),
            [Event::Failed { .. }]
        ));
    }
    assert!(f.port.log.is_empty());
}

#[test]
fn an_import_stops_at_a_refused_or_unconfirmed_settings_write() {
    for refused in [true, false] {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        f.port.fail_writes = refused;
        f.port.lose_answers = !refused;
        let request = import(&f, &settings, Some(&names));
        let outcome = handle(&mut f, request);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert_eq!(f.port.names, FakePort::new().names);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log.len(), 1);
        assert_eq!(f.session.device.as_ref().unwrap().save_held, !refused);
    }
}

#[test]
fn after_a_partial_import_only_an_explicit_reviewed_save_goes_out() {
    for failure in 0..4 {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        f.port.unplug_after_settings = failure == 0;
        f.port.fail_names = failure == 1;
        f.port.lose_names_reply = failure == 2;
        f.port.fail_saves = failure == 3;
        let request = import(&f, &settings, Some(&names));
        let outcome = handle(&mut f, request);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert!(
            outcome
                .broadcast
                .contains(&Event::OctoSaveHeld { held: true })
        );
        f.port.fail_reads = false;
        f.port.fail_names = false;
        f.port.fail_saves = false;
        f.port.unplug_after_settings = false;
        let count = f.port.log.len();
        connect_again(&mut f);
        assert!(matches!(
            handle(&mut f, set("fan8.power", 600)).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log.len(), count);
        let retry = reviewed(&f, Change::RetrySave);
        assert_eq!(handle(&mut f, retry.clone()).reply, [Event::Done]);
        assert!(matches!(
            handle(&mut f, retry).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        assert_eq!(&f.port.log[count..], ["save"]);
    }
}

#[test]
fn a_names_only_change_saves_the_earlier_settings_once() {
    let mut f = fixture();
    let (settings, names) = backup(&f);
    let just_settings = import(&f, &settings, None);
    assert_eq!(handle(&mut f, just_settings).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings"]);
    let just_names = import(&f, &settings, Some(&names));
    assert_eq!(handle(&mut f, just_names).reply, [Event::Done]);
    assert_eq!(f.port.log, ["write settings", "write names", "save"]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log.len(), 3);
    handle(
        &mut f,
        Request::SetSoftwareSensor {
            sensor: 1,
            source: Some("cpu/load".into()),
            confirmed: false,
        },
    );
    assert_eq!(&f.port.log[3..], ["write names", "save"]);
}

fn rename_fan7(f: &mut Fixture, name: &str) -> Outcome {
    handle(
        f,
        Request::SetName {
            slot: "fan7".into(),
            name: name.into(),
        },
    )
}

fn fan7_mark(f: &Fixture) -> Option<bool> {
    f.session
        .config
        .pump_marks
        .get("12345-00042")
        .and_then(|marks| marks.get(&7))
        .copied()
}

#[test]
fn a_rename_away_from_pump_marks_the_output_as_a_pump() {
    let mut f = fixture();
    rename_fan7(&mut f, "Pump");
    f.session.config.pump_marks.clear();
    let outcome = rename_fan7(&mut f, "Loop D5");
    assert_eq!(outcome.reply, [Event::Done]);
    assert_eq!(f.port.names.get(NameSlot::Fan(pump())), "Loop D5");
    assert_eq!(fan7_mark(&f), Some(true));
    assert_eq!(
        Config::load(&f.config_path)
            .unwrap()
            .pump_marks
            .get("12345-00042")
            .and_then(|marks| marks.get(&7))
            .copied(),
        Some(true)
    );
    assert!(
        outcome
            .broadcast
            .iter()
            .any(|event| matches!(event, Event::PumpMarks { .. }))
    );
}

#[test]
fn a_rename_away_from_pump_is_refused_when_the_mark_cannot_be_kept() {
    let mut f = fixture();
    rename_fan7(&mut f, "Pump");
    f.session.config.pump_marks.clear();
    fs::remove_file(&f.config_path).ok();
    fs::create_dir_all(&f.config_path).unwrap();
    f.port.log.clear();
    let outcome = rename_fan7(&mut f, "Loop D5");
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("Pump")),
        "{:?}",
        outcome.reply
    );
    assert_eq!(f.port.names.get(NameSlot::Fan(pump())), "Pump");
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(fan7_mark(&f), None);
}

#[test]
fn a_rename_of_an_output_not_taken_for_a_pump_adds_no_mark() {
    let mut f = fixture();
    rename_fan7(&mut f, "Pump");
    f.session
        .config
        .pump_marks
        .entry("12345-00042".into())
        .or_default()
        .insert(7, false);
    assert_eq!(rename_fan7(&mut f, "Loop").reply, [Event::Done]);
    assert_eq!(fan7_mark(&f), Some(false));
    let outcome = handle(
        &mut f,
        Request::SetName {
            slot: "fan8".into(),
            name: "Rear".into(),
        },
    );
    assert_eq!(outcome.reply, [Event::Done]);
    assert!(
        f.session
            .config
            .pump_marks
            .get("12345-00042")
            .is_none_or(|marks| marks.get(&8).is_none())
    );
}

#[test]
fn a_failed_transfer_reads_both_reports_only_once_before_the_next_pass() {
    for failure in 0..5 {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        f.port.fail_writes = failure == 0;
        f.port.lose_answers = failure == 1;
        f.port.fail_names = failure == 2;
        f.port.lose_names_reply = failure == 3;
        f.port.fail_saves = failure == 4;
        let request = import(&f, &settings, Some(&names));
        f.port.looked.clear();
        let outcome = handle(&mut f, request);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        if f.port.fail_saves {
            assert_eq!(f.port.looked, ["read names", "read names", "read names"]);
        } else {
            assert_eq!(f.port.looked, ["read names", "read names"]);
        }
        let writes = f.port.log.clone();
        let held = failure != 0;
        assert_eq!(f.session.device.as_ref().unwrap().save_held, held);
        f.port.looked.clear();
        f.session.refresh_failures = 2;
        f.port.fail_reads = true;
        f.session.refresh_in_pass(&mut f.port).unwrap();
        assert_eq!(f.session.refresh_failures, 0);
        f.port.fail_reads = false;
        assert!(f.port.looked.is_empty(), "{failure}: {:?}", f.port.looked);
        f.session.begin_pass();
        f.port.names.set(NameSlot::Flow, "Changed").unwrap();
        let events = f.session.refresh_in_pass(&mut f.port).unwrap();
        assert_eq!(f.port.looked, ["read names"]);
        assert!(events.iter().any(|e| matches!(e, Event::Names { .. })));
        assert_eq!(f.port.log, writes);
        assert_eq!(f.session.device.as_ref().unwrap().save_held, held);
    }
}

fn refuse_rename(f: &mut Fixture) {
    f.port.fail_names = true;
    let outcome = handle(
        f,
        Request::SetName {
            slot: "fan8".into(),
            name: "Rear".into(),
        },
    );
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
}

#[test]
fn a_missing_readback_still_needs_a_refresh_even_after_a_complete_one() {
    let mut f = fixture();
    refuse_rename(&mut f);
    f.port.fail_reads = true;
    refuse_rename(&mut f);
    assert!(f.session.take_reopen());
    f.port.fail_reads = false;
    f.port.looked.clear();
    f.port.names.set(NameSlot::Flow, "Changed").unwrap();
    let events = f.session.refresh_in_pass(&mut f.port).unwrap();
    assert_eq!(f.port.looked, ["read names"]);
    assert!(events.iter().any(|e| matches!(e, Event::Names { .. })));
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert!(f.port.log.is_empty());
}

#[test]
fn a_readback_does_not_replace_a_later_refresh_or_another_octos_reads() {
    let mut f = fixture();
    let mut other = fixture();
    refuse_rename(&mut f);
    other.port.looked.clear();
    other.session.refresh_in_pass(&mut other.port).unwrap();
    assert_eq!(other.port.looked, ["read names"]);

    f.session.begin_pass();
    f.port.looked.clear();
    f.session.refresh_in_pass(&mut f.port).unwrap();
    assert_eq!(f.port.looked, ["read names"]);

    refuse_rename(&mut f);
    connect_again(&mut f);
    f.port.looked.clear();
    f.session.refresh_in_pass(&mut f.port).unwrap();
    assert_eq!(f.port.looked, ["read names"]);

    refuse_rename(&mut f);
    f.port.looked.clear();
    f.session.refresh(&mut f.port).unwrap();
    assert_eq!(f.port.looked, ["read names"]);
    assert!(f.port.log.is_empty());
}

#[test]
fn an_import_that_an_override_makes_slower_needs_the_warning() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
    for (setting, value) in [
        (Setting::MinimumPower(fan), 5000),
        (Setting::MaximumPower(fan), 10_000),
        (Setting::HoldMinimumPower(fan), 1),
        (Setting::FallbackPower(fan), 10_000),
        (Setting::PowerPreset(fan), 5500),
    ] {
        f.port.settings.set(setting, value).unwrap();
    }
    f.port
        .settings
        .set_mode(fan, FanMode::TargetTemperature)
        .unwrap();
    connect_again(&mut f);
    let mut preset = f.port.settings.clone();
    preset.set_mode(fan, FanMode::PowerPreset).unwrap();
    let mut held = [Override::NONE; OVERRIDE_CHANNELS];
    held[fan.index()].input_offset = -1000;
    let mut overrides = vec![FanOverride::default(); OVERRIDE_CHANNELS];
    overrides[fan.index()].input_offset = -10.0;
    f.session.config.play.overrides = overrides;
    sample_report(&mut f, 1, &super::overrides::status_at(5000, &held));
    f.port.log.clear();

    let unwarned = import(&f, &preset, None);
    assert!(matches!(
        &handle(&mut f, unwarned).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);

    let warned = |f: &Fixture, floors: &[(u8, i32)]| {
        let mut request = import(f, &preset, None);
        if let Request::ApplyOcto {
            change:
                Change::Import {
                    lower,
                    floors: seen,
                    ..
                },
            ..
        } = &mut request
        {
            *lower = true;
            *seen = floors
                .iter()
                .map(|&(fan, lowest)| PumpFloor {
                    fan,
                    lowest,
                    kept: 9000,
                })
                .collect();
        }
        request
    };
    for unseen in [&[][..], &[(1, 4500)], &[(8, 4800)]] {
        let request = warned(&f, unseen);
        let refused = handle(&mut f, request).reply;
        assert!(matches!(&refused[..], [Event::Failed { .. }]));
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    }
    let request = warned(&f, &[(8, 4500)]);
    assert_eq!(handle(&mut f, request).reply.last(), Some(&Event::Done));

    let mut f = fixture();
    f.port.settings = {
        let mut now = preset.clone();
        now.set_mode(fan, FanMode::TargetTemperature).unwrap();
        now
    };
    connect_again(&mut f);
    sample_report(
        &mut f,
        1,
        &super::overrides::status_at(5000, &[Override::NONE; OVERRIDE_CHANNELS]),
    );
    let neutral = import(&f, &preset, None);
    assert_eq!(handle(&mut f, neutral).reply.last(), Some(&Event::Done));
}
