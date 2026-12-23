use coldplate_ipc::Unfed;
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

fn second_octo_with_fan1_sent() -> Fixture {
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
    f.port.writes.clear();
    f.port.overrides.clear();
    f
}

fn second_octo_with_fan1_override() -> Fixture {
    let mut f = second_octo_with_fan1_sent();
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
    assert!(!f.session.reviewed_choice().reset_unconfirmed);
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
    assert_eq!(f.port.looked, ["read status"]);
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert!(!f.session.has_device());
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OTHER));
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
    f.session.device.as_mut().unwrap().owe_save(Instant::now());
    let outcome = switch(&mut f, Some(code.clone()));
    not_switched(&f, &outcome);
    f.session.device.as_mut().unwrap().save_at = None;

    f.session.device.as_mut().unwrap().save_held = true;
    let outcome = switch(&mut f, Some(code.clone()));
    not_switched(&f, &outcome);
    f.session.device.as_mut().unwrap().save_held = false;

    let choice = f.session.reviewed_choice();
    let unlent = Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection: f.session.octo_connection,
        review: choice.review,
        reset: Some(code.clone()),
    };
    let outcome = f.session.handle(unlent, None, Instant::now());
    not_switched(&f, &outcome);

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
    assert!(
        named.preview()[0].contains("drives a pump"),
        "{:?}",
        named.preview()
    );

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
    let said = f.session.reviewed_choice().reset_result;
    assert!(f.session.reviewed_choice().reset_unconfirmed);
    assert!(said.contains("10.00"), "{said}");

    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(f.session.reviewed_choice().reset_unconfirmed);

    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    let mut restarted = holding(&f, &NEUTRAL, 5);
    restarted.starts += 1;
    f.port.statuses = [restarted].into();
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(f.session.reviewed_choice().reset_unconfirmed);

    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    f.port.fail_overrides = true;
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(!f.session.has_device());
    assert!(f.session.reviewed_choice().reset_unconfirmed);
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

    let mut f = second_octo_with_fan1_override();
    f.session.device.as_mut().unwrap().info.firmware = OCTO_OVERRIDE_FROM - 1;
    let code = shown_code(&f);
    let outcome = switch(&mut f, Some(code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(f.port.writes.is_empty(), "{:?}", f.port.writes);
}

#[test]
fn an_override_sent_but_not_yet_reported_is_named_and_reset() {
    let mut f = second_octo_with_fan1_sent();
    let preview = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(preview.fans, [1]);
    assert!(preview.sends());
    f.port.echo = Some(holding(&f, &fan1_raised(), 120));
    let outcome = switch(&mut f, Some(preview.code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
    assert!(!f.session.reviewed_choice().reset_unconfirmed);
}

#[test]
fn a_packet_sent_after_the_question_that_reaches_a_pump_asks_again() {
    let mut f = second_octo_with_fan1_override();
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    let before = f.session.reviewed_choice().reset.unwrap();
    assert!(before.pumps.is_empty());
    let mut overrides = vec![FanOverride::default(); 7];
    overrides[0].output_offset = 10.0;
    overrides[6].output_offset = 20.0;
    f.session.config.play.overrides = overrides;
    let raised = holding(&f, &fan1_raised(), 120).to_report();
    sample_report(&mut f, 3, &raised);
    assert_eq!(f.port.overrides.last().unwrap()[6].output_offset, 2000);
    f.port.writes.clear();
    let after = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(
        (after.fans.as_slice(), after.pumps.as_slice()),
        (&[1, 7][..], &[7][..])
    );

    let outcome = switch(&mut f, Some(before.code));
    not_switched(&f, &outcome);

    f.port.echo = Some(holding(&f, &fan1_raised(), 130));
    let outcome = switch(&mut f, Some(after.code));
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
}

#[test]
fn outputs_that_lose_the_services_sensor_values_are_named_with_their_fallback() {
    let mut f = second_octo_with_fan1_override();
    for sensor in [1, 2] {
        assert_eq!(feed(&mut f, sensor, "hwmon/cpu/temp1").reply, [Event::Done]);
    }
    let raised = holding(&f, &fan1_raised(), 120).to_report();
    sample_report(&mut f, 3, &raised);
    assert_eq!(f.session.sent_software[..2], [true, true]);
    f.port.writes.clear();
    let pump = pump();
    let follower = Fan::from_number(2).unwrap();
    let set = |f: &mut Fixture, setting: Setting, value: i32| {
        f.session
            .device
            .as_mut()
            .unwrap()
            .settings
            .set(setting, value)
            .unwrap();
    };
    set(&mut f, Setting::Mode(pump), i32::from(FanMode::Curve));
    set(&mut f, Setting::Source(pump), 5);
    set(&mut f, Setting::FallbackPower(pump), 3000);
    set(
        &mut f,
        Setting::Mode(follower),
        i32::from(FanMode::Follows(pump)),
    );
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    let shown = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(
        shown.unfed,
        [
            Unfed {
                output: 2,
                sensor: 1,
                fallback: 3000,
                pump: false
            },
            Unfed {
                output: 7,
                sensor: 1,
                fallback: 3000,
                pump: true
            },
        ]
    );
    assert!(shown.warns());
    assert!(
        shown.preview()[0].contains("that pump runs at its fallback of 30 %"),
        "{:?}",
        shown.preview()
    );

    set(&mut f, Setting::FallbackPower(pump), 0);
    let stopping = f.session.reviewed_choice().reset.unwrap();
    assert_ne!(stopping.code, shown.code);
    assert!(
        stopping.preview()[0].contains("At 0 % some pumps stop and others run at full power"),
        "{:?}",
        stopping.preview()
    );
    set(&mut f, Setting::Source(pump), 6);
    let other_source = f.session.reviewed_choice().reset.unwrap();
    assert_ne!(other_source.code, stopping.code);
    assert_eq!(other_source.unfed[1].sensor, 2);

    for stale in [shown.code, stopping.code] {
        let outcome = switch(&mut f, Some(stale));
        not_switched(&f, &outcome);
    }
}

#[test]
fn a_confirmed_switch_hands_the_open_port_back_and_a_refused_one_keeps_it() {
    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    let request = |f: &Fixture, reset: String| Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection: f.session.octo_connection,
        review: f.session.reviewed_choice().review,
        reset: Some(reset),
    };
    let mut echo = FakePort::new();
    echo.echo = Some(holding(&f, &fan1_raised(), 120));
    let mut port = Some(echo);
    let stale = request(&f, "00".into());
    let outcome = f
        .session
        .handle_with_port(0, stale, &mut port, None, Instant::now());
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(port.is_some());
    let asked = request(&f, code);
    let outcome = f
        .session
        .handle_with_port(0, asked, &mut port, None, Instant::now());
    assert!(outcome.reply.contains(&Event::Done), "{outcome:?}");
    assert!(port.is_none());
}

#[test]
fn a_reset_code_with_no_octo_open_is_refused() {
    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    f.session.disconnected();
    f.port.writes.clear();
    let outcome = switch(&mut f, Some(code));
    assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
    assert!(f.port.writes.is_empty());
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OPEN));
}

#[test]
fn separate_octos_keep_pending_writes_and_alarm_recovery_with_the_owner() {
    let mut main = fan8_alarm_raised_earlier();
    let owner = octo().serial;
    let serial = "10000-00002";
    main.session.claim_octo(&owner).unwrap();
    main.session.can_open_separately(serial).unwrap();
    assert!(main.session.can_open_separately(&owner).is_err());
    assert!(main.session.can_open_separately("../logs").is_err());
    let start = main.start;
    assert_eq!(forget_fan8(&mut main, false, start).reply, [Event::Done]);
    let folders = main.session.instance_folders(serial).unwrap();
    let path = folders.engine_file();
    let mut config = Config::default();
    config.service.octo = Some(serial.to_owned());
    config.save(&path).unwrap();
    let mut second = Session::new(
        config,
        Some(path.clone()),
        folders,
        Vec::new(),
        Box::new(FakeDoer::default()),
    );
    second.fix_octo(serial.into()).unwrap();
    assert!(second.can_open_separately(&owner).is_err());
    let mut port = FakePort::new();
    let info = DeviceInfo {
        serial: serial.into(),
        ..octo()
    };
    second.connected(&mut port, info.clone()).unwrap();
    second.handle(set("fan8.power", 900), Some(&mut port), start);
    assert_eq!(fan8_power(&port), 900);
    assert_ne!(fan8_power(&main.port), 900);
    second.disconnected();
    main.session
        .tick(Some(&mut main.port), start + SAVE_DELAY)
        .unwrap();
    assert_eq!(port.log, ["write settings"]);
    assert_eq!(alarm_flags(&main.port), [0, 0]);
    second.connected(&mut port, info).unwrap();
    second.tick(Some(&mut port), start + SAVE_DELAY).unwrap();
    assert_eq!(port.log, ["write settings", "save"]);
    assert_eq!(
        Config::load(&path).unwrap().service.octo.as_deref(),
        Some(serial)
    );
    assert_eq!(main.session.octo_choice().selected.as_ref(), Some(&owner));
    assert!(main.session.state.stored.alarms_off.contains_key(&owner));
    assert!(second.state.stored.alarms_off.is_empty());
    sample_report(&mut main, 3, &status_with_alarms(0, 0));
    assert_eq!(alarm_flags(&main.port), [0, 0x80]);
    assert_eq!(port.log, ["write settings", "save"]);
}

#[test]
fn a_separate_service_cannot_take_over_recovery_or_a_parked_save() {
    let mut f = failed_alarm_restore();
    let serial = octo().serial;
    f.session.disconnected();
    f.session.octo_choice.selected = Some("10000-00002".into());
    assert!(f.session.can_open_separately(&serial).is_err());
    f.session.state.stored.alarms_off.clear();
    f.session.held_saves.insert(serial.clone());
    assert!(f.session.can_open_separately(&serial).is_err());
    f.session.held_saves.clear();
    f.session.parked_saves.clear();
    assert!(f.session.can_open_separately(&serial).is_err());
    super::super::saves::Marker::new(&f.session.folders, &serial).clear(&f.session.events);
    f.session.can_open_separately(&serial).unwrap();
    let folders = f.session.instance_folders(&serial).unwrap();
    assert!(!f.session.separate_recovery(&serial));
    std::fs::create_dir_all(&folders.root).unwrap();
    std::fs::write(folders.root.join("enabled"), "").unwrap();
    assert!(f.session.separate_recovery(&serial));
    std::fs::remove_file(folders.root.join("enabled")).unwrap();
    assert!(!f.session.separate_recovery(&serial));
    let pending = super::super::saves::Marker::new(&folders, &serial);
    let mut second = fixture();
    let device = second.session.device.as_mut().unwrap();
    device.save_marker = super::super::saves::Marker::new(&folders, &serial);
    device.stage_save().unwrap();
    assert!(f.session.separate_recovery(&serial));
    pending.clear(&f.session.events);
    assert!(!f.session.separate_recovery(&serial));
}

#[test]
fn the_followed_aquaero_survives_restarts_and_older_windows_and_moves_only_when_chosen() {
    let mut f = fixture();
    let first = "aquaero-00002";
    let other = "aquaero-00001";
    let product = coldplate_proto::aquaero::USB_PRODUCT_ID;
    assert!(f.session.stamp_aquaero(first).is_some());
    assert!(f.session.stamp_aquaero(other).is_none());
    let saved = |path: &std::path::Path| Config::load(path).unwrap().service.aquaero;
    assert_eq!(saved(&f.config_path).as_deref(), Some(first));

    let mut older = f.session.service_settings().clone();
    older.aquaero = None;
    assert_eq!(
        handle(&mut f, Request::SetService { settings: older }).reply,
        [Event::Done]
    );
    assert_eq!(saved(&f.config_path).as_deref(), Some(first));

    let follow = |serial: &str, replacing: Option<&str>| Request::FollowAquaero {
        serial: serial.into(),
        replacing: replacing.map(str::to_owned),
    };
    let status = coldplate_ipc::AquaeroStatus {
        structure: coldplate_proto::aquaero::STRUCTURE_VERSION,
        firmware: 2104,
        hardware: 6000,
    };
    f.session.seen = vec![seen_device(product, other, "aquaero")];
    let before = fs::read(&f.config_path).unwrap();
    for (serial, replacing) in [(other, Some(first)), (other, None), (first, Some(first))] {
        let reply = handle(&mut f, follow(serial, replacing)).reply;
        assert!(matches!(reply.as_slice(), [Event::Failed { .. }]));
    }
    f.session.seen[0].aquaero_monitor = Some(status);
    let reply = handle(&mut f, follow(other, None)).reply;
    assert!(matches!(reply.as_slice(), [Event::Failed { .. }]));
    assert_eq!(fs::read(&f.config_path).unwrap(), before);
    assert_eq!(
        handle(&mut f, follow(other, Some(first))).reply,
        [Event::Done]
    );
    assert_eq!(saved(&f.config_path).as_deref(), Some(other));
    assert_eq!(f.session.followed_aquaero(), Some(other));
    assert!(f.port.log.is_empty());
}

#[test]
fn a_refused_status_read_blocks_an_old_override_reset() {
    let mut f = second_octo_with_fan1_override();
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    let old = f.session.reviewed_choice().reset.unwrap();
    assert!(old.pumps.is_empty());
    f.port
        .settings
        .set(
            Setting::Mode(pump()),
            i32::from(FanMode::Follows(Fan::from_number(1).unwrap())),
        )
        .unwrap();
    f.port.refuse_names = true;
    for time in 3..=4 {
        let report = holding(&f, &fan1_raised(), 90 + time as u32 * 10).to_report();
        sample_report(&mut f, time, &report);
    }
    f.port.refuse_names = false;
    f.port.writes.clear();
    f.port.echo = Some(holding(&f, &fan1_raised(), 140));
    let outcome = switch(&mut f, Some(old.code.clone()));
    not_switched(&f, &outcome);
    let fresh = holding(&f, &fan1_raised(), 140).to_report();
    sample_report(&mut f, 5, &fresh);
    let shown = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(shown.pumps, [1]);
    f.port.writes.clear();
    let outcome = switch(&mut f, Some(old.code));
    not_switched(&f, &outcome);
    let outcome = switch(&mut f, Some(shown.code));
    assert!(outcome.reply.contains(&Event::Done));
    assert_eq!(f.port.writes, [DeviceWrite::Overrides(NEUTRAL)]);
}

#[test]
fn readback_gap_keeps_the_last_fed_pump_in_the_switch_preview() {
    let mut f = second_octo_with_fan1_override();
    assert_eq!(feed(&mut f, 1, "hwmon/cpu/temp1").reply, [Event::Done]);
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    f.port.settings.set_mode(pump(), FanMode::Curve).unwrap();
    f.port
        .settings
        .set(Setting::Source(pump()), SOFTWARE_SOURCE_FIRST)
        .unwrap();
    f.port
        .settings
        .set(Setting::FallbackPower(pump()), 0)
        .unwrap();
    f.session.device.as_mut().unwrap().settings = f.port.settings.clone();
    assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
    let report = holding(&f, &fan1_raised(), 120).to_report();
    sample_report(&mut f, 3, &report);
    let preview = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(
        preview.unfed,
        [Unfed {
            output: 7,
            sensor: 1,
            fallback: 0,
            pump: true
        }]
    );
    let count = f.port.sent.len();
    f.port.refuse_names = true;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(f.session.listening.reports.is_some());
    for step in 1..=24 {
        sample_report(&mut f, 3 + u64::from(step), &later(&report, step, None));
    }
    assert!(!f.session.not_taken_noted);
    assert_eq!(f.session.not_taken[0], 0);
    assert_eq!(f.port.sent.len(), count);
    f.port.refuse_names = false;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert!(f.session.listening.reports.is_none());
    assert!(f.session.device.as_ref().unwrap().save_at.is_none());
    let after = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(after.unfed, preview.unfed);
}

#[test]
fn readback_gap_rejects_a_queued_switch_even_with_an_unchanged_preview() {
    let mut f = second_octo_with_fan1_override();
    assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
    let report = holding(&f, &fan1_raised(), 120).to_report();
    sample_report(&mut f, 3, &report);
    f.port.refuse_names = true;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(f.session.listening.reports.is_some());
    let queued = Instant::now();
    let code = shown_code(&f);
    let request = Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection: f.session.octo_connection,
        review: f.session.reviewed_choice().review,
        reset: Some(code.clone()),
    };
    f.port.refuse_names = false;
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
        .unwrap();
    assert_eq!(shown_code(&f), code);
    assert!(f.session.octo_changed_since(queued));
    f.port.writes.clear();
    f.port.echo = Some(holding(&f, &fan1_raised(), 130));
    let mut port = Some(f.port);
    let outcome = f
        .session
        .handle_queued(7, request.clone(), &mut port, queued, Instant::now());
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { .. }]),
        "reply {:?}, port attached {}, current OCTO {:?}",
        outcome.reply,
        port.is_some(),
        f.session.octo_choice().selected
    );
    assert!(port.as_ref().unwrap().writes.is_empty());
    let fresh = f
        .session
        .handle_queued(7, request, &mut port, Instant::now(), Instant::now());
    assert_eq!(fresh.reply, [Event::Done]);
    assert!(port.is_none());
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OTHER));
}

#[test]
fn readback_gap_cannot_lose_a_confirmed_restart_when_uptime_catches_up() {
    let mut f = fixture();
    assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
    for (time, uptime) in [100, 110, 80, 90, 100].into_iter().enumerate() {
        let report = holding(&f, &NEUTRAL, uptime).to_report();
        f.port.refuse_names = uptime == 90;
        sample_report(&mut f, time as u64 + 1, &report);
        if uptime == 90 {
            assert!(f.session.listening.reports.is_some());
        }
    }
    assert!(f.session.listening.reports.is_none());
    f.port.log.clear();
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    assert!(
        f.port.log.is_empty(),
        "writes after restart {:?}",
        f.port.log
    );
    assert!(f.session.device.as_ref().unwrap().save_at.is_none());
}

mod checksum;

#[test]
fn visible_a_new_octo_has_no_reset_preview_until_its_first_sample() {
    let mut f = second_octo_with_fan1_override();
    let code = shown_code(&f);
    f.port.echo = Some(holding(&f, &fan1_raised(), 120));
    assert!(switch(&mut f, Some(code)).reply.contains(&Event::Done));
    f.port = FakePort::new();
    f.session.claim_octo(OTHER).unwrap();
    f.session
        .connected(
            &mut f.port,
            DeviceInfo {
                serial: OTHER.into(),
                ..octo()
            },
        )
        .unwrap();
    let choice = f.session.reviewed_choice();
    let request = Request::RememberOcto {
        serial: OPEN.into(),
        replacing: Some(OTHER.into()),
        connection: f.session.octo_connection,
        review: choice.review,
        reset: choice.reset.as_ref().map(|preview| preview.code.clone()),
    };
    assert_ne!(handle(&mut f, request).reply, [Event::Done]);
    assert!(choice.reset.is_none());
    assert!(f.port.writes.is_empty());
    let mut actual = NEUTRAL;
    actual[2].input_offset = 500;
    let status = holding(&f, &actual, 200).to_report();
    sample_report(&mut f, 3, &status);
    let preview = f.session.reviewed_choice().reset.unwrap();
    assert_eq!(preview.octo, OTHER);
    assert!(preview.fans.contains(&3));
}

mod recovery;
