use super::*;

#[test]
fn an_import_restore_or_profile_can_select_screen_lighting_but_cannot_start_its_packets() {
    for restore in [false, true] {
        let mut f = fixture();
        let led = LedController::from_number(1).unwrap();
        let mut settings = f.port.settings.clone();
        settings
            .set(Setting::Led(led, LedField::LedCount), 15)
            .unwrap();
        settings
            .set(
                Setting::Led(led, LedField::Effect),
                i32::from(Effect::Ambient.code()),
            )
            .unwrap();
        let request = if restore {
            reviewed(
                &f,
                Change::Restore {
                    settings: hex::encode(settings.as_report()),
                    force: false,
                    alarm_now: false,
                },
            )
        } else {
            import(&f, &settings, None)
        };
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        assert_eq!(f.port.settings, settings);
        assert!(f.session.screen_due().is_none());
        assert_eq!(
            handle(&mut f, Request::ShareScreen { on: true }).reply,
            [Event::Done]
        );
        assert!(f.session.screen_due().is_some());
        handle(&mut f, Request::SaveProfile { profile: 1 });
        switch_to(&mut f, 2);
        assert!(f.session.screen_due().is_none());
        switch_to(&mut f, 1);
        assert_eq!(f.port.settings, settings);
        assert!(f.session.screen_due().is_none());
        assert!(f.port.screen.is_empty());
    }
}

#[test]
fn screen_packets_require_sharing_and_stop_after_a_rejected_packet_or_sleep() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::Ambient), (7, Effect::Ambient)]);
    let now = Instant::now() + Duration::from_secs(2);
    f.session.send_screen(&mut f.port, now);
    assert!(f.port.screen.is_empty());
    handle(&mut f, Request::ShareScreen { on: true });
    let white = vec![255; 240 * 80 * 3];
    f.session.screen.frame(240, 80, &white);
    for step in 0..20 {
        let at = now + Duration::from_millis(32 * step);
        f.session.send_screen(&mut f.port, at);
        f.session
            .send_screen(&mut f.port, at + Duration::from_millis(31));
    }
    assert_eq!(f.port.screen.len(), 40);
    assert!(
        f.port.screen[..2]
            .iter()
            .all(|frame| frame[4..] == [0; 360])
    );
    assert_eq!(&f.port.screen[38][..8], &[11, 0, 15, 0, 0, 216, 254, 160]);
    assert_eq!(f.port.screen[39][1], 6);
    f.port.fail_lighting = true;
    f.session
        .send_screen(&mut f.port, now + Duration::from_secs(1));
    f.session
        .send_screen(&mut f.port, now + Duration::from_secs(2));
    assert_eq!(f.port.screen.len(), 41);
    assert!(f.session.has_device());
    assert!(f.session.screen_due().is_none());
    handle(&mut f, Request::ShareScreen { on: true });
    let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::ScreenLighting { sharing: false, .. }))
    );
    f.session.woke();
    assert!(f.session.screen_due().is_none());
    assert!(f.port.log.is_empty());
}

#[test]
fn screen_area_maps_an_edge_in_reverse_and_never_writes_settings() {
    let mut f = fixture();
    listening(&mut f, &[(1, Effect::Ambient)]);
    let area = coldplate_ipc::ScreenArea {
        reverse: true,
        brightness: 500,
        ..Default::default()
    };
    handle(&mut f, Request::SetScreenArea { led: 1, area });
    handle(&mut f, Request::ShareScreen { on: true });
    let mut pixels = vec![0; 120 * 80 * 3];
    for row in pixels.as_chunks_mut::<360>().0.iter_mut().take(8) {
        row[..24].fill(255);
    }
    let now = Instant::now() + Duration::from_secs(2);
    f.session.screen.frame(120, 80, &pixels);
    for step in 0..20 {
        f.session
            .send_screen(&mut f.port, now + Duration::from_millis(step * 32));
    }
    let last = f.port.screen.last().unwrap();
    assert_eq!(&last[4..60], &[0; 56]);
    assert_eq!(&last[60..64], &[0, 54, 58, 46]);
    listening(&mut f, &[(1, Effect::SoundBars)]);
    f.session
        .send_screen(&mut f.port, now + Duration::from_secs(1));
    assert!(f.session.screen_due().is_none());
    assert_eq!(f.port.screen.len(), 20);
    assert!(f.port.log.is_empty());
}

#[test]
fn stopping_screen_sharing_during_readback_still_checks_the_connection() {
    for client in [0, 7] {
        let mut f = fixture();
        listening(&mut f, &[(1, Effect::Ambient)]);
        handle(&mut f, Request::ShareScreen { on: true });
        let now = Instant::now() + Duration::from_secs(2);
        f.session.screen.frame(240, 80, &vec![255; 240 * 80 * 3]);
        f.session.send_screen(&mut f.port, now);
        assert_eq!(f.port.screen.len(), 1);
        f.session.listening.reports = Some(super::super::connection::Readback::Status);
        let mut share = |on, queued| {
            let request = Request::ShareScreen { on };
            let at = f.session.request_time(&request, queued);
            f.session
                .handle_from(client, request, Some(&mut f.port), at, Instant::now())
        };
        assert!(matches!(
            &share(true, Instant::now()).reply[..],
            [Event::Failed { .. }]
        ));
        assert!(matches!(
            &share(false, Instant::now() - Duration::from_secs(60)).reply[..],
            [Event::Failed { .. }]
        ));
        let stopped = share(false, Instant::now());
        assert_eq!(stopped.reply, [Event::Done]);
        assert!(
            stopped
                .broadcast
                .iter()
                .any(|event| matches!(event, Event::ScreenLighting { sharing: false, .. }))
        );
        assert!(f.session.screen_due().is_none());
        f.session
            .send_screen(&mut f.port, now + Duration::from_secs(1));
        assert_eq!(f.port.screen.len(), 1);
    }
}
