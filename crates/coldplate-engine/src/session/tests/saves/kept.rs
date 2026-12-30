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

fn last(f: &Fixture) -> Option<&Settings> {
    f.session.device.as_ref().unwrap().last.settings()
}

#[test]
fn an_edit_or_import_put_right_with_retry_save_is_the_last_setting_and_in_no_profile() {
    for imported in [false, true] {
        for between in ["nothing", "reconnect", "service start", "failed retry"] {
            let mut f = fixture();
            sample_report(&mut f, 1, &before_restart());
            let before = stored(&f, 1);
            let request = if imported {
                import(&f, &backup(&f).0, None)
            } else {
                set("fan8.power", 500)
            };
            lost(&mut f, request);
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
            assert_eq!(last(&f), Some(&f.port.settings), "{between}");
            assert_eq!(stored(&f, 1), before, "{between}");
        }
    }
}

#[test]
fn a_service_killed_after_its_write_knows_the_settings_as_its_own() {
    let mut f = fixture();
    sample_report(&mut f, 1, &before_restart());
    f.session.keep_state();
    lost(&mut f, set("fan8.power", 500));
    assert_ne!(last(&f), Some(&f.port.settings));
    service_starts_again(&mut f);
    assert_eq!(last(&f), Some(&f.port.settings));
}
