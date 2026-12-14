use super::*;
use coldplate_ipc::farbwerk::Snapshot;
use coldplate_ipc::{MOST_REQUEST_LINE, read_message};
use coldplate_proto::checksum::seal_report;
use coldplate_proto::farbwerk360::{
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN,
};
use std::io::Cursor;

type Fake = crate::Service<Cursor<Vec<u8>>, Vec<u8>>;

fn lighting() -> Settings {
    let mut report = settings(0, 0).as_report().to_vec();
    report[19..27].copy_from_slice(&[15, 1, 0xf0, 0, 0, 0, 0xff, 0xff]);
    report[1419] = 1;
    seal_report(&mut report);
    Settings::from_report(&report).unwrap()
}

fn fake(protocol: u32, answers: &[(&str, u32, Result<Snapshot, String>)]) -> Fake {
    let mut lines = Vec::new();
    let hello = Event::Hello {
        version: String::new(),
        protocol,
        newer_settings: None,
    };
    write_message(&mut lines, &hello).unwrap();
    for (serial, query, result) in answers {
        write_message(&mut lines, &Event::Done).unwrap();
        let answer = Event::Farbwerk360Settings {
            serial: (*serial).into(),
            query: *query,
            result: result.clone(),
        };
        write_message(&mut lines, &answer).unwrap();
    }
    crate::Service {
        reader: Cursor::new(lines),
        writer: Vec::new(),
    }
}

fn sent(service: Fake) -> Vec<Request> {
    let mut sent = Cursor::new(service.writer);
    std::iter::from_fn(|| read_message::<Request>(&mut sent, MOST_REQUEST_LINE).unwrap()).collect()
}

fn settings(offset: i16, unknown: u8) -> Settings {
    let mut report = vec![0; SETTINGS_REPORT_LEN];
    report[0] = SETTINGS_REPORT_ID;
    report[2] = 1;
    report[8..10].copy_from_slice(&offset.to_be_bytes());
    report[14..16].copy_from_slice(&(-offset).to_be_bytes());
    report[0x11] = unknown;
    seal_report(&mut report);
    Settings::from_report(&report).unwrap()
}

#[test]
fn a_restore_of_temperature_offsets_alone_needs_no_unknown_byte_permission() {
    let file = Path::new("feature-03.bin");
    let current = settings(0, 0);
    let wanted = settings(-150, 0);
    let (count, unknown, text) = describe_differences(&current, &wanted);
    assert_eq!((count, unknown), (2, 0));
    assert!(text.contains("sensor1.offset: 0.00 °C -> -1.50 °C"));
    assert!(text.contains("sensor4.offset: 0.00 °C -> 1.50 °C"));
    let no_status = || panic!("known changes need no status report");
    assert!(!check_restore(file, "", &current, &current, true, false, no_status).unwrap());
    assert!(check_restore(file, "", &current, &wanted, true, false, no_status).unwrap());
}

#[test]
fn restoring_raw_bytes_cannot_bypass_temperature_offset_limits() {
    let file = Path::new("feature-03.bin");
    let normal = settings(0, 0);
    let outside = settings(1501, 0);
    for (current, wanted) in [(&normal, &outside), (&outside, &normal)] {
        assert!(check_restore(file, "", current, wanted, true, true, || None).is_err());
    }
    assert!(check_offsets(&outside, &settings(1501, 1)).is_ok());
}

#[test]
fn only_a_kept_copy_for_this_unit_can_reverse_one_controller_change_without_permission() {
    use std::os::unix::fs::symlink;

    let before = lighting();
    let first = Controller::new(0).unwrap();
    let copied = farbwerk::duplicate(&before, first).unwrap();
    let removed = farbwerk::remove(&copied, Controller::new(1).unwrap()).unwrap();
    let twice = farbwerk::duplicate(&copied, first).unwrap();

    let serial = "00000-00004";
    let root = std::env::temp_dir().join(format!("coldplate-farbwerk-undo-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let folder = root.join(format!(
        "farbwerk360-{:08x}",
        coldplate_ipc::short_hash(serial)
    ));
    fs::create_dir(&folder).unwrap();
    let name = "saved-feature-03.bin";
    let file = folder.join(name);
    let alias = root.join("alias");
    symlink(&folder, &alias).unwrap();
    let link = folder.join("linked-feature-03.bin");
    symlink(&file, &link).unwrap();
    let qualifies = |path: &Path| kept_undo(path, &root, serial, &copied, &before);
    assert!(!qualifies(&file));
    fs::write(&file, before.as_report()).unwrap();
    assert!(qualifies(&file));
    let lone = farbwerk::remove(&before, first).unwrap();
    assert!(kept_undo(&file, &root, serial, &lone, &before));
    assert!(qualifies(&alias.join(name)));
    assert!(qualifies(&folder.join("../alias").join(name)));
    assert!(!qualifies(&link));
    for other in [root.join(name), folder.join("renamed.bin")] {
        fs::copy(&file, &other).unwrap();
        assert!(!qualifies(&other));
    }
    let other = "00000-00005";
    let foreign = root.join(format!(
        "farbwerk360-{:08x}",
        coldplate_ipc::short_hash(other)
    ));
    fs::create_dir(&foreign).unwrap();
    fs::copy(&file, foreign.join(name)).unwrap();
    assert!(!qualifies(&foreign.join(name)));
    assert!(!kept_undo(&file, &root, other, &copied, &before));
    fs::remove_dir_all(&foreign).unwrap();
    symlink(&folder, &foreign).unwrap();
    assert!(!kept_undo(
        &foreign.join(name),
        &root,
        other,
        &copied,
        &before
    ));
    assert!(!kept_undo(&file, &root, "", &copied, &before));
    assert!(!kept_undo(&file, &root, serial, &twice, &before));
    let mut offset = before.clone();
    offset.set("sensor1.offset".parse().unwrap(), 25).unwrap();
    assert!(!kept_undo(&file, &root, serial, &offset, &before));
    fs::write(&file, copied.as_report()).unwrap();
    assert!(kept_undo(&file, &root, serial, &removed, &copied));
    fs::write(&file, lone.as_report()).unwrap();
    assert!(kept_undo(&file, &root, serial, &before, &lone));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn restoring_unexplained_bytes_needs_a_matching_status_or_permission() {
    let folder =
        std::env::temp_dir().join(format!("coldplate-farbwerk-restore-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("feature-03.bin");
    let path = folder.join(STATUS_FILE);
    let current = settings(0, 0);
    let wanted = settings(-150, 0xab);
    let (count, unknown, text) = describe_differences(&current, &wanted);
    assert_eq!((count, unknown), (3, 1));
    assert!(text.contains("0x011: 00 -> ab"));
    let mut live = vec![0; STATUS_REPORT_LEN];
    live[0] = STATUS_REPORT_ID;
    live[3..7].copy_from_slice(&[1, 2, 3, 4]);
    let check = |apply, allowed| {
        check_restore(&file, "", &current, &wanted, apply, allowed, || {
            Some(live.clone())
        })
    };
    assert!(!check(false, false).unwrap());
    assert!(check(true, false).is_err());
    assert!(check(true, true).unwrap());
    for byte in [0, 3, 6] {
        let mut other = live.clone();
        other[byte] ^= 1;
        fs::write(&path, other).unwrap();
        assert!(check(true, false).is_err());
    }
    for len in [0, 7, STATUS_REPORT_LEN - 1] {
        fs::write(&path, &live[..len]).unwrap();
        assert!(check(true, false).is_err());
    }
    let mut blank = live.clone();
    blank[3..7].fill(0);
    fs::write(&path, &blank).unwrap();
    assert!(check_restore(&file, "", &current, &wanted, true, false, || Some(blank)).is_err());
    fs::write(&path, &live).unwrap();
    assert!(check_restore(&file, "", &current, &wanted, true, false, || None).is_err());
    assert!(!check(false, true).unwrap());
    assert!(check(true, false).unwrap());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_service_request_reproduces_the_reviewed_change_and_checks_the_undo_copy() {
    let serial = "00000-00004";
    let before = lighting();
    let first = Controller::new(0).unwrap();
    let second = Controller::new(1).unwrap();
    let copied = farbwerk::duplicate(&before, first).unwrap();
    let removed = farbwerk::remove(&copied, second).unwrap();
    let mut different = copied.clone();
    different
        .set(Setting::Led(second, LedField::Intensity(0)), 42)
        .unwrap();
    let moved = farbwerk::move_controller(&before, first, 1, 0).unwrap();
    let effect = farbwerk::copy_effect(&different, first, second).unwrap();
    let lone = farbwerk::remove(&before, first).unwrap();
    for (old, new, slot) in [
        (&before, &copied, Some(Slot::Duplicate { from: 1 })),
        (&copied, &removed, Some(Slot::Remove { led: 2 })),
        (&before, &lone, Some(Slot::Remove { led: 1 })),
        (&lone, &before, Some(Slot::Return { led: 1 })),
        (&before, &moved, None),
        (&different, &effect, None),
    ] {
        let since = if slot.is_some() {
            FARBWERK_360_SLOTS_SINCE
        } else {
            FARBWERK_360_SINCE
        };
        let read = Snapshot::new(1025, old, None);
        let expected = Snapshot::new(1025, new, Some(old));
        let mut service = fake(
            since,
            &[
                ("00000-00005", REVIEW, Err("another farbwerk 360".into())),
                (serial, REVIEW, Ok(read.clone())),
                (serial, WRITE, Ok(expected.clone())),
            ],
        );
        let seen = reviewed(&mut service, serial, since).unwrap();
        assert_eq!(seen, Some((1025, old.clone(), since)));
        let edit = match slot {
            Some(Slot::Return { .. }) => farbwerk::put_back_edit(old, new, REVIEW).unwrap().1,
            _ => farbwerk::edit(old, new, None, REVIEW, slot).unwrap(),
        };
        written_through(&mut service, serial, edit.clone(), &expected).unwrap();
        let request = |query, edit| Request::Farbwerk360Settings {
            serial: serial.into(),
            query,
            edit,
        };
        assert_eq!(
            sent(service),
            [
                Request::Subscribe,
                request(REVIEW, None),
                request(WRITE, Some(edit.clone()))
            ]
        );
        assert_eq!(farbwerk::apply_edit(old, None, &edit).as_ref(), Ok(new));
        for reply in [
            Err("busy".into()),
            Ok(read),
            Ok(Snapshot::new(1025, new, None)),
            Ok(Snapshot::new(1022, new, Some(old))),
        ] {
            let mut failed = fake(since, &[(serial, WRITE, reply)]);
            assert!(written_through(&mut failed, serial, edit.clone(), &expected).is_err());
        }
        let mut busy = fake(since, &[]);
        write_message(
            busy.reader.get_mut(),
            &Event::Failed {
                message: "busy".into(),
            },
        )
        .unwrap();
        assert!(
            written_through(&mut busy, serial, edit.clone(), &expected)
                .unwrap_err()
                .to_string()
                .contains("busy")
        );
        assert_eq!(sent(busy), [request(WRITE, Some(edit))]);

        let stopped = Snapshot::new(1, old, None);
        let mut updating = fake(since, &[(serial, REVIEW, Ok(stopped))]);
        assert!(reviewed(&mut updating, serial, since).is_err());
        assert_eq!(sent(updating), [Request::Subscribe, request(REVIEW, None)]);

        let mut older = fake(since - 1, &[]);
        assert_eq!(reviewed(&mut older, serial, since).unwrap(), None);
        assert_eq!(sent(older), [Request::Subscribe]);
    }
}

#[test]
fn a_sensors_restore_from_a_backup_with_a_removed_controller_stays_a_page_edit() {
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1025,
        demo: false,
    };
    let mut saved = lighting();
    let offset = "sensor1.offset".parse::<Setting>().unwrap();
    saved.set(offset, 150).unwrap();
    let backup = target.open(&target.backup(&saved).unwrap()).unwrap();
    let current = farbwerk::remove(&lighting(), Controller::new(0).unwrap()).unwrap();
    assert!(backup.puts_back(&current));

    let after = backup
        .settings(&current, backup::Page::Sensors)
        .unwrap()
        .unwrap();
    for page in [Some(Page::Sensors), None] {
        let change = backup_change(&backup, &current, page);
        assert!(matches!(change, Change::Page));
        let edit = service_edit(&current, &after, &change).unwrap().unwrap();
        assert_eq!(
            edit,
            farbwerk::edit(&current, &after, None, REVIEW, None).unwrap()
        );
        assert_eq!(edit.slot, None);
        assert_eq!(
            farbwerk::apply_edit(&current, None, &edit).as_ref(),
            Ok(&after)
        );
    }

    let change = backup_change(&backup, &current, Some(Page::Rgbpx));
    assert!(matches!(change, Change::Return(_)));
    let (returned, _) = backup.put_back(&current, REVIEW).unwrap();
    let edit = service_edit(&current, &returned, &change).unwrap().unwrap();
    assert_eq!(edit.slot, Some(Slot::Return { led: 1 }));
    assert_eq!(service_edit(&current, &after, &change), Ok(None));
}

#[test]
fn a_set_reaches_the_service_only_as_the_named_reversible_change() {
    use coldplate_ipc::SettingChange;

    let serial = "00000-00004";
    let before = lighting();
    let mut report = before.as_report().to_vec();
    report[1419] = 21;
    seal_report(&mut report);
    let unknown_table = Settings::from_report(&report).unwrap();
    let setting = |name: &str| name.parse::<Setting>().unwrap();
    let changed = |from: &Settings, wanted: &[(Setting, i32)]| {
        let mut after = from.clone();
        for &(setting, raw) in wanted {
            after.set(setting, raw).unwrap();
        }
        after
    };
    let brightness = setting("rgbpx.brightness");
    let offset = setting("sensor1.offset");
    let twice = [(brightness, 10), (brightness, 99)];
    let offsets = [(offset, 150)];
    let mixed = [(offset, 150), (brightness, 99)];

    assert_eq!(
        named_since(&twice, true, Keep::Copy),
        Some(FARBWERK_360_SINCE)
    );
    assert_eq!(
        named_since(&offsets, true, Keep::Copy),
        Some(FARBWERK_360_OFFSETS_SINCE)
    );
    assert_eq!(
        named_since(&mixed, true, Keep::Copy),
        Some(FARBWERK_360_OFFSETS_SINCE)
    );
    assert_eq!(named_since(&twice, false, Keep::Copy), None);
    assert_eq!(named_since(&twice, true, Keep::Nothing), None);

    let brighter = changed(&before, &twice);
    let edit = named_edit(&before, &brighter, &twice).unwrap();
    let same_offset = [(offset, before.get(offset).unwrap()), (brightness, 99)];
    assert_eq!(
        named_edit(&before, &brighter, &same_offset),
        Some(edit.clone())
    );
    assert_eq!(
        edit.changes,
        [SettingChange {
            name: "rgbpx.brightness".into(),
            value: 99
        }]
    );
    for from in [&before, &unknown_table] {
        assert!(named_edit(from, &changed(from, &offsets), &offsets).is_some());
    }
    for (from, wanted) in [
        (&before, &mixed[..]),
        (&before, &[(setting("rgbpx.led1.p9"), 1)][..]),
        (&before, &[(setting("rgbpx.led1.flags"), 0x40)][..]),
        (&unknown_table, &twice[..]),
    ] {
        assert!(named_edit(from, &changed(from, wanted), wanted).is_none());
    }

    let expected = Snapshot::new(1025, &brighter, Some(&before));
    let mut service = fake(
        FARBWERK_360_SINCE,
        &[
            (serial, REVIEW, Ok(Snapshot::new(1025, &before, None))),
            (serial, WRITE, Ok(expected.clone())),
        ],
    );
    assert_eq!(
        reviewed(&mut service, serial, FARBWERK_360_SINCE).unwrap(),
        Some((1025, before, FARBWERK_360_SINCE))
    );
    written_through(&mut service, serial, edit.clone(), &expected).unwrap();
    assert_eq!(
        sent(service)[2],
        Request::Farbwerk360Settings {
            serial: serial.into(),
            query: WRITE,
            edit: Some(edit),
        }
    );
    let mut older = fake(FARBWERK_360_OFFSETS_SINCE - 1, &[]);
    assert_eq!(
        reviewed(&mut older, serial, FARBWERK_360_OFFSETS_SINCE).unwrap(),
        None
    );
}
