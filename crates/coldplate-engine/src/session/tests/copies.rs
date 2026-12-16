use super::super::writes::Keeping;
use super::*;

pub(super) fn kept_folder(f: &Fixture) -> PathBuf {
    f.session.folders.before_write.join(format!(
        "octo-{:08x}",
        coldplate_ipc::short_hash("12345-00042")
    ))
}

pub(super) fn copies(f: &Fixture, kind: &str) -> Vec<Vec<u8>> {
    let feature = kind.strip_suffix(".bin").unwrap();
    let requested = format!("{feature}-requested.bin");
    let automatic = format!("{feature}-automatic.bin");
    let mut paths: Vec<PathBuf> = fs::read_dir(kept_folder(f))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.to_string_lossy();
            name.ends_with(&requested) || name.ends_with(&automatic)
        })
        .collect();
    paths.sort();
    paths.iter().map(|path| fs::read(path).unwrap()).collect()
}

pub(super) fn no_room_for_copies(f: &Fixture) {
    fs::create_dir_all(&f.session.folders.before_write).unwrap();
    fs::remove_dir_all(kept_folder(f)).ok();
    fs::write(kept_folder(f), b"").unwrap();
}

pub(super) fn logged(f: &Fixture) -> String {
    fs::read_to_string(f.session.folders.events.join("events.log")).unwrap_or_default()
}

#[test]
fn a_setting_change_keeps_a_copy_of_the_settings_it_replaces() {
    let mut f = fixture();
    let before = f.port.settings.as_report().to_vec();
    handle(&mut f, set("fan8.power", 500));
    assert_eq!(copies(&f, "-feature-03.bin"), [before]);
    assert!(copies(&f, "-feature-08.bin").is_empty());
}

#[test]
fn a_rename_keeps_a_copy_of_the_names_it_replaces() {
    let mut f = fixture();
    let before = f.port.names.as_report().to_vec();
    handle(
        &mut f,
        Request::SetName {
            slot: "fan8".into(),
            name: "Rear".into(),
        },
    );
    assert_eq!(f.port.log, ["write names", "save"]);
    assert_eq!(copies(&f, "-feature-08.bin"), [before]);
    assert!(copies(&f, "-feature-03.bin").is_empty());
}

#[test]
fn an_import_keeps_a_copy_of_both_reports_it_replaces() {
    let mut f = fixture();
    let before = (
        f.port.settings.as_report().to_vec(),
        f.port.names.as_report().to_vec(),
    );
    let (settings, names) = backup(&f);
    let request = import(&f, &settings, Some(&names));
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(copies(&f, "-feature-03.bin"), [before.0]);
    assert_eq!(copies(&f, "-feature-08.bin"), [before.1]);
}

#[test]
fn a_restore_keeps_a_copy_of_the_settings_it_replaces() {
    let mut f = fixture();
    let before = f.port.settings.as_report().to_vec();
    let (settings, _) = backup(&f);
    let request = reviewed(
        &f,
        Change::Restore {
            settings: hex::encode(settings.as_report()),
            force: false,
            alarm_now: false,
        },
    );
    assert_eq!(handle(&mut f, request).reply, [Event::Done]);
    assert_eq!(copies(&f, "-feature-03.bin"), [before]);
}

#[test]
fn a_profile_load_keeps_a_copy_of_the_settings_it_replaces() {
    let mut f = fixture();
    let before = f.port.settings.as_report().to_vec();
    switch_to(&mut f, 2);
    assert_eq!(copies(&f, "-feature-03.bin"), [before]);
}

#[test]
fn copies_stay_few_however_many_changes_are_made() {
    let mut f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    for minute in 10..40 {
        let old = folder.join(format!(
            "2000-01-01T00-{minute}-00.000Z-feature-03-requested.bin"
        ));
        fs::write(old, [minute]).unwrap();
    }
    let before = f.port.settings.as_report().to_vec();
    handle(&mut f, set("fan8.power", 500));
    let kept = copies(&f, "-feature-03.bin");
    assert_eq!(kept.len(), 20);
    assert_eq!(kept.last(), Some(&before));
    assert_eq!(kept.first(), Some(&vec![21]));
}

#[test]
fn a_change_asked_for_is_refused_when_no_copy_can_be_kept() {
    let mut f = fixture();
    no_room_for_copies(&f);
    let outcome = handle(&mut f, set("fan8.power", 500));
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("Nothing was written")),
        "{:?}",
        outcome.reply
    );
    let request = Request::SetName {
        slot: "fan8".into(),
        name: "Rear".into(),
    };
    assert!(matches!(
        &handle(&mut f, request).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn an_automatic_profile_load_is_made_and_logged_when_no_copy_can_be_kept() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    no_room_for_copies(&f);
    sample_report(&mut f, 2, &status_report());
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
    assert!(
        logged(&f).contains("before an automatic change"),
        "{}",
        logged(&f)
    );
}

#[test]
fn a_rename_refused_for_want_of_a_copy_leaves_the_pump_marks_alone() {
    let mut f = fixture();
    let rename = |name: &str| Request::SetName {
        slot: "fan7".into(),
        name: name.into(),
    };
    handle(&mut f, rename("Pump"));
    f.session.config.pump_marks.clear();
    no_room_for_copies(&f);
    assert!(matches!(
        &handle(&mut f, rename("Loop")).reply[..],
        [Event::Failed { .. }]
    ));
    assert!(f.session.config.pump_marks.is_empty());
}

fn keep(f: &Fixture, report: &[u8], keeping: super::super::writes::Keeping<'_>) {
    super::super::writes::keep_before(
        &f.session.folders.before_write,
        "12345-00042",
        report,
        false,
        keeping,
    )
    .unwrap();
}

fn files(f: &Fixture) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(kept_folder(f))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn automatic_copies_alternating_between_two_reports_stay_two_and_leave_an_older_one_alone() {
    let f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    let older = folder.join("2000-01-01T00-00-00.000Z-feature-03-automatic.bin");
    fs::write(&older, b"C").unwrap();
    for report in [b"A", b"B", b"A", b"B"] {
        keep(&f, report, Keeping::Tried(&f.session.events));
    }
    assert_eq!(
        copies(&f, "-feature-03.bin"),
        [b"C".to_vec(), b"A".to_vec(), b"B".to_vec()]
    );
    assert_eq!(fs::read(&older).unwrap(), b"C");
}

#[test]
fn an_asked_copy_equal_to_an_older_copy_but_not_the_newest_is_kept_again_beside_it() {
    let f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    let first = folder.join("2026-01-01T00-00-00.000Z-feature-03-requested.bin");
    fs::write(&first, b"A").unwrap();
    fs::write(
        folder.join("2026-01-02T00-00-00.000Z-feature-03-requested.bin"),
        b"B",
    )
    .unwrap();
    keep(&f, b"A", Keeping::Needed);
    assert_eq!(fs::read(&first).unwrap(), b"A");
    assert_eq!(files(&f).len(), 3, "{:?}", files(&f));
    keep(&f, b"A", Keeping::Needed);
    assert_eq!(files(&f).len(), 3, "{:?}", files(&f));
}

#[test]
fn a_foreign_file_and_a_copy_dated_ahead_neither_stop_a_copy_nor_count() {
    let f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    let foreign = folder.join("my-backup-feature-03-requested.bin");
    fs::write(&foreign, b"A").unwrap();
    let ahead = chrono::Utc::now() + chrono::Duration::hours(1);
    let ahead = folder.join(format!(
        "{}-feature-03-requested.bin",
        ahead.format("%Y-%m-%dT%H-%M-%S%.3fZ")
    ));
    fs::write(&ahead, b"B").unwrap();
    for minute in 10..29 {
        let old = folder.join(format!(
            "2000-01-01T00-{minute}-00.000Z-feature-03-requested.bin"
        ));
        fs::write(old, [minute]).unwrap();
    }
    keep(&f, b"A", Keeping::Needed);
    let names = files(&f);
    assert_eq!(names.len(), 21, "{names:?}");
    assert!(foreign.exists() && ahead.exists(), "{names:?}");
    assert!(!names.contains(&"2000-01-01T00-10-00.000Z-feature-03-requested.bin".to_string()));
    assert_eq!(
        copies(&f, "-feature-03.bin")
            .iter()
            .filter(|copy| copy.as_slice() == b"A")
            .count(),
        2
    );
}

#[test]
fn a_software_sensor_source_is_not_chosen_when_its_rename_cannot_keep_a_copy() {
    let mut f = fixture();
    no_room_for_copies(&f);
    let before = f.session.config.software_sensors.clone();
    let outcome = handle(
        &mut f,
        Request::SetSoftwareSensor {
            sensor: 1,
            source: Some("hwmon/cpu/temp1".into()),
        },
    );
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("Nothing was written")),
        "{:?}",
        outcome.reply
    );
    assert_eq!(f.session.config.software_sensors, before);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn the_answer_that_puts_a_profile_back_is_refused_when_no_copy_can_be_kept() {
    let mut f = fixture();
    let first = f.port.settings.clone();
    handle(&mut f, set("fan8.power", 500));
    f.session.save_now(&mut f.port).unwrap();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    f.port.settings = first;
    let held = sample_report(&mut f, 3, &after_restart());
    assert_eq!(notice_in(&held), None);
    let events = sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    let notice = notice_in(&events).flatten().expect("the user is asked");
    assert!(f.session.take_reopen());
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    no_room_for_copies(&f);
    f.port.log.clear();
    let outcome = handle(
        &mut f,
        Request::SwitchProfile {
            profile: notice.profile,
            alarm_now: false,
            put_back: None,
        },
    );
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { message }] if message.contains("Nothing was written")),
        "{:?}",
        outcome.reply
    );
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn an_octo_change_does_not_remove_a_direct_recovery_copy() {
    let mut f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    let before = f.port.settings.as_report().to_vec();
    for minute in 10..30 {
        let file = folder.join(format!("2000-01-01T00-{minute}-00.000Z-feature-03.bin"));
        fs::write(file, [minute]).unwrap();
    }
    let oldest = folder.join("2000-01-01T00-10-00.000Z-feature-03.bin");
    assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
    assert_eq!(fs::read(&oldest).unwrap(), [10]);
    assert_eq!(copies(&f, "-feature-03.bin"), [before]);
}

#[test]
fn an_automatic_change_leaves_requested_and_direct_recovery_files_alone() {
    let f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    let file = |minute, suffix| {
        folder.join(format!(
            "2000-01-01T00-{minute}-00.000Z-feature-03{suffix}.bin"
        ))
    };
    for minute in 10..30 {
        for suffix in ["", "-requested", "-automatic"] {
            fs::write(file(minute, suffix), [minute]).unwrap();
        }
    }
    keep(&f, b"next", Keeping::Tried(&f.session.events));
    for suffix in ["", "-requested"] {
        for minute in 10..30 {
            assert_eq!(fs::read(file(minute, suffix)).unwrap(), [minute]);
        }
    }
    assert!(!file(10, "-automatic").exists());
    assert_eq!(files(&f).len(), 60);
    assert!(copies(&f, "-feature-03.bin").contains(&b"next".to_vec()));
}

#[test]
fn a_manual_change_leaves_automatic_copies_alone_and_stays_visible_beside_them() {
    let mut f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    for minute in 10..30 {
        let path = folder.join(format!(
            "2000-01-01T00-{minute}-00.000Z-feature-03-automatic.bin"
        ));
        fs::write(path, [minute]).unwrap();
    }
    let before = f.port.settings.as_report().to_vec();
    assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
    let names = files(&f);
    assert_eq!(names.len(), 21);
    assert_eq!(
        names
            .iter()
            .filter(|name| name.ends_with("-automatic.bin"))
            .count(),
        20
    );
    let saved = names
        .iter()
        .find(|name| name.ends_with("-feature-03-requested.bin"))
        .unwrap();
    assert_eq!(fs::read(folder.join(saved)).unwrap(), before);
    assert!(!names.iter().any(|name| name.ends_with("-feature-03.bin")));
}

#[test]
fn a_named_link_is_neither_a_copy_nor_a_candidate_for_removal() {
    let f = fixture();
    let folder = kept_folder(&f);
    fs::create_dir_all(&folder).unwrap();
    let original = folder.join("direct");
    fs::write(&original, b"same").unwrap();
    let link = folder.join("2000-01-01T00-00-00.000Z-feature-03-requested.bin");
    std::os::unix::fs::symlink(&original, &link).unwrap();
    keep(&f, b"same", Keeping::Needed);
    assert_eq!(files(&f).len(), 3);
    for minute in 10..30 {
        let path = folder.join(format!(
            "2000-01-01T00-{minute}-00.000Z-feature-03-requested.bin"
        ));
        fs::write(path, [minute]).unwrap();
    }
    keep(&f, b"new", Keeping::Needed);
    assert!(link.is_symlink());
    assert_eq!(fs::read(link).unwrap(), b"same");
    assert_eq!(files(&f).len(), 22);
}

#[test]
fn an_automatic_change_can_reuse_a_direct_or_requested_copy() {
    let f = fixture();
    let folder = kept_folder(&f);
    keep(&f, b"first", Keeping::Needed);
    keep(&f, b"second", Keeping::Needed);
    fs::write(
        folder.join("2000-01-01T00-00-00.000Z-feature-03.bin"),
        b"direct",
    )
    .unwrap();
    for bytes in [b"direct".as_slice(), b"first", b"second"] {
        keep(&f, bytes, Keeping::Tried(&f.session.events));
    }
    assert_eq!(files(&f).len(), 3);
    assert_eq!(
        copies(&f, "-feature-03.bin"),
        [b"first".to_vec(), b"second".to_vec()]
    );
}
