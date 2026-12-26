use super::*;

fn stored(f: &Fixture, profile: u8) -> Settings {
    let device = f.session.device.as_ref().unwrap();
    Settings::from_report(&device.profiles.load(profile).unwrap().unwrap()).unwrap()
}

fn lost(f: &mut Fixture, request: Request) {
    f.port.lose_answers = true;
    let reply = handle(f, request).reply;
    f.port.lose_answers = false;
    assert!(matches!(&reply[..], [Event::Failed { .. }]), "{reply:?}");
    assert!(f.session.device.as_ref().unwrap().save_held);
}

fn retry(f: &mut Fixture) -> Vec<Event> {
    let retry = reviewed(f, Change::RetrySave);
    handle(f, retry).reply
}

fn service_starts_again(f: &mut Fixture) {
    f.session.disconnected();
    f.session = Session::new(
        f.session.config.clone(),
        Some(f.config_path.clone()),
        f.session.folders.clone(),
        f.session.hardware.clone(),
        Box::new(FakeDoer::default()),
    );
    f.session.connected(&mut f.port, octo()).unwrap();
}

#[test]
fn an_edit_or_import_put_right_with_retry_save_is_in_its_profile() {
    for imported in [false, true] {
        for between in ["nothing", "reconnect", "service start", "failed retry"] {
            let mut f = fixture();
            sample_report(&mut f, 1, &before_restart());
            let request = if imported {
                import(&f, &backup(&f).0, None)
            } else {
                set("fan8.power", 500)
            };
            lost(&mut f, request);
            assert_ne!(stored(&f, 1), f.port.settings);
            match between {
                "reconnect" => {
                    connect_again(&mut f);
                }
                "service start" => service_starts_again(&mut f),
                "failed retry" => {
                    f.port.fail_saves = true;
                    assert!(matches!(&retry(&mut f)[..], [Event::Failed { .. }]));
                    f.port.fail_saves = false;
                }
                _ => {}
            }
            assert_eq!(retry(&mut f), [Event::Done], "{between}");
            assert_eq!(stored(&f, 1), f.port.settings, "{between}");
            assert_eq!(handle(&mut f, set("fan6.power", 700)).reply, [Event::Done]);
            switch_to(&mut f, 2);
            switch_to(&mut f, 1);
            assert_eq!(fan8_power(&f.port), 500, "{between}");
            let fan6 = Setting::PowerPreset(Fan::from_number(6).unwrap());
            assert_eq!(f.port.settings.get(fan6), 700, "{between}");
        }
    }
}

#[test]
fn retry_save_keeps_other_settings_out_of_the_profile() {
    for case in ["changed since", "profile saved since", "already different"] {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        let device = f.session.device.as_ref().unwrap();
        let mut other = device.settings.clone();
        other.set(Setting::PowerPreset(pump()), 2000).unwrap();
        if case == "already different" {
            device.profiles.save(1, other.as_report()).unwrap();
        }
        lost(&mut f, set("fan8.power", 500));
        if case == "profile saved since" {
            let device = f.session.device.as_ref().unwrap();
            device.profiles.save(1, other.as_report()).unwrap();
        }
        let before = stored(&f, 1);
        if case == "changed since" {
            f.port
                .settings
                .set(Setting::PowerPreset(pump()), 2000)
                .unwrap();
            connect_again(&mut f);
        }
        assert_eq!(retry(&mut f), [Event::Done], "{case}");
        assert_eq!(stored(&f, 1), before, "{case}");
    }
}
