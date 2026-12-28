use super::profiles::stored;
use super::undo::write_pair;
use super::*;
use coldplate_ipc::hex;
use coldplate_proto::checksum::seal_report;
use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
use coldplate_proto::octo::Effect;

#[test]
fn alarm_undo_keeps_the_latest_matching_pair_across_failed_writes() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("demo");
    fs::create_dir(&dir).unwrap();
    let pending = dir.join("alarm.pending");
    let saved = dir.join("alarm.bin");
    let mut bytes = [0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
    seal_report(&mut bytes);
    let current = Settings::from_report(&bytes).unwrap();
    let pair = |limit| {
        let from = current.with_alarm_limit(limit).unwrap();
        [from.as_report(), current.as_report()].concat()
    };
    let recalled = || {
        let mut snapshot = Snapshot::new(&Status::default(), &current);
        snapshot.firmware = 1019;
        snapshot.alarms = Some(0);
        snapshot.coolant = Some(3200);
        recall(&dir, &current, &mut snapshot);
        snapshot
    };
    let limit = |value| {
        vec![coldplate_ipc::SettingChange {
            name: AlarmField::CoolantLimit.name().to_owned(),
            value,
        }]
    };
    fs::write(&saved, pair(4000)).unwrap();
    fs::write(&pending, pair(6000)).unwrap();
    let snapshot = recalled();
    assert_eq!(snapshot.previous_alarms, limit(6000));
    assert_eq!(snapshot.previous_alarm_limit, Some(6000));
    let next = current.with_alarm_limit(4700).unwrap();
    keep(
        root.path(),
        "demo",
        Group::Alarms,
        &pending,
        &current,
        &next,
    )
    .unwrap();
    assert_eq!(fs::read(&saved).unwrap(), pair(4000));
    let interrupted = pending.with_extension("interrupted");
    assert_eq!(fs::read(&interrupted).unwrap(), pair(6000));
    assert_eq!(recalled().previous_alarms, limit(6000));
    snapshot.alarms(&limit(6000)).unwrap();
    fs::remove_file(interrupted).unwrap();
    assert_eq!(recalled().previous_alarms, limit(4000));
    assert_eq!(recalled().original_alarm_limit, Some(4500));
    assert!(recalled().original_alarms.is_empty());
    bytes[0x324..0x326].copy_from_slice(&i16::MAX.to_be_bytes());
    seal_report(&mut bytes);
    fs::write(dir.join("original.bin"), bytes).unwrap();
    let original = recalled();
    assert!(original.original_alarms.is_empty());
    assert_eq!(original.original_alarm_limit, None);
    assert_eq!(original.original, Some(0));
}

#[test]
fn undo_only_offers_the_offset_from_a_matching_pair_of_reports() {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    seal_report(&mut report);
    let before = Settings::from_report(&report)
        .unwrap()
        .with_offset(-45)
        .unwrap();
    let after = before.with_offset(100).unwrap();
    let mut pair = [before.as_report(), after.as_report()].concat();
    let mut fan = after.clone();
    fan.set_fan(FanField::Power, 5150).unwrap();
    let fan_pair = [after.as_report(), fan.as_report()].concat();
    assert_eq!(previous(&fan_pair, &fan, Group::Fan), Some(after.clone()));
    assert_eq!(previous(&fan_pair, &after, Group::Fan), None);
    assert_eq!(
        previous(&fan_pair, &fan.with_offset(25).unwrap(), Group::Fan),
        Some(after.clone())
    );
    assert_eq!(previous(&fan_pair, &fan, Group::Calibration), None);
    assert_eq!(
        previous(&pair, &fan, Group::Calibration),
        Some(before.clone())
    );
    assert_eq!(
        previous(&pair, &after, Group::Calibration),
        Some(before.clone())
    );
    assert_eq!(previous(&pair, &after, Group::Fan), None);
    assert_eq!(previous(&pair, &before, Group::Calibration), None);
    assert_eq!(previous(&pair[..40], &after, Group::Calibration), None);
    let mut light = Lighting::from(&fan);
    light.enabled = false;
    light.brightness = 157;
    let dim = light.apply_to(&fan).unwrap();
    let lights = [fan.as_report(), dim.as_report()].concat();
    let mut later = dim.with_offset(25).unwrap();
    later.set_fan(FanField::Power, 5550).unwrap();
    assert_eq!(previous(&pair, &dim, Group::Calibration), Some(before));
    assert_eq!(previous(&fan_pair, &dim, Group::Fan), Some(after.clone()));
    assert_eq!(
        previous(&lights, &later, Group::Lighting),
        Some(fan.clone())
    );
    assert_eq!(previous(&lights, &fan, Group::Lighting), None);
    assert_eq!(previous(&lights, &dim, Group::Fan), None);
    let mixed = [after.as_report(), dim.as_report()].concat();
    assert_eq!(previous(&mixed, &dim, Group::Lighting), None);
    let mut unrelated = later.as_report().to_vec();
    unrelated[239] ^= 4;
    seal_report(&mut unrelated);
    assert_eq!(
        previous(
            &lights,
            &Settings::from_report(&unrelated).unwrap(),
            Group::Lighting
        ),
        None
    );
    pair[300] ^= 8;
    assert_eq!(previous(&pair, &after, Group::Calibration), None);
    seal_report(&mut pair[..SETTINGS_REPORT_LEN]);
    assert_eq!(previous(&pair, &after, Group::Calibration), None);
}

#[test]
fn a_flow_sensor_undo_returns_an_unknown_count_and_keeps_an_offset_saved_before() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("demo");
    fs::create_dir(&dir).unwrap();
    let mut bytes = [0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    bytes[0x29..0x2f].copy_from_slice(&[0x01, 0x4d, 0, 0, 0xff, 0xe7]);
    seal_report(&mut bytes);
    let original = Settings::from_report(&bytes).unwrap();
    let calibrated = original.with_offset(50).unwrap();
    let recalled = |current: &Settings| {
        let mut snapshot = Snapshot::new(&Status::default(), current);
        snapshot.firmware = 1027;
        snapshot.alarms = Some(0);
        snapshot.coolant = Some(3200);
        recall(&dir, current, &mut snapshot);
        snapshot
    };
    fs::write(dir.join("original.bin"), original.as_report()).unwrap();
    let last = dir.join("last.bin");
    let pair = |from: &Settings, to: &Settings| [from.as_report(), to.as_report()].concat();
    fs::write(&last, pair(&original, &calibrated)).unwrap();
    let offset = recalled(&calibrated);
    assert_eq!((offset.previous, offset.original), (Some(-25), Some(-25)));
    assert_eq!(
        offset.sensors(&offset.previous_sensors),
        Ok(original.clone())
    );

    let metered = calibrated
        .with_sensor(SensorField::FlowPulses, 147)
        .and_then(|next| next.with_sensor(SensorField::FlowCorrection, 498))
        .unwrap();
    fs::write(&last, pair(&calibrated, &metered)).unwrap();
    let flow = recalled(&metered);
    assert_eq!((flow.previous, flow.original), (None, Some(-25)));
    assert_eq!(flow.sensors(&flow.previous_sensors), Ok(calibrated));
    assert_eq!(flow.sensors(&flow.original_sensors), Ok(original));

    let mut fan = metered.clone();
    fan.set_fan(FanField::Power, 5150).unwrap();
    fs::write(dir.join("fan.bin"), pair(&metered, &fan)).unwrap();
    let virtual_flow = fan.with_sensor(SensorField::FlowPulses, 0).unwrap();
    assert!(!recalled(&virtual_flow).previous_fan.is_empty());
    assert!(recalled(&virtual_flow).previous_sensors.is_empty());
}

#[test]
fn a_new_recovery_choice_invalidates_only_its_own_output_review() {
    let mut bytes = [0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    seal_report(&mut bytes);
    let current = Settings::from_report(&bytes).unwrap();
    let mut reviewed = Snapshot::new(&Status::default(), &current);
    bytes[0x43] = 100;
    bytes[0x98] = 100;
    seal_report(&mut bytes);
    let saved = Settings::from_report(&bytes).unwrap();
    reviewed.original_fan = fan_changes(&current, &saved);
    reviewed.original_pump = pump_changes(&current, &saved);
    reviewed.previous_fan = reviewed.original_fan.clone();
    reviewed.previous_pump = reviewed.original_pump.clone();
    let known = reviewed.original_fan.clone();
    for group in Group::PAGES {
        assert!(group.same_choices(&reviewed, &reviewed));
        for channel in Group::PAGES {
            for previous in [false, true] {
                let mut changed = reviewed.clone();
                match (channel, previous) {
                    (Group::Fan, false) => changed.original_fan.clear(),
                    (Group::Fan, true) => changed.previous_fan.clear(),
                    (Group::Pump, false) => changed.original_pump.clear(),
                    (Group::Pump, true) => changed.previous_pump.clear(),
                    (Group::Lighting, false) => {
                        changed.original_lighting = Some(Lighting::from(&saved))
                    }
                    (Group::Lighting, true) => {
                        changed.previous_lighting = Some(Lighting::from(&saved))
                    }
                    (Group::Calibration, false) => changed.original = Some(-50),
                    (Group::Calibration, true) => changed.previous = Some(-50),
                    (Group::Alarms, false) => changed.original_alarms = known.clone(),
                    (Group::Alarms, true) => changed.previous_alarms = known.clone(),
                    (Group::Display, false) => changed.original_display = known.clone(),
                    (Group::Display, true) => changed.previous_display = known.clone(),
                    (Group::Profile, _) => unreachable!(),
                }
                assert_eq!(group.same_choices(&reviewed, &changed), group != channel);
            }
        }
    }
}

#[test]
fn original_temperature_controls_need_the_same_source_on_their_own_channel() {
    let dir = tempfile::tempdir().unwrap();
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    let status = Status {
        firmware: 1019,
        coolant_centidegrees: Some(2800),
        ..Default::default()
    };
    for base in [0x41, 0x96] {
        report[base + 4] = 3;
        report[base + 5..base + 7].copy_from_slice(&3200_i16.to_be_bytes());
        for point in 0..16 {
            let index = base + 0x15 + 2 * point;
            report[index..index + 2].copy_from_slice(&(2000 + 100 * point as i16).to_be_bytes());
        }
    }
    for mode in [0, 1, 2] {
        report[0x41] = mode;
        report[0x96] = mode;
        seal_report(&mut report);
        fs::write(dir.path().join("original.bin"), report).unwrap();
        for (fan, pump) in [(1, 1), (1, 3), (3, 1), (3, 3)] {
            let mut live = report;
            live[0x41] = 0;
            live[0x96] = 0;
            live[0x45] = fan;
            live[0x9a] = pump;
            live[0x43] = 100;
            live[0x98] = 100;
            seal_report(&mut live);
            let current = Settings::from_report(&live).unwrap();
            let mut snapshot = Snapshot::new(&status, &current);
            recall(dir.path(), &current, &mut snapshot);
            for (base, source, changes, restored) in [
                (
                    0x41,
                    fan,
                    &snapshot.original_fan,
                    snapshot.fan(&snapshot.original_fan),
                ),
                (
                    0x96,
                    pump,
                    &snapshot.original_pump,
                    snapshot.pump(&snapshot.original_pump),
                ),
            ] {
                if mode != 0 && source != 3 {
                    assert!(changes.is_empty());
                    assert!(restored.is_err());
                } else {
                    let mut expected = live;
                    expected[base] = mode;
                    expected[base + 2] = 0;
                    seal_report(&mut expected);
                    assert_eq!(restored.unwrap().as_report(), expected);
                }
            }
        }
    }
}

#[test]
fn a_clear_last_sample_cannot_excuse_an_unsafe_pump_edit() {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
    report[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
    report[0x321] = 4;
    report[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
    seal_report(&mut report);
    let before = Settings::from_report(&report).unwrap();
    let edit = Edit::Pump(coldplate_ipc::d5next::PumpEdit {
        read: 1,
        confirm_pump: true,
        changes: vec![coldplate_ipc::SettingChange {
            name: "power".into(),
            value: 4500,
        }],
    });
    let status = |alarm, coolant| Status {
        firmware: 1019,
        alarm_word: Some(alarm),
        coolant_centidegrees: coolant,
        ..Status::default()
    };
    let clear = || status(0, Some(3000));
    let known = Snapshot::new(&clear(), &before);
    let after = edit.apply(&known).unwrap();
    confirm_edit(&edit, known.clone(), &after, || {
        Ok((clear(), Instant::now()))
    })
    .unwrap();
    for bad in [
        status(16, Some(3000)),
        status(0, None),
        status(0, Some(4500)),
    ] {
        let unsafe_sample = Snapshot::new(&bad, &before);
        assert!(
            confirm_edit(&edit, unsafe_sample, &after, || Ok((
                clear(),
                Instant::now()
            )))
            .is_err()
        );
        assert!(confirm_edit(&edit, known.clone(), &after, || Ok((bad, Instant::now()))).is_err());
    }
}

#[test]
fn a_replaced_original_expires_the_staged_recovery_files() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let original = dir.join("original.bin");
    fs::write(&original, b"original").unwrap();
    fs::write(dir.join("pump.pending"), b"pair").unwrap();
    let staged = recovery_files(dir, "pump").unwrap();
    fs::write(dir.join("fan.bin"), b"fan").unwrap();
    assert!(staged == recovery_files(dir, "pump").unwrap());
    fs::write(dir.join("new"), b"replaced").unwrap();
    fs::rename(dir.join("new"), &original).unwrap();
    assert!(staged != recovery_files(dir, "pump").unwrap());
    fs::remove_file(dir.join("pump.pending")).unwrap();
    assert!(recovery_files(dir, "pump").is_err());
}

#[test]
fn pump_undo_restores_its_own_bytes_and_stays_apart_from_the_fan() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("demo");
    fs::create_dir(&dir).unwrap();
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[0x297] = 1;
    report[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
    report[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
    report[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
    report[0x2f] = 0x01;
    report[0x36..0x38].copy_from_slice(&2000_u16.to_be_bytes());
    report[0x3f..0x41].copy_from_slice(&5000_u16.to_be_bytes());
    seal_report(&mut report);
    let first = Settings::from_report(&report).unwrap();
    let mut pumped = first.clone();
    for (field, value) in [
        (FanField::Power, 4500),
        (FanField::Fallback, 2500),
        (FanField::ChartMaximum, 4800),
    ] {
        pumped.set_control(Channel::Pump, field, value).unwrap();
    }
    let pending = dir.join("pump.pending");
    keep(root.path(), "demo", Group::Pump, &pending, &first, &pumped).unwrap();
    fs::rename(&pending, dir.join("pump.bin")).unwrap();
    let mut fanned = pumped.clone();
    let fan_fields = [
        (FanField::Power, 5150, 0),
        (FanField::ChartMaximum, 1800, 2000),
        (FanField::StartBoost, 1, 0),
        (FanField::HoldMinimum, 0, 1),
    ];
    for (field, value, _) in fan_fields {
        fanned.set_fan(field, value).unwrap();
    }
    assert_eq!(
        fanned.as_report()[0x2f..0x41],
        [
            2, 0, 0, 0x27, 0x10, 0, 0, 0x07, 0x08, 0, 0, 0, 0x27, 0x10, 0x09, 0xc4, 0x12, 0xc0
        ]
    );
    let fan_pending = dir.join("fan.pending");
    keep(
        root.path(),
        "demo",
        Group::Fan,
        &fan_pending,
        &pumped,
        &fanned,
    )
    .unwrap();
    let recalled = |current: &Settings| {
        let mut snapshot = Snapshot::new(&Status::default(), current);
        snapshot.firmware = 1019;
        snapshot.alarms = Some(0);
        snapshot.coolant = Some(3000);
        recall(&dir, current, &mut snapshot);
        snapshot
    };
    let state = recalled(&fanned);
    assert_eq!(
        state.previous_pump,
        coldplate_ipc::d5next::pump_changes(&fanned, &first)
    );
    assert_eq!(state.previous_fan, fan_changes(&fanned, &pumped));
    assert_eq!(state.original_pump, state.previous_pump);
    let mut back = state.pump(&state.previous_pump).unwrap();
    assert_eq!(back.as_report()[0x38..0x41], first.as_report()[0x38..0x41]);
    assert_eq!(back.as_report()[0x96..807], first.as_report()[0x96..807]);
    for (field, _, stored) in fan_fields {
        back.set_fan(field, stored).unwrap();
    }
    assert_eq!(back, first);
    let fan_back = state.fan(&state.previous_fan).unwrap();
    assert_eq!(fan_back, pumped);
    let unpumped = state.pump(&state.previous_pump).unwrap();
    let after_undo = recalled(&unpumped);
    assert_eq!(after_undo.previous_fan, fan_changes(&unpumped, &first));
    assert!(after_undo.previous_pump.is_empty());
    assert_eq!(
        previous(
            &fs::read(dir.join("pump.bin")).unwrap(),
            &fanned,
            Group::Fan
        ),
        None
    );
    assert_eq!(
        previous(
            &fs::read(dir.join("pump.bin")).unwrap(),
            &fanned,
            Group::Pump
        ),
        Some(first.clone())
    );
    let mut moved = fanned.as_report().to_vec();
    moved[0x99] ^= 1;
    seal_report(&mut moved);
    assert_eq!(
        previous(
            &fs::read(dir.join("pump.bin")).unwrap(),
            &Settings::from_report(&moved).unwrap(),
            Group::Pump
        ),
        None
    );
    let rain = fanned
        .with_lighting(true, 90, &Effect::Rain.defaults(0, 0, 0))
        .unwrap();
    let light_pending = dir.join("lighting.pending");
    keep(
        root.path(),
        "demo",
        Group::Lighting,
        &light_pending,
        &fanned,
        &rain,
    )
    .unwrap();
    let state = recalled(&rain);
    assert_eq!(
        state.previous_pump,
        coldplate_ipc::d5next::pump_changes(&rain, &first)
    );
    for lighting in [
        state.previous_lighting.clone(),
        state.original_lighting.clone(),
    ] {
        assert_eq!(state.lighting(&lighting.unwrap()), Ok(fanned.clone()));
    }
}

#[test]
fn a_controller_speed_writes_the_recorded_bytes_and_undo_returns_them() {
    let recorded: [[u8; 10]; 5] = [
        [0x0f, 0xa0, 0x0d, 0xac, 0x03, 0xe8, 0, 0x05, 0, 0x0a],
        [0x09, 0xc4, 0x07, 0xd0, 0x01, 0xf4, 0, 0x0a, 0, 0x0a],
        [0x05, 0x78, 0x04, 0xb0, 0, 0, 0, 0x28, 0, 0x14],
        [0x03, 0xe8, 0x03, 0x20, 0, 0, 0, 0x50, 0, 0x1e],
        [0x01, 0xf4, 0x01, 0x2c, 0, 0, 0, 0x64, 0, 0x1e],
    ];
    let mut report = [0xa5; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    for (setup, control) in [(0x2f, 0x41), (0x38, 0x96)] {
        report[setup + 1..setup + 7].copy_from_slice(&[0, 0, 0x27, 0x10, 0x1f, 0x40]);
        report[control..control + 7].copy_from_slice(&[1, 0, 0, 0, 0, 0x0c, 0x80]);
    }
    report[0x320..0x322].fill(0);
    seal_report(&mut report);
    let first = Settings::from_report(&report).unwrap();
    for (group, at) in [(Group::Fan, 0x48), (Group::Pump, 0x9d)] {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("demo");
        fs::create_dir(&dir).unwrap();
        for (choice, bytes) in recorded.iter().enumerate() {
            let factors = crate::fans::speed_factors(2 - choice as i32);
            assert_eq!(crate::fans::factors_choice(factors), choice);
            let changes: Vec<_> = FanField::FACTORS
                .into_iter()
                .zip(factors)
                .map(|(field, value)| coldplate_ipc::SettingChange {
                    name: field.name(),
                    value,
                })
                .collect();
            let recalled = |current: &Settings| {
                let mut snapshot = Snapshot::new(&Status::default(), current);
                snapshot.firmware = 1027;
                snapshot.alarms = Some(0);
                snapshot.coolant = Some(3000);
                recall(&dir, current, &mut snapshot);
                snapshot
            };
            let write = |state: &Snapshot, changes: &[_]| match group {
                Group::Fan => state.fan(changes).unwrap(),
                _ => state.pump(changes).unwrap(),
            };
            let chosen = write(&recalled(&first), &changes);
            let mut expected = report;
            expected[at..at + 10].copy_from_slice(bytes);
            seal_report(&mut expected);
            assert_eq!(chosen.as_report(), expected);

            let pending = dir.join(format!("{}.pending", group.stem()));
            keep(root.path(), "demo", group, &pending, &first, &chosen).unwrap();
            let state = recalled(&chosen);
            let (previous, original) = match group {
                Group::Fan => (&state.previous_fan, &state.original_fan),
                _ => (&state.previous_pump, &state.original_pump),
            };
            assert_eq!(write(&state, previous), first);
            assert_eq!(write(&state, original), first);
        }
    }
}

#[test]
fn alarm_limit_undo_stays_apart_from_the_other_groups() {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[0x324..0x326].copy_from_slice(&7000_i16.to_be_bytes());
    seal_report(&mut report);
    let before = Settings::from_report(&report).unwrap();
    let after = before.with_alarm_limit(4000).unwrap();
    let pair = [before.as_report(), after.as_report()].concat();
    assert_eq!(previous(&pair, &after, Group::Alarms), Some(before.clone()));
    assert_eq!(previous(&pair, &after, Group::Calibration), None);
    assert_eq!(previous(&pair, &before, Group::Alarms), None);
    assert_eq!(
        previous(&pair, &after.with_alarm_limit(4100).unwrap(), Group::Alarms),
        None
    );
    let mut unknown = after.as_report().to_vec();
    unknown[0x320] ^= 1;
    seal_report(&mut unknown);
    assert_eq!(
        previous(
            &pair,
            &Settings::from_report(&unknown).unwrap(),
            Group::Alarms
        ),
        None
    );
    let calibrated = after.with_offset(75).unwrap();
    assert_eq!(previous(&pair, &calibrated, Group::Alarms), Some(before));
    let offsets = [after.as_report(), calibrated.as_report()].concat();
    assert_eq!(
        previous(&offsets, &calibrated, Group::Calibration),
        Some(after.clone())
    );
    assert_eq!(previous(&offsets, &calibrated, Group::Alarms), None);
    assert_eq!(
        previous(
            &offsets,
            &calibrated.with_alarm_limit(4500).unwrap(),
            Group::Calibration
        ),
        Some(after.clone())
    );
    let mut fan = after.clone();
    fan.set_fan(FanField::Power, 5150).unwrap();
    let fans = [after.as_report(), fan.as_report()].concat();
    assert_eq!(
        previous(&fans, &fan.with_alarm_limit(4500).unwrap(), Group::Fan),
        Some(after.clone())
    );
    let mut light = Lighting::from(&after);
    light.enabled = false;
    light.brightness = 157;
    let dim = light.apply_to(&after).unwrap();
    let lights = [after.as_report(), dim.as_report()].concat();
    assert_eq!(
        previous(
            &lights,
            &dim.with_alarm_limit(4500).unwrap(),
            Group::Lighting
        ),
        Some(after)
    );
}

#[test]
fn alarm_and_display_undo_return_their_whole_page() {
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[0x09] = 10;
    report[0x0d] = 3;
    report[0x322..0x324].copy_from_slice(&450_u16.to_be_bytes());
    report[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
    seal_report(&mut report);
    let before = Settings::from_report(&report).unwrap();
    let alarms = before
        .with_alarm(AlarmField::Buzzer, 1)
        .and_then(|next| next.with_alarm(AlarmField::FlowLimit, 600))
        .unwrap();
    let shown = alarms
        .with_display(DisplayField::Rotate, 1)
        .and_then(|next| next.with_display(DisplayField::Page(1), 0))
        .unwrap();
    let first = [before.as_report(), alarms.as_report()].concat();
    let second = [alarms.as_report(), shown.as_report()].concat();
    assert_eq!(previous(&first, &shown, Group::Alarms), Some(before));
    assert_eq!(previous(&first, &shown, Group::Display), None);
    assert_eq!(previous(&second, &shown, Group::Display), Some(alarms));
    assert_eq!(previous(&second, &shown, Group::Alarms), None);
}

#[test]
fn interrupted_pump_save_keeps_the_last_confirmed_undo_until_verified() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("demo");
    let pending = dir.join("pump.pending");
    let saved = dir.join("pump.bin");
    let pump = |power: u16| {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x32..0x34].copy_from_slice(&10000_u16.to_be_bytes());
        report[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        report[0x97..0x99].copy_from_slice(&power.to_be_bytes());
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    };
    let offered = |power| {
        let current = pump(power);
        let mut snap = Snapshot::new(&Status::default(), &current);
        recall(&dir, &current, &mut snap);
        snap.previous_pump.first().map(|change| change.value)
    };
    let first = keep(
        root.path(),
        "demo",
        Group::Pump,
        &pending,
        &pump(7000),
        &pump(6000),
    )
    .unwrap();
    confirm_pair(&pending, &first).unwrap();
    let next = keep(
        root.path(),
        "demo",
        Group::Pump,
        &pending,
        &pump(6000),
        &pump(4500),
    )
    .unwrap();
    assert_eq!(offered(6000), Some(7000));
    assert_eq!(offered(4500), Some(6000));
    assert_eq!(offered(4600), None);
    let third = keep(
        root.path(),
        "demo",
        Group::Pump,
        &pending,
        &pump(4500),
        &pump(4100),
    )
    .unwrap();
    assert_eq!(offered(4100), Some(4500));
    let refused = staged_transfer::<()>(&pending, &third, || Err(Failure::Refused(changed())));
    assert!(matches!(refused, Err(Failure::Refused(_))));
    assert_eq!(fs::read(&saved).unwrap(), first);
    assert_eq!(offered(6000), Some(7000));
    assert_eq!(offered(4500), Some(6000));
    assert_eq!(offered(4100), None);
    assert_eq!(offered(4600), None);

    keep(
        root.path(),
        "demo",
        Group::Pump,
        &pending,
        &pump(4500),
        &pump(4100),
    )
    .unwrap();
    let last = keep(
        root.path(),
        "demo",
        Group::Pump,
        &pending,
        &pump(4100),
        &pump(4000),
    )
    .unwrap();
    let failed = staged_transfer::<()>(&pending, &last, || Err(Failure::Refused(changed())));
    assert!(matches!(failed, Err(Failure::Refused(_))));
    assert_eq!(offered(4000), None);
    assert_eq!(offered(4100), Some(4500));
    assert_eq!(offered(4600), None);
    assert_eq!(offered(6000), Some(7000));
    assert_eq!(offered(4500), Some(6000));
    let wrong = [pump(2000).as_report(), pump(4500).as_report()].concat();
    fs::write(&pending, wrong).unwrap();
    assert!(confirm_pair(&pending, &next).is_err());
    assert_eq!(fs::read(&saved).unwrap(), first);
    write_pair(&pending, &next).unwrap();
    confirm_pair(&pending, &next).unwrap();
    assert_eq!(fs::read(&saved).unwrap(), next);
    assert!(!pending.exists());
    assert!(!pending.with_extension("interrupted").exists());
    assert_eq!(offered(4500), Some(6000));
    assert_eq!(offered(6000), None);
}

#[test]
fn only_an_uncertain_transfer_keeps_the_reviewed_pending_pair() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("pump.pending");
    let pair = b"reviewed";
    for sent in [false, true] {
        write_pair(&path, pair).unwrap();
        let result = staged_transfer(&path, pair, || {
            fs::write(&path, b"replaced").unwrap();
            let refused = std::io::Error::other(hidraw::Unsent(changed()));
            let error = if sent {
                coldplate_device::Error::from(refused)
            } else {
                coldplate_device::Error::Unsent(refused)
            };
            Err::<(), _>(Failure::of_write(error, &uncertain()))
        });
        assert_eq!(matches!(result, Err(Failure::Unconfirmed(_))), sent);
        let saved = fs::read_dir(root.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.path() != path)
            .map(|entry| fs::read(entry.path()).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(saved, vec![b"replaced".to_vec(); if sent { 2 } else { 1 }]);
        if sent {
            assert_eq!(fs::read(&path).unwrap(), pair);
        } else {
            assert!(!path.exists());
        }
    }
}

#[test]
fn a_closed_window_blocks_transfer_even_with_unread_commands() {
    use std::io::{Read, Write};
    use std::net::Shutdown;

    let (mut server, mut window) = UnixStream::pair().unwrap();
    let connected = Arc::new(AtomicBool::new(true));
    let connection = Connection::new(&connected, &server).unwrap();
    window.write_all(b"queued").unwrap();
    assert!(connection.active());
    let plugged = Arc::new(());
    let awake = Arc::downgrade(&plugged);
    assert_eq!(connection.check(&awake, false), Ok(()));
    window.shutdown(Shutdown::Write).unwrap();
    assert!(!connection.active());
    assert_eq!(
        connection.check(&awake, false),
        Err(crate::reviews::closed("D5 NEXT"))
    );
    assert_eq!(connection.check(&awake, true), Ok(()));
    drop(plugged);
    assert_eq!(connection.check(&awake, false), Err(changed()));
    assert_eq!(connection.check(&awake, true), Err(changed()));
    let mut input = Vec::new();
    server.read_to_end(&mut input).unwrap();
    assert_eq!(input, b"queued");
    drop(window);
    assert!(!connection.active());

    let (peer, _other) = UnixStream::pair().unwrap();
    let fresh = Connection::new(&connected, &peer).unwrap();
    assert!(fresh.active());
    connected.store(false, Ordering::Release);
    assert!(!fresh.active());
}

#[test]
fn profiles_start_as_copies_and_an_undo_never_crosses_a_switch() {
    let root = tempfile::tempdir().unwrap();
    let store = ProfileStore::new(root.path(), "pump");
    let mut bytes = [0; SETTINGS_REPORT_LEN];
    bytes[0] = SETTINGS_REPORT_ID;
    seal_report(&mut bytes);
    let numberless = Settings::from_report(&bytes).unwrap();
    fill_profiles(&store, &numberless).unwrap();
    assert!(stored(&store).iter().all(|kept| kept.settings.is_none()));
    bytes[0x326] = 2;
    seal_report(&mut bytes);
    let current = Settings::from_report(&bytes).unwrap();
    fill_profiles(&store, &current).unwrap();
    let louder = current.with_offset(100).unwrap();
    save_profile(&store, 3, &louder).unwrap();
    let mut boosted = bytes;
    boosted[0x2f] = 0x03;
    boosted[0x36..0x38].copy_from_slice(&1800_u16.to_be_bytes());
    boosted[0x3f..0x41].copy_from_slice(&4800_u16.to_be_bytes());
    seal_report(&mut boosted);
    let boosted = Settings::from_report(&boosted).unwrap();
    save_profile(&store, 4, &boosted).unwrap();
    store.rename(3, " Summer ").unwrap();
    fill_profiles(&store, &current).unwrap();
    let kept = stored(&store);
    assert_eq!(kept.len(), 4);
    assert_eq!(kept[2].name, "Summer");
    for (number, kept) in (1..).zip(&kept) {
        let source = match number {
            3 => &louder,
            4 => &boosted,
            _ => &current,
        };
        let expected = source.with_profile(number).unwrap();
        assert_eq!(
            kept.settings,
            Some(hex::encode(expected.as_report())),
            "{number}"
        );
        assert!(kept.saved_at.is_some());
    }

    let switched = louder.with_profile(3).unwrap();
    let dir = root.path().join("undo");
    fs::create_dir(&dir).unwrap();
    let pair = [current.as_report(), louder.as_report()].concat();
    fs::write(dir.join("last.bin"), &pair).unwrap();
    let offered = |settings: &Settings| {
        let status = Status {
            firmware: 1027,
            ..Default::default()
        };
        described(&status, settings, &dir, &store).previous
    };
    assert_eq!(offered(&louder), Some(0));
    assert_eq!(offered(&switched), None);
    let whole = [current.as_report(), switched.as_report()].concat();
    assert_eq!(
        previous(&whole, &switched, Group::Profile),
        Some(current.clone())
    );
    assert_eq!(previous(&whole, &louder, Group::Profile), None);
    let mut review = described(&Status::default(), &current, &dir, &store);
    let latest = review.clone();
    assert!(Group::Profile.same_choices(&review, &latest));
    review.profiles[1].name = "Other".into();
    assert!(!Group::Profile.same_choices(&review, &latest));
}

#[test]
fn names_keep_their_own_undo_through_failed_saves_and_leave_the_settings_history_alone() {
    use coldplate_ipc::d5next::names::Change;
    use coldplate_proto::d5next::{NAMES_REPORT_ID, NAMES_REPORT_LEN, NameSlot, Names};

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("demo");
    let named = |name: &str| {
        let mut report = [0; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        report[2] = 3;
        report[387..389].copy_from_slice(b"K\xfc");
        seal_report(&mut report);
        let mut names = Names::from_report(&report).unwrap();
        names.set(NameSlot::Pump, name).unwrap();
        names
    };
    let mut report = [0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    seal_report(&mut report);
    let settings = Settings::from_report(&report).unwrap();
    let offered = |name| {
        let seen = names::described(&Status::default(), &settings, &named(name), &dir);
        let single = |changes: Vec<Change>| {
            assert!(changes.iter().all(|change| change.slot == "pump"));
            changes.into_iter().next().map(|change| change.name)
        };
        (single(seen.previous), single(seen.original))
    };
    let some = |name: &str| Some(name.to_owned());
    let pending = dir.join("names.pending");
    let keep = |from, to| names::keep(root.path(), "demo", &named(from), &named(to)).unwrap();

    let first = keep("", "Loop");
    confirm_pair(&pending, &first).unwrap();
    assert_eq!(offered("Loop"), (some(""), some("")));
    let lost = keep("Loop", "Lost");
    let unsure = staged_transfer::<()>(&pending, &lost, || {
        Err(Failure::Unconfirmed(names::uncertain()))
    });
    assert!(matches!(unsure, Err(Failure::Unconfirmed(_))));
    assert_eq!(offered("Lost"), (some("Loop"), some("")));
    assert_eq!(offered("Loop"), (some(""), some("")));
    let refused = keep("Lost", "Refused");
    let stopped = staged_transfer::<()>(&pending, &refused, || Err(Failure::Refused(changed())));
    assert!(matches!(stopped, Err(Failure::Refused(_))));
    assert_eq!(offered("Lost"), (some("Loop"), some("")));
    assert_eq!(offered("Refused"), (None, some("")));
    assert_eq!(offered(""), (None, None));
    assert!(!dir.join("original.bin").exists());
    let mut snapshot = Snapshot::new(&Status::default(), &settings);
    recall(&dir, &settings, &mut snapshot);
    assert_eq!(snapshot, Snapshot::new(&Status::default(), &settings));
}

#[test]
fn pump_fan_sensor_alarm_and_profile_saves_never_ask_for_the_next_change() {
    for group in Group::PAGES.into_iter().chain([Group::Profile]) {
        let early = group == Group::Display || group == Group::Lighting;
        assert_eq!(group.takes_the_next_change(), early, "{}", group.stem());
    }
}
