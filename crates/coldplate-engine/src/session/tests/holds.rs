use super::*;

fn saves(f: &Fixture) -> usize {
    f.port.log.iter().filter(|op| *op == "save").count()
}

fn reopen(f: &mut Fixture) {
    if f.session.take_reopen() {
        f.session.disconnected();
        f.session.connected(&mut f.port, octo()).unwrap();
    }
}

fn put_back(f: &mut Fixture, profile: u8) -> Outcome {
    handle(
        f,
        Request::SwitchProfile {
            profile,
            alarm_now: false,
            put_back: None,
        },
    )
}

fn rename(f: &mut Fixture) -> Outcome {
    let request = Request::SetName {
        slot: "fan6".into(),
        name: "Rear".into(),
    };
    handle(f, request)
}

fn pump_written(f: &mut Fixture) -> Settings {
    let first = f.port.settings.clone();
    handle(
        f,
        Request::SetName {
            slot: "fan7".into(),
            name: "Pump".into(),
        },
    );
    handle(f, set("fan7.mode", 0));
    handle(f, set("fan7.power", 3000));
    sample_report(f, 1, &before_restart());
    sample_report(f, 2, &later(&before_restart(), 1, None));
    first
}

#[test]
fn a_restart_reported_only_after_the_save_was_due_holds_nothing_and_the_pump_goes_back() {
    let mut f = fixture();
    let first = pump_written(&mut f);
    f.port.settings = first;
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 0);
    sample_report(&mut f, 3, &after_restart());
    sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    reopen(&mut f);
    assert!(!f.session.device.as_ref().unwrap().save_held);
    assert_eq!(put_back(&mut f, 1).reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_restart_not_confirmed_keeps_the_owed_save_for_later() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    let written = f.port.settings.checksum();
    sample_report(&mut f, 1, &later(&before_restart(), 0, Some(written)));
    sample_report(&mut f, 2, &later(&before_restart(), 1, Some(written)));
    sample_report(&mut f, 3, &later(&after_restart(), 0, Some(written)));
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 0);
    sample_report(&mut f, 4, &later(&before_restart(), 3, Some(written)));
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(saves(&f), 1);
}

#[test]
fn two_restarts_in_a_row_each_let_the_pump_go_back_without_saving_in_between() {
    let mut f = fixture();
    let first = pump_written(&mut f);
    f.port.settings = first.clone();
    sample_report(&mut f, 3, &after_restart());
    sample_report(&mut f, 4, &later(&after_restart(), 1, None));
    reopen(&mut f);
    assert_eq!(put_back(&mut f, 1).reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    let put = f.port.settings.checksum();
    sample_report(&mut f, 5, &later(&after_restart(), 2, Some(put)));
    sample_report(&mut f, 5, &later(&after_restart(), 3, Some(put)));
    let status = coldplate_proto::octo::Status::parse(&after_restart()).unwrap();
    let mut second = later(&after_restart(), 4, Some(first.checksum()));
    second[0x18..0x1C].copy_from_slice(&(status.starts + 1).to_be_bytes());
    second[0x14..0x18].copy_from_slice(&5u32.to_be_bytes());
    f.port.settings = first;
    f.port.log.clear();
    sample_report(&mut f, 6, &second);
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 0, "{:?}", f.port.log);
    sample_report(&mut f, 7, &later(&second, 1, None));
    reopen(&mut f);
    assert_eq!(put_back(&mut f, 1).reply, [Event::Done]);
    assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
}

#[test]
fn a_hold_after_a_failed_save_ends_at_a_restart_and_nothing_is_saved_unasked() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    let first_settings = f.port.settings.clone();
    let first_names = f.port.names.clone();
    f.port.fail_saves = true;
    assert!(matches!(&rename(&mut f).reply[..], [Event::Failed { .. }]));
    f.port.fail_saves = false;
    let device = f.session.device.as_ref().unwrap();
    assert!(device.save_held && device.held_by_change.is_none());
    f.port.settings = first_settings;
    f.port.names = first_names.clone();
    sample_report(&mut f, 3, &after_restart());
    sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    assert!(!f.session.device.as_ref().unwrap().save_held);
    reopen(&mut f);
    assert_eq!(f.session.device.as_ref().unwrap().names, first_names);
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 3)
        .unwrap();
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn after_an_uncertain_rename_and_a_restart_the_next_change_is_written_and_saved_once() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    sample_report(&mut f, 2, &later(&before_restart(), 1, None));
    let first = f.port.settings.clone();
    let first_names = f.port.names.clone();
    f.port.lose_names_reply = true;
    assert!(matches!(&rename(&mut f).reply[..], [Event::Failed { .. }]));
    f.port.lose_names_reply = false;
    let device = f.session.device.as_ref().unwrap();
    assert!(device.save_held && device.held_by_change.is_none());
    f.port.names = first_names.clone();
    f.port.settings = first.clone();
    sample_report(&mut f, 3, &after_restart());
    sample_report(&mut f, 3, &later(&after_restart(), 1, None));
    reopen(&mut f);
    let device = f.session.device.as_ref().unwrap();
    assert!(!device.save_held);
    assert_eq!(device.settings, first);
    assert_eq!(device.names, first_names);
    f.port.log.clear();
    assert_eq!(handle(&mut f, set("fan8.power", 600)).reply, [Event::Done]);
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
    assert_eq!(f.port.log, ["write settings", "save"]);
}

#[test]
fn a_rename_with_no_save_owed_checks_the_reports_and_saves_at_once() {
    let mut f = fixture();
    f.port.log.clear();
    f.port.looked.clear();
    assert_eq!(rename(&mut f).reply, [Event::Done]);
    assert_eq!(f.port.looked, ["read names"]);
    assert_eq!(f.port.log, ["write names", "save"]);
}

#[test]
fn a_rename_whose_settings_read_fails_while_a_save_is_owed_saves_nothing_and_holds() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port.log.clear();
    f.port.fail_reads = true;
    rename(&mut f);
    f.port.fail_reads = false;
    assert_eq!(saves(&f), 0, "{:?}", f.port.log);
    assert!(f.session.device.as_ref().unwrap().save_held);
}

#[test]
fn a_software_sensor_rename_with_changed_settings_saves_nothing() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 900)
        .unwrap();
    f.port.log.clear();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    assert_eq!(saves(&f), 0, "{:?}", f.port.log);
}
