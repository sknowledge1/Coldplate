use super::*;

#[test]
fn a_setting_change_is_written_and_saved_once_things_are_quiet() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    assert_eq!(fan8_power(&f.port), 500);
    assert_eq!(f.port.log, ["write settings"]);

    f.session
        .tick(
            Some(&mut f.port),
            f.start + SAVE_DELAY - Duration::from_millis(1),
        )
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_pending_save_stays_with_each_octo_across_disconnects() {
    let mut f = fixture();
    let mut other = FakePort::new();
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    let later = f.start + Duration::from_secs(1);
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.disconnected();
    f.session.connected(&mut other, second.clone()).unwrap();
    f.session
        .handle(set("fan8.power", 700), Some(&mut other), later);
    f.session.disconnected();

    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    f.session.disconnected();
    f.session.connected(&mut other, second).unwrap();
    f.session
        .tick(Some(&mut other), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(other.log, ["write settings"]);
    f.session
        .tick(Some(&mut other), later + SAVE_DELAY)
        .unwrap();
    assert_eq!(other.log, ["write settings", "save"]);
}

#[test]
fn identical_reports_from_another_octo_do_not_release_a_save() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.session.disconnected();
    let mut other = FakePort::new();
    other.settings = f.port.settings.clone();
    other.names = f.port.names.clone();
    let second = DeviceInfo {
        serial: "12345-00099".into(),
        ..octo()
    };
    f.session.connected(&mut other, second).unwrap();
    f.session.save_now(&mut other).unwrap();
    assert!(other.log.is_empty());
    f.session.disconnected();

    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
        .unwrap();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session.save_now(&mut f.port).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_save_still_owed_at_a_disconnect_is_dropped_when_the_device_comes_back_changed() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 700), Some(&mut f.port), f.start);
    f.session.disconnected();
    let mut restarted = FakePort::new();
    f.session.connected(&mut restarted, octo()).unwrap();
    f.session
        .tick(Some(&mut restarted), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(restarted.log.is_empty(), "{:?}", restarted.log);
}

#[test]
fn a_new_name_is_saved_before_the_request_finishes() {
    let mut f = fixture();
    let request = Request::SetName {
        slot: "fan8".into(),
        name: "Rear fan".into(),
    };
    f.session.handle(request, Some(&mut f.port), f.start);
    assert_eq!(
        f.port
            .names
            .get(NameSlot::Fan(Fan::from_number(8).unwrap())),
        "Rear fan"
    );
    assert_eq!(f.port.log, ["write names", "save"]);

    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write names", "save"]);
}

#[test]
fn going_to_sleep_with_a_save_still_owed_sends_it_at_once() {
    let mut f = fixture();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty(), "nothing owed, nothing sent");
    f.session.woke();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"], "saved once only");
}

#[test]
fn a_save_that_fails_before_sleep_is_sent_when_the_device_is_back() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.port.fail_saves = true;
    assert!(f.session.going_to_sleep(Some(&mut f.port)).is_err());
    f.session.disconnected();
    f.port.fail_saves = false;
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_save_stays_owed_when_the_device_comes_back_but_its_profiles_cannot_be_read() {
    let mut f = fixture();
    f.session
        .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
    f.session.disconnected();
    let profile = f._dir.path().join("data/profiles/12345-00042/profile1.bin");
    fs::remove_file(&profile).unwrap();
    fs::create_dir(&profile).unwrap();
    assert!(f.session.connected(&mut f.port, octo()).is_err());
    fs::remove_dir(&profile).unwrap();
    f.session.connected(&mut f.port, octo()).unwrap();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

fn held_in(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::OctoSaveHeld { held: true }))
}

#[test]
fn a_due_save_is_held_when_the_octo_holds_other_settings_than_were_written() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    let events = f
        .session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
    assert_eq!(
        f.session.device.as_ref().unwrap().settings,
        f.port.settings,
        "the window is shown what the OCTO holds"
    );
    assert!(matches!(
        &handle(&mut f, set("fan8.power", 600)).reply[..],
        [Event::Failed { .. }]
    ));
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_due_save_is_held_when_only_the_names_changed_since_the_write() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .names
        .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
        .unwrap();
    let events = f
        .session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
}

#[test]
fn a_save_at_sleep_is_held_when_the_octo_holds_other_settings_than_were_written() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(f.port.log, ["write settings"]);
    assert!(held_in(&events), "{events:?}");
}

#[test]
fn a_due_save_whose_reports_cannot_be_read_is_not_sent() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port.fail_reads = true;
    assert!(
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .is_err()
    );
    assert_eq!(f.port.log, ["write settings"]);
}

#[test]
fn a_write_whose_answer_was_lost_is_not_saved() {
    let mut f = fixture();
    assert_eq!(
        handle(&mut f, set("fan8.power", 4200)).reply,
        vec![Event::Done]
    );
    f.port.lose_answers = true;
    let result = handle(&mut f, set("fan8.power", 4300));
    assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
    assert_eq!(fan8_power(&f.port), 4300);
    f.port.lose_answers = false;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(
        !f.port.log.iter().any(|op| op == "save"),
        "saved an unconfirmed change: {:?}",
        f.port.log
    );
}
