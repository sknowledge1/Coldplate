use super::*;
use crate::session::selection;

#[test]
fn a_restart_never_gives_one_octos_settings_to_another() {
    let mut f = fixture();
    let first = "10000-00001";
    let other = "10000-00002";
    f.session.disconnected();
    f.session
        .state
        .stored
        .devices
        .insert(first.into(), Default::default());
    assert_eq!(
        selection::initial(&f.session.config, &f.session.state)
            .selected
            .as_deref(),
        Some(first)
    );
    f.session
        .state
        .stored
        .devices
        .insert(other.into(), Default::default());
    f.session.octo_choice = selection::initial(&f.session.config, &f.session.state);
    assert!(f.session.octo_choice().needs_choice);
    f.session.fix_octo(first.into()).unwrap();
    assert!(!f.session.octo_choice().needs_choice);
    assert!(f.session.claim_octo(other).is_err());
    assert!(f.session.claim_octo(first).unwrap().is_none());
    assert!(f.session.config.service.octo.is_none());
    f.session.state.stored.devices.clear();
    f.session.octo_choice = selection::initial(&f.session.config, &f.session.state);
    let mut unknown = Config::default();
    unknown.play.profiles.profiles[0].actions = vec![device_profile(1)];
    assert!(selection::initial(&unknown, &f.session.state).needs_choice);
    unknown.service.octo = Some("00000-00000".into());
    assert!(selection::initial(&unknown, &f.session.state).needs_choice);

    f.session.claim_octo(first).unwrap();
    let mut older = f.session.service_settings().clone();
    older.octo = None;
    assert_eq!(
        handle(&mut f, Request::SetService { settings: older }).reply,
        [Event::Done]
    );
    let config = Config::load(&f.config_path).unwrap();
    assert_eq!(
        selection::initial(&config, &f.session.state)
            .selected
            .as_deref(),
        Some(first)
    );
    assert!(f.session.claim_octo(other).is_err());
    f.session.fix_octo(other.into()).unwrap();
    assert!(f.session.octo_choice().needs_choice);
    assert!(f.session.claim_octo(other).is_err());
    assert_eq!(f.session.service_settings().octo.as_deref(), Some(first));
    assert!(f.port.log.is_empty());
}

#[test]
fn an_unsaved_first_choice_keeps_the_same_octo_and_retries_without_rewriting_automation() {
    let mut f = fixture();
    f.session.disconnected();
    let serial = "10000-00001";
    fs::create_dir_all(&f.config_path).unwrap();
    let automation = f.config_path.with_file_name("automation.json");
    let original = br#"{ "version": 5, "overrides": [] }"#;
    fs::write(&automation, original).unwrap();
    f.session.claim_octo(serial).unwrap();
    assert!(f.session.reviewed_choice().unsaved);
    assert!(f.session.claim_octo("10000-00002").is_err());
    f.session
        .connected(
            &mut f.port,
            DeviceInfo {
                serial: serial.into(),
                ..octo()
            },
        )
        .unwrap();
    assert!(f.session.has_device());
    fs::remove_dir(&f.config_path).unwrap();
    assert!(f.session.retry_octo(f.start).is_none());
    assert!(
        f.session
            .retry_octo(Instant::now() + Duration::from_secs(31))
            .is_some()
    );
    assert!(!f.session.reviewed_choice().unsaved);
    assert_eq!(
        Config::load(&f.config_path)
            .unwrap()
            .service
            .octo
            .as_deref(),
        Some(serial)
    );
    assert_eq!(fs::read(&automation).unwrap(), original);
    assert!(!f.config_path.with_file_name("accounts.json").exists());
    assert!(f.port.log.is_empty());
}

#[test]
fn an_octo_replacement_requires_the_reviewed_fan_overrides_and_one_unique_device() {
    let mut f = fixture();
    f.session.disconnected();
    let serial = "10000-00002";
    let target = seen_device(coldplate_proto::octo::USB_PRODUCT_ID, serial, "OCTO");
    let connection = f.session.octo_connection;
    let change = |review| Request::RememberOcto {
        serial: serial.into(),
        replacing: None,
        connection,
        review,
    };
    f.session.config.play.overrides = vec![FanOverride {
        output_scale: 1.1,
        ..Default::default()
    }];
    let old = f.session.reviewed_choice();
    assert_eq!(old.fan_overrides, [1]);
    assert!(old.review.is_some());
    f.session.set_seen(vec![target.clone()]);
    f.session.config.play.overrides[0].output_scale = 1.2;
    for review in [None, old.review] {
        assert!(matches!(
            handle(&mut f, change(review)).reply.first(),
            Some(Event::Failed { .. })
        ));
    }
    let current = f.session.reviewed_choice().review;
    f.session.set_seen(vec![target.clone(), target.clone()]);
    assert!(matches!(
        handle(&mut f, change(current.clone())).reply.first(),
        Some(Event::Failed { .. })
    ));
    f.session.set_seen(vec![target]);
    let path = f.session.folders.state.clone();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "broken").unwrap();
    f.session.state = State::load(Some(path.clone()));
    assert!(matches!(
        handle(&mut f, change(current.clone())).reply.first(),
        Some(Event::Failed { .. })
    ));
    assert!(f.session.octo_choice().selected.is_none());
    fs::write(&path, "{}").unwrap();
    assert!(f.session.state.retry());
    assert_eq!(handle(&mut f, change(current)).reply, [Event::Done]);
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(serial));
    assert!(f.port.log.is_empty());
}

#[test]
fn replacing_an_absent_octo_expires_waiting_edits_and_untargeted_profile_writes() {
    let mut f = fixture();
    let first = "10000-00001";
    let other = "10000-00002";
    f.session.claim_octo(first).unwrap();
    f.session.set_seen(vec![seen_device(
        coldplate_proto::octo::USB_PRODUCT_ID,
        other,
        "OCTO",
    )]);
    let change = |connection| Request::RememberOcto {
        serial: other.into(),
        replacing: Some(first.into()),
        connection,
        review: None,
    };
    let open = f.session.octo_connection;
    assert!(matches!(
        handle(&mut f, change(open)).reply.first(),
        Some(Event::Failed { .. })
    ));
    f.session.disconnected();
    let connection = f.session.octo_connection;
    f.session
        .pending_profiles
        .extend([String::new(), first.into()]);
    from_client(&mut f, 8, Request::Subscribe);
    assert!(matches!(
        handle(&mut f, change(open)).reply.first(),
        Some(Event::Failed { .. })
    ));
    assert_eq!(handle(&mut f, change(connection)).reply, [Event::Done]);
    assert_eq!(f.session.pending_profiles, HashSet::from([first.into()]));
    assert!(matches!(
        handle(&mut f, change(connection)).reply.first(),
        Some(Event::Failed { .. })
    ));
    assert_eq!(
        Config::load(&f.config_path)
            .unwrap()
            .service
            .octo
            .as_deref(),
        Some(other)
    );
    f.session
        .connected(
            &mut f.port,
            DeviceInfo {
                serial: other.into(),
                ..octo()
            },
        )
        .unwrap();
    assert!(matches!(
        from_client(&mut f, 8, set("fan8.power", 500)).first(),
        Some(Event::Failed { .. })
    ));
    assert!(f.port.log.is_empty());
}
