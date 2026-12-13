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
    let outcome = rename(&mut f, "Loop");
    assert_eq!(marked(&outcome), None, "the mark stays as it is");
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
    handle(&mut f, set("fan7.mode", i32::from(FanMode::Follows(fan8))));
    handle(&mut f, set("fan8.power", 5000));
    for profile in 2..=4 {
        handle(&mut f, Request::SaveProfile { profile });
    }
    handle(&mut f, set("fan8.power", 2000));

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
