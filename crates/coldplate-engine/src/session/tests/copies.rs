use super::*;

fn kept_folder(f: &Fixture) -> PathBuf {
    f.session.folders.before_write.join(format!(
        "octo-{:08x}",
        coldplate_ipc::short_hash("12345-00042")
    ))
}

fn copies(f: &Fixture, kind: &str) -> Vec<Vec<u8>> {
    let Ok(entries) = fs::read_dir(kept_folder(f)) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(kind))
        .collect();
    paths.sort();
    paths.iter().map(|path| fs::read(path).unwrap()).collect()
}

fn no_room_for_copies(f: &Fixture) {
    fs::create_dir_all(&f.session.folders.before_write).unwrap();
    fs::remove_dir_all(kept_folder(f)).ok();
    fs::write(kept_folder(f), b"").unwrap();
}

fn logged(f: &Fixture) -> String {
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
    fs::create_dir_all(kept_folder(&f)).unwrap();
    for minute in 10..40 {
        let old = kept_folder(&f).join(format!("2026-01-01T00-{minute}-00.000Z-feature-03.bin"));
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
