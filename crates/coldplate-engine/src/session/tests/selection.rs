use coldplate_proto::versions::OCTO_OVERRIDE_FROM;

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
        reset: None,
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
        reset: None,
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

const OPEN: &str = "12345-00042";
const OTHER: &str = "10000-00002";

fn holding(f: &Fixture, overrides: &[Override; OVERRIDE_CHANNELS], uptime: u32) -> Status {
    let mut status = Status::parse(&status_report()).unwrap();
    for (fan, held) in status.fans.iter_mut().zip(overrides) {
        fan.input_offset = held.input_offset;
        fan.output_offset = held.output_offset;
        fan.output_scale = held.output_scale as u16;
    }
    for (strip, held) in status
        .strips
        .iter_mut()
        .zip(&overrides[FIRST_STRIP_CHANNEL..])
    {
        strip.output_scale = held.output_scale as u16;
    }
    status.starts = 3;
    status.uptime_deciseconds = uptime;
    status.settings_checksum = f.port.settings.checksum();
    status
}

fn fan1_raised() -> [Override; OVERRIDE_CHANNELS] {
    let mut held = [Override::NONE; OVERRIDE_CHANNELS];
    held[0].output_offset = 1000;
    held
}

const NEUTRAL: [Override; OVERRIDE_CHANNELS] = [Override::NONE; OVERRIDE_CHANNELS];

fn second_octo_with_fan1_override() -> Fixture {
    let mut f = fixture();
    f.session.claim_octo(OPEN).unwrap();
    f.session.set_seen(vec![
        seen_device(coldplate_proto::octo::USB_PRODUCT_ID, OPEN, "OCTO"),
        seen_device(coldplate_proto::octo::USB_PRODUCT_ID, OTHER, "OCTO"),
    ]);
    let settings = FanOverride {
        output_offset: 10.0,
        ..FanOverride::default()
    };
    assert_eq!(
        handle(&mut f, Request::SetOverride { fan: 1, settings }).reply,
        [Event::Done]
    );
    let none = holding(&f, &NEUTRAL, 100).to_report();
    sample_report(&mut f, 1, &none);
    assert_eq!(f.port.overrides.last(), Some(&fan1_raised()));
    let raised = holding(&f, &fan1_raised(), 110).to_report();
    sample_report(&mut f, 2, &raised);
    f.port.writes.clear();
    f.port.overrides.clear();
    f.port.looked.clear();
    f
}

fn switch(f: &mut Fixture, reset: Option<String>) -> Outcome {
    let choice = f.session.reviewed_choice();
    let request = Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection: f.session.octo_connection,
        review: choice.review,
        reset,
    };
    handle(f, request)
}

fn shown_code(f: &Fixture) -> String {
    f.session.reviewed_choice().reset.unwrap().code
}

fn result(f: &Fixture) -> String {
    f.session.reviewed_choice().reset_result
}

fn not_switched(f: &Fixture, outcome: &Outcome) {
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(f.port.writes.is_empty(), "{:?}", f.port.writes);
    assert!(f.session.has_device());
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OPEN));
}

#[test]
fn a_switch_with_an_octo_open_resets_its_overrides_and_then_lets_go() {
    let mut f = second_octo_with_fan1_override();
    let preview = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(
        (preview.octo.as_str(), preview.fans.as_slice()),
        (OPEN, &[1][..])
    );
    assert!(preview.strips.is_empty() && preview.pumps.is_empty());
    f.port.echo = Some(holding(&f, &fan1_raised(), 120));

    let outcome = switch(&mut f, Some(preview.code));

    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
    assert_eq!(f.port.looked, ["read status"]);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert!(!f.session.has_device());
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OTHER));
    assert!(
        result(&f).contains("confirmed neutral overrides"),
        "{}",
        result(&f)
    );
    let raised = holding(&f, &fan1_raised(), 130).to_report();
    sample_report(&mut f, 3, &raised);
    sample_report(&mut f, 4, &raised);
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
}

#[test]
fn an_open_octo_is_never_switched_without_its_current_preview() {
    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    let outcome = switch(&mut f, None);
    not_switched(&f, &outcome);

    let mut both = fan1_raised();
    both[1].input_offset = 500;
    let changed = holding(&f, &both, 120).to_report();
    sample_report(&mut f, 3, &changed);
    f.port.writes.clear();
    let outcome = switch(&mut f, Some(code));
    not_switched(&f, &outcome);

    let code = shown_code(&f);
    let mut restarted = holding(&f, &both, 5);
    restarted.starts += 1;
    f.session.reading.0 = Some(restarted);
    let outcome = switch(&mut f, Some(code));
    not_switched(&f, &outcome);

    let code = shown_code(&f);
    f.session.device.as_mut().unwrap().save_at = Some(Instant::now());
    let outcome = switch(&mut f, Some(code.clone()));
    not_switched(&f, &outcome);
    f.session.device.as_mut().unwrap().save_at = None;

    let connection = f.session.octo_connection;
    connect_again(&mut f);
    f.port.writes.clear();
    assert_ne!(connection, f.session.octo_connection);
    let outcome = switch(&mut f, Some(code));
    not_switched(&f, &outcome);
}

#[test]
fn a_reset_that_reaches_a_pump_needs_the_preview_that_names_it() {
    let mut f = second_octo_with_fan1_override();
    let unnamed = f.session.reviewed_choice().reset.unwrap();
    assert!(unnamed.pumps.is_empty());
    let pump = pump();
    f.session
        .device
        .as_mut()
        .unwrap()
        .settings
        .set(
            Setting::Mode(pump),
            i32::from(FanMode::Follows(Fan::from_number(1).unwrap())),
        )
        .unwrap();
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    let named = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(named.pumps, [1]);
    assert!(named.preview().iter().any(|line| line.contains("pump")));

    let outcome = switch(&mut f, Some(unnamed.code));
    not_switched(&f, &outcome);

    f.port.echo = Some(holding(&f, &fan1_raised(), 120));
    let outcome = switch(&mut f, Some(named.code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
}

#[test]
fn an_unconfirmed_reset_still_switches_and_says_what_the_octo_reported() {
    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    f.port.statuses = [120, 130]
        .map(|uptime| holding(&f, &fan1_raised(), uptime))
        .into();
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OTHER));
    assert!(!f.session.has_device());
    let said = result(&f);
    assert!(said.contains("did not confirm"), "{said}");
    assert!(
        said.contains("output 1 with input offset 0.00, output offset 10.00"),
        "{said}"
    );

    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(result(&f).contains("sent no status"), "{}", result(&f));

    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    let mut restarted = holding(&f, &NEUTRAL, 5);
    restarted.starts += 1;
    f.port.statuses = [restarted].into();
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(result(&f).contains("restarted"), "{}", result(&f));

    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    f.port.fail_overrides = true;
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(!f.session.has_device());
    assert!(result(&f).contains("failed"), "{}", result(&f));
}

#[test]
fn a_switch_sends_nothing_when_there_is_nothing_to_reset_or_the_firmware_takes_no_overrides() {
    let mut f = second_octo_with_fan1_override();
    let neutral = holding(&f, &NEUTRAL, 120).to_report();
    f.session.config.play.overrides.clear();
    sample_report(&mut f, 3, &neutral);
    let code = shown_code(&f);
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(f.port.writes.is_empty(), "{:?}", f.port.writes);
    assert!(result(&f).contains("held no overrides"), "{}", result(&f));

    let mut f = second_octo_with_fan1_override();
    f.session.device.as_mut().unwrap().info.firmware = OCTO_OVERRIDE_FROM - 1;
    let code = shown_code(&f);
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(f.port.writes.is_empty(), "{:?}", f.port.writes);
    assert!(result(&f).contains("firmware"), "{}", result(&f));
}
