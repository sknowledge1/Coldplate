use super::*;

#[test]
fn readback_put_back_preserves_the_names_from_the_refused_save() {
    for renamed in [true, false] {
        let mut f = fixture();
        f.session.config.service.restart = RestartChoice::PutBack;
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan8.power", 4300));
        let written = later(&before_restart(), 1, Some(f.port.settings.checksum()));
        sample_report(&mut f, 2, &written);
        f.port.refuse_names = true;
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.port.refuse_names = false;
        f.port
            .settings
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4200)
            .unwrap();
        if renamed {
            f.port
                .names
                .set(NameSlot::Fan(Fan::from_number(5).unwrap()), "Other")
                .unwrap();
        }
        let names = f.port.names.clone();
        let external = later(&written, 1, Some(f.port.settings.checksum()));
        sample_report(&mut f, 3, &external);
        let events = sample_report(&mut f, 4, &later(&external, 1, None));
        assert_eq!(fan8_power(&f.port), 4300);
        f.session
            .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY * 3)
            .unwrap();
        assert_eq!(saves(&f), usize::from(!renamed));
        assert_eq!(f.session.device.as_ref().unwrap().save_held, renamed);
        if renamed {
            assert!(held_in(&events));
            let retry = reviewed(&f, Change::RetrySave);
            assert_eq!(handle(&mut f, retry).reply, [Event::Done]);
        }
        assert_eq!(saves(&f), 1);
        assert_eq!(f.port.names, names);
    }
}

fn resumed_write() -> Fixture {
    let mut f = fixture();
    let old = later(&before_restart(), 0, Some(f.port.settings.checksum()));
    sample_report(&mut f, 1, &old);
    handle(&mut f, set("fan8.power", 3700));
    f.session.disconnected();
    f.session.connected(&mut f.port, octo()).unwrap();
    sample_report(&mut f, 2, &later(&old, 1, None));
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert_eq!(saves(&f), 1);
    f
}

#[test]
fn readback_delayed_echo_of_a_resumed_write_allows_both_undo_requests() {
    let mut f = resumed_write();
    let rename = |name: &str| Request::SetName {
        slot: "fan8".into(),
        name: name.into(),
    };
    assert_eq!(from_client(&mut f, 7, rename("Spare")), [Event::Done]);
    let echo = later(&before_restart(), 2, Some(f.port.settings.checksum()));
    sample_report(&mut f, 3, &echo);
    assert_eq!(from_client(&mut f, 7, set("fan8.power", 0)), [Event::Done]);
    assert_eq!(from_client(&mut f, 7, rename("Fan 8")), [Event::Done]);
    assert_eq!(saves(&f), 3);
    assert_eq!(fan8_power(&f.port), 0);
}

#[test]
fn readback_resuming_a_save_does_not_trust_an_unrelated_checksum() {
    let mut f = resumed_write();
    f.port
        .settings
        .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 4200)
        .unwrap();
    let changed = later(&before_restart(), 2, Some(f.port.settings.checksum()));
    sample_report(&mut f, 3, &changed);
    assert!(matches!(
        &from_client(&mut f, 7, set("fan8.power", 0))[..],
        [Event::Failed { .. }]
    ));
    sample_report(&mut f, 4, &later(&changed, 1, None));
    assert!(f.session.changed_notice().is_some());
    assert_eq!(fan8_power(&f.port), 4200);
}
