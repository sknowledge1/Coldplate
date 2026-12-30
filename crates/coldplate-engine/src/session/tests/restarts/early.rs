use super::*;

const FAN8: &str = "fan8.power";

fn status(starts: u32, uptime: u32, checksum: u16) -> Vec<u8> {
    let mut status = Status::parse(&status_report()).unwrap();
    status.starts = starts;
    status.uptime_deciseconds = uptime;
    status.settings_checksum = checksum;
    status.to_report()
}

fn report(f: &mut Fixture, starts: u32, uptime: u32) -> Vec<Event> {
    let shown = status(starts, uptime, f.port.settings.checksum());
    sample_report(f, u64::from(uptime), &shown)
}

fn service_started_after_the_octo(choice: RestartChoice) -> Fixture {
    let mut f = fixture();
    let mut service = f.session.config.service.clone();
    service.restart = choice;
    handle(&mut f, Request::SetService { settings: service });
    report(&mut f, 7, 5_000);
    report(&mut f, 7, 5_010);
    f.session.keep_state();
    f.session.disconnected();
    f.port.opened = Some((8, 100));
    let session = Session::new(
        f.session.config.clone(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    f.session = session;
    f.session.connected(&mut f.port, octo()).unwrap();
    f.port.log.clear();
    f
}

fn change_after(f: &mut Fixture, starts: u32, uptime: u32, reports: u32) {
    for seen in 0..reports {
        report(f, starts, uptime + 10 * seen);
    }
    if reports == 1 {
        let before = f.port.settings.clone();
        let refused = handle(f, set(FAN8, 3500)).reply;
        assert!(matches!(refused[..], [Event::Failed { .. }]), "{refused:?}");
        assert_eq!(f.port.settings, before);
        assert!(f.port.log.is_empty());
        report(f, starts, uptime + 10);
    }
    assert_eq!(handle(f, set(FAN8, 3500)).reply, [Event::Done]);
}

fn later_save(f: &mut Fixture) {
    f.session
        .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
        .unwrap();
}

#[test]
fn a_change_right_after_the_service_starts_is_saved_on_an_octo_that_started_again() {
    for choice in [
        RestartChoice::Ask,
        RestartChoice::PutBack,
        RestartChoice::Nothing,
    ] {
        for reports_before in 0..3 {
            let mut f = service_started_after_the_octo(choice);
            change_after(&mut f, 8, 110, reports_before);
            for seen in 2..5 {
                report(&mut f, 8, 110 + 10 * seen);
            }
            later_save(&mut f);
            assert_eq!(fan8_power(&f.port), 3500);
            assert_eq!(
                f.port.log,
                ["write settings", "save"],
                "{choice:?}, {reports_before} reports before the change: {}",
                super::super::copies::logged(&f)
            );
            assert!(!super::super::copies::logged(&f).contains("that change is gone"));
        }
    }
}

fn log_of(f: &Fixture) -> String {
    super::super::copies::logged(f)
}

fn off_and_on(f: &mut Fixture, saved: &Settings, starts: u32) {
    f.session.disconnected();
    f.port.settings = saved.clone();
    f.port.opened = Some((starts, 5));
    f.session.connected(&mut f.port, octo()).unwrap();
    f.port.log.clear();
}

#[test]
fn a_restart_between_the_early_change_and_its_save_still_drops_it() {
    for reports_before in 0..3 {
        let mut f = service_started_after_the_octo(RestartChoice::Nothing);
        let saved = f.port.settings.clone();
        change_after(&mut f, 8, 110, reports_before);
        off_and_on(&mut f, &saved, 9);
        for seen in 0..4 {
            report(&mut f, 9, 10 + 10 * seen);
        }
        later_save(&mut f);
        assert_eq!(f.port.settings, saved);
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        assert!(!f.session.device.as_ref().unwrap().save_held);
        assert!(!f.session.device.as_ref().unwrap().save_marker.pending());
        assert!(log_of(&f).contains("no unsaved change is held any more"));
    }
}

#[test]
fn a_running_service_saves_what_was_changed_after_the_octo_came_back() {
    for reports_before in 0..3 {
        let mut f = fixture();
        report(&mut f, 7, 5_000);
        report(&mut f, 7, 5_010);
        let saved = f.port.settings.clone();
        off_and_on(&mut f, &saved, 8);
        change_after(&mut f, 8, 10, reports_before);
        for seen in 2..5 {
            report(&mut f, 8, 10 + 10 * seen);
        }
        later_save(&mut f);
        assert_eq!(f.port.log, ["write settings", "save"], "{}", log_of(&f));
    }
}

#[test]
fn an_owed_save_from_before_the_restart_is_dropped_even_when_the_settings_match() {
    let mut f = fixture();
    report(&mut f, 7, 5_000);
    report(&mut f, 7, 5_010);
    handle(&mut f, set(FAN8, 3500));
    let same = f.port.settings.clone();
    off_and_on(&mut f, &same, 8);
    report(&mut f, 8, 10);
    report(&mut f, 8, 20);
    later_save(&mut f);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert!(log_of(&f).contains("that change is gone"));
}

#[test]
fn an_early_change_survives_a_short_loss_of_the_connection() {
    let mut f = service_started_after_the_octo(RestartChoice::Ask);
    handle(&mut f, set(FAN8, 3500));
    f.session.disconnected();
    f.port.opened = Some((8, 130));
    f.session.connected(&mut f.port, octo()).unwrap();
    for seen in 0..4 {
        report(&mut f, 8, 140 + 10 * seen);
    }
    later_save(&mut f);
    assert_eq!(f.port.log, ["write settings", "save"], "{}", log_of(&f));
}

#[test]
fn only_a_hold_from_before_the_restart_is_released_by_it() {
    let mut f = service_started_after_the_octo(RestartChoice::Nothing);
    handle(&mut f, set(FAN8, 3500));
    f.port
        .settings
        .set(Setting::PowerPreset(pump()), 4100)
        .unwrap();
    later_save(&mut f);
    assert!(f.session.device.as_ref().unwrap().save_held);
    report(&mut f, 8, 110);
    report(&mut f, 8, 120);
    assert!(f.session.device.as_ref().unwrap().save_held);
    assert_eq!(f.port.log, ["write settings"]);

    let saved = f.port.settings.clone();
    off_and_on(&mut f, &saved, 9);
    assert!(f.session.device.as_ref().unwrap().save_held);
    report(&mut f, 9, 10);
    report(&mut f, 9, 20);
    assert!(!f.session.device.as_ref().unwrap().save_held);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}

#[test]
fn a_hold_found_after_the_restart_keeps_the_time_of_its_write() {
    let mut f = fixture();
    report(&mut f, 7, 5_000);
    report(&mut f, 7, 5_010);
    handle(&mut f, set(FAN8, 3500));
    let same = f.port.settings.clone();
    off_and_on(&mut f, &same, 8);
    f.port
        .settings
        .set(Setting::PowerPreset(pump()), 4100)
        .unwrap();
    later_save(&mut f);
    assert!(f.session.device.as_ref().unwrap().save_held);
    report(&mut f, 8, 10);
    report(&mut f, 8, 20);
    assert!(!f.session.device.as_ref().unwrap().save_held);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
}
