use super::*;

fn suspect(switch: bool, changes_pump: bool) -> (Fixture, Request) {
    let mut f = second_octo_with_fan1_override();
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    let request = if switch {
        Request::RememberOcto {
            serial: OTHER.into(),
            replacing: Some(OPEN.into()),
            connection: f.session.octo_connection,
            review: f.session.reviewed_choice().review,
            reset: Some(shown_code(&f)),
        }
    } else {
        set("fan8.power", 3500)
    };
    if changes_pump {
        f.port
            .settings
            .set_mode(pump(), FanMode::Follows(Fan::from_number(1).unwrap()))
            .unwrap();
    } else {
        f.port
            .settings
            .set(Setting::PowerPreset(Fan::from_number(3).unwrap()), 4000)
            .unwrap();
    }
    let report = holding(&f, &fan1_raised(), 120).to_report();
    sample_report(&mut f, 3, &report);
    assert!(!f.session.restart_pending.unwrap().settled());
    f.port.writes.clear();
    f.port.echo = Some(holding(&f, &fan1_raised(), 140));
    (f, request)
}

fn refuse_before_confirmation(switch: bool) {
    let (mut f, request) = suspect(switch, true);
    let mut port = Some(f.port);
    let outcome = f
        .session
        .handle_queued(7, request, &mut port, Instant::now(), Instant::now());
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { .. }]),
        "switch {switch}, {:?}, port present {}",
        outcome.reply,
        port.is_some()
    );
    let port = port.unwrap();
    assert!(port.writes.is_empty());
    assert_eq!(
        port.settings.mode(pump()),
        FanMode::Follows(Fan::from_number(1).unwrap())
    );
}

#[test]
fn readback_boundary_a_first_changed_checksum_prevents_a_stale_pump_write() {
    refuse_before_confirmation(false);
}

#[test]
fn readback_boundary_a_first_changed_checksum_prevents_a_stale_pump_reset() {
    refuse_before_confirmation(true);
}

#[test]
fn readback_boundary_a_switch_queued_before_immediate_readback_needs_resubmission() {
    let (mut f, request) = suspect(true, false);
    let queued = Instant::now();
    let report = holding(&f, &fan1_raised(), 130).to_report();
    sample_report(&mut f, 4, &report);
    assert!(f.session.listening.reports.is_none());
    let mut port = Some(f.port);
    let stale = f
        .session
        .handle_queued(7, request.clone(), &mut port, queued, Instant::now());
    assert!(
        matches!(&stale.reply[..], [Event::Failed { .. }]),
        "{:?}",
        stale.reply
    );
    assert!(port.as_ref().unwrap().writes.is_empty());
    let fresh = f
        .session
        .handle_queued(7, request, &mut port, Instant::now(), Instant::now());
    assert_eq!(fresh.reply, [Event::Done]);
}

#[test]
fn readback_boundary_a_single_odd_checksum_allows_a_fresh_edit_after_normal_status() {
    let (mut f, request) = suspect(false, true);
    f.port.settings = f.session.device.as_ref().unwrap().settings.clone();
    let report = holding(&f, &fan1_raised(), 130).to_report();
    let events = sample_report(&mut f, 4, &report);
    assert!(notice_in(&events).flatten().is_none());
    assert_eq!(from_client(&mut f, 7, request), [Event::Done]);
}

#[test]
fn readback_boundary_an_uptime_dip_alone_does_not_change_the_edit_contract() {
    let mut f = second_octo_with_fan1_override();
    let report = holding(&f, &fan1_raised(), 80).to_report();
    sample_report(&mut f, 3, &report);
    assert_eq!(
        from_client(&mut f, 7, set("fan8.power", 3500)),
        [Event::Done]
    );
}

#[test]
fn readback_boundary_the_suspect_checksum_expires_with_its_connection() {
    let (mut f, old) = suspect(true, true);
    let queued = Instant::now();
    f.session.disconnected();
    f.session.set_seen(vec![seen_device(
        coldplate_proto::octo::USB_PRODUCT_ID,
        OTHER,
        "OCTO",
    )]);
    let mut port: Option<FakePort> = None;
    let stale = f
        .session
        .handle_queued(7, old, &mut port, queued, Instant::now());
    assert!(matches!(&stale.reply[..], [Event::Failed { .. }]));
    let request = Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection: f.session.octo_connection,
        review: f.session.reviewed_choice().review,
        reset: None,
    };
    let choice = f
        .session
        .handle_queued(7, request, &mut port, Instant::now(), Instant::now());
    assert_eq!(choice.reply, [Event::Done]);
}

#[test]
fn readback_switching_an_open_octo_requires_a_matching_rebind_after_refusal() {
    let mut f = second_octo_with_fan1_override();
    let connection = f.session.octo_connection;
    let bind = |serial: &str| Request::UseOcto {
        connection,
        serial: Some(serial.into()),
    };
    assert!(matches!(
        &from_client(&mut f, 7, bind(OTHER))[..],
        [Event::Failed { .. }]
    ));
    let request = Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection,
        review: f.session.reviewed_choice().review,
        reset: Some(shown_code(&f)),
    };
    let mut port = Some(f.port);
    let send = |session: &mut Session, port: &mut Option<FakePort>, req| {
        session
            .handle_queued(7, req, port, Instant::now(), Instant::now())
            .reply
    };
    assert!(matches!(
        &send(&mut f.session, &mut port, request.clone())[..],
        [Event::Failed { .. }]
    ));
    assert!(port.as_ref().unwrap().writes.is_empty());
    assert_eq!(f.session.octo_choice().selected.as_deref(), Some(OPEN));
    assert_eq!(send(&mut f.session, &mut port, bind(OPEN)), [Event::Done]);
    assert_eq!(send(&mut f.session, &mut port, request), [Event::Done]);
    assert!(port.is_none());
}

#[test]
fn readback_a_periodic_refresh_cannot_adopt_an_unconfirmed_pump_source() {
    let (mut f, edit) = suspect(false, true);
    let previous = f.session.device.as_ref().unwrap().settings.clone();
    let preview = f.session.reset_preview();
    let events = f.session.refresh(&mut f.port).unwrap();
    assert_eq!(f.session.reset_preview(), preview);
    assert!(events.is_empty());
    f.port.settings = previous.clone();
    let report = holding(&f, &fan1_raised(), 130).to_report();
    sample_report(&mut f, 4, &report);
    assert_eq!(from_client(&mut f, 7, edit), [Event::Done]);
    assert_eq!(f.port.settings.mode(pump()), previous.mode(pump()));
}

#[test]
fn readback_a_return_to_a_previous_write_invalidates_a_queued_switch() {
    let mut f = second_octo_with_fan1_override();
    assert_eq!(handle(&mut f, set("fan7.power", 3000)).reply, [Event::Done]);
    let saved = f.port.settings.clone();
    let sample = |f: &mut Fixture, time| {
        let report = holding(f, &fan1_raised(), 90 + time as u32 * 10).to_report();
        sample_report(f, time, &report);
    };
    sample(&mut f, 3);
    f.session
        .tick(Some(&mut f.port), f.start + SAVE_DELAY)
        .unwrap();
    f.port
        .settings
        .set(Setting::PowerPreset(pump()), 500)
        .unwrap();
    sample(&mut f, 4);
    sample(&mut f, 5);
    let request = Request::RememberOcto {
        serial: OTHER.into(),
        replacing: Some(OPEN.into()),
        connection: f.session.octo_connection,
        review: f.session.reviewed_choice().review,
        reset: Some(shown_code(&f)),
    };
    let queued = Instant::now();
    f.port.settings = saved;
    sample(&mut f, 6);
    f.port.echo = Some(holding(&f, &fan1_raised(), 160));
    f.port.writes.clear();
    let mut port = Some(f.port);
    let outcome = f
        .session
        .handle_queued(7, request, &mut port, queued, Instant::now());
    assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
    assert!(port.unwrap().writes.is_empty());
    assert!(f.session.octo_changed_since(queued));
}

fn stale_status(switch: bool, refuse: bool) {
    let (mut f, request) = suspect(switch, true);
    let mut status = holding(&f, &fan1_raised(), 130);
    status.settings_checksum = f.session.device.as_ref().unwrap().settings.checksum();
    let queued = Instant::now();
    f.port.refuse_names = refuse;
    sample_report(&mut f, 4, &status.to_report());
    if refuse {
        assert!(f.session.listening.awaiting_status());
        assert!(matches!(
            &from_client(&mut f, 7, set("fan8.power", 700))[..],
            [Event::Failed { .. }]
        ));
        f.port.refuse_names = false;
        status.uptime_deciseconds += 10;
        sample_report(&mut f, 5, &status.to_report());
    }
    assert!(f.session.octo_changed_since(queued));
    let mut port = Some(f.port);
    let result = f
        .session
        .handle_queued(7, request, &mut port, Instant::now(), Instant::now());
    if switch {
        assert!(matches!(&result.reply[..], [Event::Failed { .. }]));
        assert!(port.as_ref().unwrap().writes.is_empty());
    } else {
        assert_eq!(result.reply, [Event::Done]);
    }
    assert_eq!(
        port.unwrap().settings.mode(pump()),
        FanMode::Follows(Fan::from_number(1).unwrap())
    );
}

#[test]
fn readback_an_old_status_cannot_authorise_a_stale_pump_write() {
    stale_status(false, false);
    stale_status(false, true);
}

#[test]
fn readback_an_old_status_cannot_authorise_a_stale_switch_preview() {
    stale_status(true, false);
    stale_status(true, true);
}

fn unverified_source(start: bool, switch: bool, malformed: bool) {
    let mut f = second_octo_with_fan1_override();
    f.session
        .config
        .pump_marks
        .entry(OPEN.into())
        .or_default()
        .insert(7, true);
    let old = f.port.settings.clone();
    let review = import(&f, &old, None);
    let mut status = holding(&f, &fan1_raised(), 120);
    f.port
        .settings
        .set_mode(pump(), FanMode::Follows(Fan::from_number(1).unwrap()))
        .unwrap();
    if start {
        status.starts += 1;
        sample_report(&mut f, 3, &status.to_report());
    } else {
        f.port.refuse_names = !malformed;
        f.port.corrupt_names = malformed;
        assert!(matches!(
            &handle(&mut f, review).reply[..],
            [Event::Failed { .. }]
        ));
    }
    let request = if switch {
        Request::RememberOcto {
            serial: OTHER.into(),
            replacing: Some(OPEN.into()),
            connection: f.session.octo_connection,
            review: f.session.reviewed_choice().review,
            reset: Some(shown_code(&f)),
        }
    } else {
        set("fan8.power", 3700)
    };
    let queued = Instant::now();
    f.port.writes.clear();
    f.port.echo = Some(status.clone());
    let mut port = Some(f.port);
    let outcome = f
        .session
        .handle_queued(7, request.clone(), &mut port, queued, Instant::now());
    assert!(
        matches!(&outcome.reply[..], [Event::Failed { .. }]),
        "{:?}",
        outcome.reply
    );
    f.port = port.unwrap();
    assert!(f.port.writes.is_empty());
    f.port.refuse_names = false;
    f.port.corrupt_names = false;
    status.uptime_deciseconds += 10;
    sample_report(&mut f, 4, &status.to_report());
    assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
    let mut port = Some(f.port);
    let stale = f
        .session
        .handle_queued(7, request, &mut port, queued, Instant::now());
    assert!(matches!(&stale.reply[..], [Event::Failed { .. }]));
    assert!(port.unwrap().writes.is_empty());
}

#[test]
fn paired_a_changed_start_count_blocks_edits_before_the_checksum_changes() {
    unverified_source(true, false, false);
}

#[test]
fn paired_a_changed_start_count_blocks_a_new_switch_preview() {
    unverified_source(true, true, false);
}

#[test]
fn paired_an_interrupted_import_holds_edits_until_both_reports_arrive() {
    for malformed in [false, true] {
        unverified_source(false, false, malformed);
    }
}

#[test]
fn paired_an_interrupted_import_holds_switches_until_both_reports_arrive() {
    for malformed in [false, true] {
        unverified_source(false, true, malformed);
    }
}

#[test]
fn renew_the_demo_refuses_an_edit_or_choice_on_a_suspect_checksum() {
    for switch in [false, true] {
        let (mut f, request) = suspect(switch, true);
        let denied = handle(&mut f, request);
        assert_ne!(denied.reply, [Event::Done]);
        assert!(f.port.writes.is_empty());
        assert!(f.session.has_device());
    }
    let mut f = second_octo_with_fan1_override();
    let report = holding(&f, &fan1_raised(), 80).to_report();
    sample_report(&mut f, 3, &report);
    assert_eq!(handle(&mut f, set("fan8.power", 3500)).reply, [Event::Done]);
}

#[test]
fn renew_a_failed_first_refresh_read_blocks_edits_and_switches() {
    for hard in [false, true] {
        for switch in [false, true] {
            let mut f = second_octo_with_fan1_override();
            let report = holding(&f, &fan1_raised(), 120).to_report();
            f.session
                .config
                .pump_marks
                .entry(OPEN.into())
                .or_default()
                .insert(7, true);
            f.port
                .settings
                .set_mode(pump(), FanMode::Follows(Fan::from_number(1).unwrap()))
                .unwrap();
            f.port.refuse_reads = !hard;
            f.port.fail_reads = hard;
            f.session.refresh(&mut f.port).unwrap();
            f.port.refuse_reads = false;
            f.port.fail_reads = false;
            f.port.writes.clear();
            let request = if switch {
                Request::RememberOcto {
                    serial: OTHER.into(),
                    replacing: Some(OPEN.into()),
                    connection: f.session.octo_connection,
                    review: f.session.reviewed_choice().review,
                    reset: Some(shown_code(&f)),
                }
            } else {
                set("fan8.power", 3500)
            };
            assert_ne!(handle(&mut f, request.clone()).reply, [Event::Done]);
            assert_ne!(from_client(&mut f, 7, request.clone()), [Event::Done]);
            assert!(f.port.writes.is_empty());
            f.port.refuse_names = true;
            sample_report(&mut f, 3, &report);
            assert_ne!(handle(&mut f, request).reply, [Event::Done]);
            f.port.refuse_names = false;
            sample_report(&mut f, 4, &report);
            assert!(!f.session.listening.pending());
            assert_eq!(f.session.device.as_ref().unwrap().settings, f.port.settings);
            assert_eq!(
                f.port.settings.mode(pump()),
                FanMode::Follows(Fan::from_number(1).unwrap())
            );
        }
    }
}
