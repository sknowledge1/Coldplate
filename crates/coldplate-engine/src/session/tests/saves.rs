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
    other.settings = f.port.settings.clone();
    other.names = f.port.names.clone();
    f.session.connected(&mut other, second.clone()).unwrap();
    f.session.save_now(&mut other).unwrap();
    assert!(other.log.is_empty(), "identical reports from another OCTO");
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
fn a_change_to_either_report_while_disconnected_cancels_the_pending_save() {
    for names in [false, true] {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 700));
        f.session.disconnected();
        let fan = Fan::from_number(8).unwrap();
        if names {
            f.port.names.set(NameSlot::Fan(fan), "Rear").unwrap();
        } else {
            f.port.settings.set(Setting::PowerPreset(fan), 500).unwrap();
        }
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert_eq!(f.port.log, ["write settings"], "names changed: {names}");
    }
}

#[test]
fn a_save_that_fails_before_sleep_is_sent_when_the_device_is_back() {
    let mut f = fixture();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty());
    f.session.woke();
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
