use super::*;

fn last_file(f: &Fixture) -> std::path::PathBuf {
    let key = hex::encode(octo().serial.as_bytes());
    f.session
        .folders
        .state
        .with_file_name(format!("octo-{key}.last"))
}

fn choose(f: &mut Fixture, choice: RestartChoice) {
    let mut service = f.session.config.service.clone();
    service.restart = choice;
    handle(f, Request::SetService { settings: service });
}

fn service_starts(f: &mut Fixture) {
    f.session.keep_state();
    f.session.disconnected();
    f.session = Session::new(
        f.session.config.clone(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    f.session.connected(&mut f.port, octo()).unwrap();
}

fn as_an_older_version_left_it(f: &mut Fixture, file: bool) {
    f.session.save_now(&mut f.port).unwrap();
    let seen = f.session.state.stored.devices.get_mut(&octo().serial);
    let seen = seen.unwrap();
    seen.last_kept = false;
    seen.checksum = f.port.settings.checksum();
    if !file {
        std::fs::remove_file(last_file(f)).unwrap();
    }
    service_starts(f);
}

fn replaced(f: &Fixture) -> Option<coldplate_ipc::ReplacedSettings> {
    match Session::profiles_event(f.session.device.as_ref().unwrap()) {
        Event::Profiles { replaced, .. } => replaced,
        _ => unreachable!(),
    }
}

fn load(f: &mut Fixture, profile: u8) -> Outcome {
    handle(
        f,
        Request::SwitchProfile {
            profile,
            alarm_now: false,
            put_back: None,
        },
    )
}

#[test]
fn a_change_lost_in_a_power_cut_comes_back_and_not_the_stored_profile() {
    for choice in [RestartChoice::Ask, RestartChoice::PutBack] {
        let mut f = fixture();
        choose(&mut f, choice);
        sample_report(&mut f, 1, &before_restart());
        let saved = f.port.settings.clone();
        handle(&mut f, set("fan8.power", 4200));
        let wanted = f.port.settings.clone();
        assert_eq!(
            std::fs::read(last_file(&f)).unwrap(),
            wanted.as_report(),
            "kept with the change"
        );
        f.port.settings = saved.clone();
        let events = sample_change(&mut f, 2, &after_restart());
        if choice == RestartChoice::Ask {
            let notice = notice_in(&events).flatten().expect("the user is asked");
            assert!(notice.last);
            assert_eq!(notice.differences, 1);
            assert_eq!(f.port.settings, saved);
            let back = coldplate_ipc::octo::put_profile_back(
                coldplate_ipc::PROTOCOL,
                &octo().serial,
                &notice,
                false,
            );
            assert_eq!(handle(&mut f, back).reply, [Event::Done]);
        }
        assert_eq!(f.port.settings, wanted);
        assert_eq!(f.session.changed_notice(), None);
    }
}

#[test]
fn a_window_that_does_not_know_the_new_entries_can_still_answer() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    let saved = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4200));
    f.port.settings = saved;
    let events = sample_change(&mut f, 2, &after_restart());
    let mut notice = notice_in(&events).flatten().unwrap();
    notice.last = false;
    let back = coldplate_ipc::octo::put_profile_back(
        coldplate_ipc::PROTOCOL,
        &octo().serial,
        &notice,
        false,
    );
    assert_eq!(handle(&mut f, back).reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 4200);
}

#[test]
fn the_first_quiet_report_after_an_update_keeps_the_settings_at_once() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    as_an_older_version_left_it(&mut f, false);
    assert!(!last_file(&f).exists());
    let checksum = f.port.settings.checksum();
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(checksum)));
    assert_eq!(
        std::fs::read(last_file(&f)).unwrap(),
        f.port.settings.as_report()
    );
    assert!(f.session.state.stored.devices[&octo().serial].last_kept);
}

#[test]
fn a_restart_right_after_an_update_asks_with_the_profile_and_trusts_no_old_file() {
    for file in [false, true] {
        for matches in [false, true] {
            let mut f = fixture();
            choose(&mut f, RestartChoice::PutBack);
            sample_report(&mut f, 1, &before_restart());
            let saved = f.port.settings.clone();
            if !matches {
                handle(&mut f, set("fan8.power", 4200));
                f.session.save_now(&mut f.port).unwrap();
            }
            as_an_older_version_left_it(&mut f, file);
            f.port
                .settings
                .set(Setting::PowerPreset(Fan::from_number(6).unwrap()), 700)
                .unwrap();
            let found = f.port.settings.clone();
            let events = sample_change(&mut f, 2, &after_restart());
            if matches {
                assert_eq!(f.port.settings, saved, "the profile is what the OCTO had");
            } else {
                let notice = notice_in(&events).flatten().expect("the user is asked");
                assert!(!notice.last);
                assert_eq!(notice.profile, 1);
                assert_eq!(f.port.settings, found, "nothing older is written");
            }
        }
    }
}

#[test]
fn putting_settings_back_by_itself_never_lowers_a_pump() {
    for updated in [false, true] {
        let mut f = fixture();
        choose(&mut f, RestartChoice::PutBack);
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        confirmed_set(&mut f, "fan7.mode", 0);
        confirmed_set(&mut f, "fan7.power", 3000);
        handle(&mut f, Request::SaveProfile { profile: 1 });
        sample_report(&mut f, 1, &before_restart());
        if updated {
            as_an_older_version_left_it(&mut f, false);
        }
        f.port
            .settings
            .set(Setting::PowerPreset(pump()), 8000)
            .unwrap();
        let events = sample_change(&mut f, 2, &after_restart());
        let notice = notice_in(&events).flatten().expect("the user is asked");
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 8000);
        assert_eq!(notice.last, !updated);
        assert_eq!(
            notice.lowers,
            [coldplate_ipc::PumpFloor {
                fan: 7,
                lowest: 3000,
                kept: 8000,
            }]
        );
        let text = notice.text(&|_| "Pump".into());
        assert!(text.contains("Pump go down to 30 %"), "{text}");
        assert!(text.contains("80 %"), "{text}");

        let mut old = notice.clone();
        (old.last, old.lowers, old.tops) = (false, Vec::new(), Vec::new());
        let back = |notice, sure| {
            coldplate_ipc::octo::put_profile_back(
                coldplate_ipc::PROTOCOL,
                &octo().serial,
                notice,
                sure,
            )
        };
        let asked = handle(&mut f, back(&old, false)).reply;
        assert!(
            matches!(&asked[..], [Event::ProfileAlarms { risks, .. }, Event::Done] if !risks.is_empty()),
            "{asked:?}"
        );
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 8000);
        assert_eq!(handle(&mut f, back(&notice, false)).reply, [Event::Done]);
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    }
}

#[test]
fn an_edit_while_asked_leaves_the_old_settings_to_put_back() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    let saved = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 4200));
    f.port.settings = saved;
    sample_change(&mut f, 2, &after_restart());
    handle(&mut f, set("fan6.power", 700));
    let notice = f.session.changed_notice().cloned().unwrap();
    let back = coldplate_ipc::octo::put_profile_back(
        coldplate_ipc::PROTOCOL,
        &octo().serial,
        &notice,
        false,
    );
    assert_eq!(handle(&mut f, back).reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 4200);
}

#[test]
fn unsaved_settings_a_switch_replaced_can_be_put_back_until_something_changes() {
    for automatic in [false, true] {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        sample_report(&mut f, 2, &later(&before_restart(), 1, None));
        load(&mut f, 2);
        assert_eq!(replaced(&f), None, "nothing was unsaved");
        load(&mut f, 1);
        handle(&mut f, set("fan8.power", 4200));
        let unsaved = f.port.settings.clone();
        let writes = f.port.log.len();
        load(&mut f, 1);
        assert_eq!(f.port.log.len(), writes, "the active profile sends nothing");
        assert_eq!(f.port.settings, unsaved);
        if automatic {
            f.session
                .apply_device_profile(2, &mut f.port, f.start, &mut Vec::new())
                .unwrap();
        } else {
            assert_eq!(load(&mut f, 2).reply, [Event::Done]);
        }
        let offer = replaced(&f).expect("Undo is offered");
        assert_eq!(offer.profile, 1);
        assert_eq!(offer.report, hex::encode(unsaved.as_report()));
        f.session.save_now(&mut f.port).unwrap();
        service_starts(&mut f);
        assert_eq!(replaced(&f), Some(offer), "a new start keeps the offer");
        sample_report(&mut f, 3, &later(&before_restart(), 2, None));
        sample_report(&mut f, 4, &later(&before_restart(), 3, None));
        let request = import(&f, &unsaved, None);
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        assert_eq!(f.port.settings, unsaved);
        assert_eq!(replaced(&f), None);

        load(&mut f, 2);
        assert!(replaced(&f).is_some());
        handle(&mut f, set("fan6.power", 700));
        assert_eq!(replaced(&f), None, "something else changed");
    }
}

#[test]
fn a_file_that_cannot_be_kept_is_never_put_back() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    let file = last_file(&f);
    std::fs::create_dir(file.with_added_extension("tmp")).unwrap();
    handle(&mut f, set("fan8.power", 4200));
    assert_eq!(fan8_power(&f.port), 4200);
    assert!(!file.exists(), "no older settings stay behind");
    assert!(!f.session.state.stored.devices[&octo().serial].last_kept);
    std::fs::remove_dir(file.with_added_extension("tmp")).unwrap();
    handle(&mut f, set("fan8.power", 4300));
    assert_eq!(std::fs::read(file).unwrap(), f.port.settings.as_report());
}

#[test]
fn a_fixed_pump_power_in_a_profile_never_replaces_a_curve_by_itself_after_an_update() {
    for choice in [RestartChoice::Ask, RestartChoice::PutBack] {
        let mut f = fixture();
        choose(&mut f, choice);
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        let curve = preset_kept_in_profile_1(&mut f);
        confirmed_set(&mut f, "fan7.power", 2000);
        handle(&mut f, Request::SaveProfile { profile: 1 });
        sample_report(&mut f, 1, &before_restart());
        as_an_older_version_left_it(&mut f, false);
        f.port.settings = curve.clone();
        let events = sample_change(&mut f, 2, &after_restart());
        assert_eq!(f.port.settings, curve, "nothing is written");
        let notice = notice_in(&events).flatten().expect("the user is asked");
        assert!(!notice.last);
        assert_eq!(notice.lowers, []);
        assert_eq!(notice.tops.len(), 1);
        assert_eq!((notice.tops[0].fan, notice.tops[0].lowest), (7, 2000));
        assert!(notice.tops[0].kept >= 9000);
        let text = notice.text(&|_| "Pump".into());
        assert!(text.contains("Pump reaches at most 20 %"), "{text}");

        let back = |notice, sure| {
            coldplate_ipc::octo::put_profile_back(
                coldplate_ipc::PROTOCOL,
                &octo().serial,
                notice,
                sure,
            )
        };
        let mut old = notice;
        (old.last, old.lowers, old.tops) = (false, Vec::new(), Vec::new());
        let asked = handle(&mut f, back(&old, false)).reply;
        let [Event::ProfileAlarms { risks, .. }, Event::Done] = &asked[..] else {
            panic!("an older window has to be asked: {asked:?}");
        };
        assert!(risks.concat().contains("Pump reaches at most 20 %"));
        assert_eq!(f.port.settings, curve, "nothing is written");
        assert_eq!(handle(&mut f, back(&old, true)).reply, [Event::Done]);
        assert_eq!(f.port.settings.mode(pump()), FanMode::PowerPreset);
        let log = super::super::copies::logged(&f);
        assert!(log.contains("it can now run at 20 %"), "{log}");
    }
}

#[test]
fn the_active_profile_pressed_during_the_question_sends_nothing_and_leaves_it_open() {
    for known in [true, false] {
        let mut f = fixture();
        preset_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        if !known {
            as_an_older_version_left_it(&mut f, false);
        }
        f.port
            .settings
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4200)
            .unwrap();
        sample_change(&mut f, 2, &after_restart());
        let notice = f.session.changed_notice().cloned().expect("asked");
        assert_eq!(notice.last, known);
        let writes = f.port.writes.len();
        assert_eq!(load(&mut f, 1).reply, [Event::Done]);
        assert_eq!(f.port.writes.len(), writes);
        assert_eq!(fan8_power(&f.port), 4200);
        assert_eq!(f.session.changed_notice(), Some(&notice));
    }
}

#[test]
fn a_second_change_from_outside_asks_a_question_that_can_be_answered() {
    for known in [true, false] {
        for keep in [true, false] {
            let mut f = fixture();
            preset_kept_in_profile_1(&mut f);
            let wanted = f.port.settings.clone();
            sample_report(&mut f, 1, &before_restart());
            if !known {
                as_an_older_version_left_it(&mut f, false);
            }
            let mut time = 2;
            let mut first = None;
            for (fan, power) in [(8, 4200), (6, 4300)] {
                f.port
                    .settings
                    .set(Setting::PowerPreset(Fan::from_number(fan).unwrap()), power)
                    .unwrap();
                let checksum = f.port.settings.checksum();
                for seconds in 0..3 {
                    let report = later(
                        &after_restart(),
                        time as u32 + seconds,
                        (time > 2).then_some(checksum),
                    );
                    sample_report(&mut f, time + u64::from(seconds), &report);
                }
                time += 4;
                first = first.or_else(|| Some(put_back_shown(&f, 1)));
            }
            let notice = f.session.changed_notice().cloned().unwrap();
            assert_eq!((notice.last, notice.differences), (known, 2));
            let found = f.port.settings.clone();
            assert_ne!(handle(&mut f, first.unwrap()).reply, [Event::Done]);
            assert_eq!(f.port.settings, found, "the old answer writes nothing");
            let answer = if keep {
                Request::KeepDeviceSettings {
                    shown: Some(coldplate_ipc::ShownNotice {
                        serial: octo().serial,
                        notice,
                    }),
                }
            } else {
                put_back_shown(&f, 1)
            };
            assert_eq!(handle(&mut f, answer).reply, [Event::Done]);
            assert_eq!(f.port.settings, if keep { found } else { wanted });
            assert_eq!(f.session.changed_notice(), None);
        }
    }
}

#[test]
fn an_output_marked_as_a_pump_during_the_question_is_named_in_it() {
    let mut f = fixture();
    let fan = Fan::from_number(8).unwrap();
    handle(&mut f, set("fan8.mode", 0));
    handle(&mut f, set("fan8.power", 4000));
    sample_report(&mut f, 1, &before_restart());
    f.port
        .settings
        .set(Setting::PowerPreset(fan), 9000)
        .unwrap();
    sample_change(&mut f, 2, &after_restart());
    let old = f.session.changed_notice().cloned().unwrap();
    assert_eq!((old.lowers.len(), old.tops.len()), (0, 0));
    let outcome = handle(
        &mut f,
        Request::MarkPump {
            fan: 8,
            pump: Some(true),
        },
    );
    let notice = notice_in(&outcome.broadcast).flatten().unwrap();
    assert_eq!((notice.lowers.len(), notice.tops.len()), (1, 1));
    let answer = put_back_shown(&f, 1);
    assert_eq!(handle(&mut f, answer).reply, [Event::Done]);
    assert_eq!(fan8_power(&f.port), 4000);
}

#[test]
fn an_override_that_raises_a_pump_is_counted_before_unknown_settings_are_put_back() {
    for raised in [true, false] {
        let mut f = fixture();
        choose(&mut f, RestartChoice::PutBack);
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        let leader = Fan::from_number(3).unwrap();
        let mut stored = preset_kept_in_profile_1(&mut f);
        stored.set_mode(pump(), FanMode::PowerPreset).unwrap();
        stored.set(Setting::PowerPreset(pump()), 6000).unwrap();
        stored.set_mode(leader, FanMode::Curve).unwrap();
        for (setting, value) in [
            (Setting::MinimumPower(leader), 0),
            (Setting::MaximumPower(leader), 10_000),
            (Setting::FallbackPower(leader), 0),
        ] {
            stored.set(setting, value).unwrap();
        }
        for point in coldplate_proto::octo::CurvePoint::all() {
            stored
                .set(Setting::CurvePower(leader, point), 5000)
                .unwrap();
        }
        let mut found = stored.clone();
        found.set_mode(pump(), FanMode::Follows(leader)).unwrap();
        f.port.settings = stored.clone();
        connect_again(&mut f);
        handle(&mut f, Request::SaveProfile { profile: 1 });
        if raised {
            f.session.config.play.overrides =
                vec![coldplate_ipc::FanOverride::default(); Fan::COUNT];
            f.session.config.play.overrides[leader.index()].output_offset = 30.0;
        }
        sample_report(&mut f, 1, &before_restart());
        as_an_older_version_left_it(&mut f, false);
        f.port.settings = found.clone();
        let events = sample_change(&mut f, 2, &after_restart());
        if raised {
            assert_eq!(f.port.settings, found, "nothing is written");
            let notice = notice_in(&events).flatten().expect("the user is asked");
            let tops = notice
                .tops
                .iter()
                .map(|top| (top.fan, top.lowest, top.kept));
            assert_eq!(tops.collect::<Vec<_>>(), [(7, 6000, 8000)]);
        } else {
            assert_eq!(f.port.settings, stored);
        }
    }
}

#[test]
fn a_change_put_back_byte_for_byte_while_the_service_was_off_asks_nothing() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    let kept = std::fs::read(last_file(&f)).unwrap();
    let profiles = [1, 2, 3, 4].map(|profile| stored(&f, profile));
    let found = f.port.settings.clone();
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4200)
        .unwrap();
    f.port.settings = found;
    service_starts(&mut f);
    for seconds in 2..5 {
        let checksum = f.port.settings.checksum();
        let report = later(&before_restart(), seconds, Some(checksum));
        let events = sample_report(&mut f, u64::from(seconds) + 1, &report);
        assert_eq!(notice_in(&events), None);
    }
    assert_eq!(f.session.changed_notice(), None);
    assert_eq!(std::fs::read(last_file(&f)).unwrap(), kept);
    assert_eq!([1, 2, 3, 4].map(|profile| stored(&f, profile)), profiles);
}

fn pump_of(settings: &Settings, curve: bool) -> Settings {
    let mut made = settings.clone();
    let mode = if curve {
        FanMode::Curve
    } else {
        FanMode::PowerPreset
    };
    made.set_mode(pump(), mode).unwrap();
    made
}

#[test]
fn known_settings_come_back_with_the_pump_and_unknown_ones_only_if_it_cannot_slow() {
    for known in [true, false] {
        for wanted_curve in [true, false] {
            for lower in [true, false] {
                let mut f = fixture();
                choose(&mut f, RestartChoice::PutBack);
                handle(
                    &mut f,
                    Request::SetName {
                        slot: "fan7".into(),
                        name: "Pump".into(),
                    },
                );
                let mut base = preset_kept_in_profile_1(&mut f);
                base.set(Setting::HoldMinimumPower(pump()), 1).unwrap();
                base.set(Setting::PowerPreset(pump()), 3000).unwrap();
                let floor = if lower { 1000 } else { 5000 };
                let other = if lower { 5000 } else { 1000 };
                let (mut wanted, mut found) =
                    (pump_of(&base, wanted_curve), pump_of(&base, !wanted_curve));
                for (settings, power) in [(&mut wanted, floor), (&mut found, other)] {
                    settings.set(Setting::MinimumPower(pump()), power).unwrap();
                    settings.set(Setting::PowerPreset(pump()), power).unwrap();
                }
                f.port.settings = wanted.clone();
                connect_again(&mut f);
                handle(&mut f, Request::SaveProfile { profile: 1 });
                sample_report(&mut f, 1, &before_restart());
                if known {
                    f.session.device.as_mut().unwrap().settings = wanted.clone();
                    f.session.set_changed_notice(None, f.start);
                    f.session.keep_last();
                } else {
                    let file = last_file(&f).exists();
                    as_an_older_version_left_it(&mut f, file);
                }
                f.port.settings = found.clone();
                let events = sample_change(&mut f, 2, &after_restart());
                let case = format!("known {known}, curve {wanted_curve}, lower {lower}");
                let top_falls = !wanted_curve;
                let writes = !lower && (known || !top_falls);
                let log = super::super::copies::logged(&f);
                if writes {
                    assert_eq!(f.port.settings, wanted, "{case}");
                    assert!(log.contains("it can now run at 5"), "{case}: {log}");
                    assert!(log.contains("before at 1"), "{case}: {log}");
                } else {
                    assert_eq!(f.port.settings, found, "{case}");
                    assert!(notice_in(&events).flatten().is_some(), "{case}");
                }
            }
        }
    }
}
