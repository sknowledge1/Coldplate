use super::*;

fn with_firmware(firmware: u16) -> Vec<u8> {
    let mut report = before_restart();
    report[FIRMWARE_OFFSET..FIRMWARE_OFFSET + 2].copy_from_slice(&firmware.to_be_bytes());
    report
}

fn fed_and_overridden(f: &mut Fixture) {
    feed(f, 1, "hwmon/cpu/temp1");
    let settings = FanOverride {
        input_offset: 1.5,
        ..FanOverride::default()
    };
    handle(
        f,
        Request::SetOverride {
            fan: 8,
            settings,
            confirmed: false,
        },
    );
    f.port.log.clear();
    f.port.sent.clear();
    f.port.overrides.clear();
}

#[test]
fn buffered_reports_feed_once_and_still_check_each_firmware() {
    let mut f = fixture();
    fed_and_overridden(&mut f);
    let mut latest = None;
    let fresh = later(&before_restart(), 2, None);
    for report in [before_restart(), with_firmware(1), fresh.clone()] {
        f.session.keep_latest_status(&mut latest, report).unwrap();
    }
    assert_eq!(latest.as_ref(), Some(&fresh));
    sample_report(&mut f, 1, &latest.take().unwrap());
    assert_eq!(f.port.sent.len(), 1);
    for _ in 0..3 {
        f.session
            .keep_latest_status(&mut latest, with_firmware(1))
            .unwrap();
    }
    let result = f.session.keep_latest_status(&mut latest, fresh);
    assert!(matches!(result, Err(DeviceError::NotRunning(_))));
    assert_eq!(f.port.sent.len(), 1);
}

#[test]
fn two_status_reports_without_a_running_firmware_send_nothing_and_a_third_lets_go() {
    let mut f = fixture();
    fed_and_overridden(&mut f);
    let odd = with_firmware(1);
    sample_report(&mut f, 1, &odd);
    sample_report(&mut f, 2, &with_firmware(0));
    assert!(f.port.log.is_empty());
    assert!(f.port.sent.is_empty());
    assert!(f.port.overrides.is_empty());
    let third = f
        .session
        .sample(3, Some(&odd), Vec::new(), Some(&mut f.port));
    assert!(matches!(third, Err(DeviceError::NotRunning(_))));
    assert!(f.port.sent.is_empty() && f.port.overrides.is_empty());
    sample_report(&mut f, 4, &before_restart());
    assert!(!f.port.sent.is_empty());
}

#[test]
fn after_one_odd_status_report_no_save_or_setting_goes_out_until_a_running_one() {
    let mut f = fixture();
    handle(&mut f, set("fan8.power", 500));
    f.port.log.clear();
    sample_report(&mut f, 1, &with_firmware(1));
    let due = f.start + SAVE_DELAY;
    f.session.tick(Some(&mut f.port), due).unwrap();
    f.session
        .handle(set("fan8.power", 600), Some(&mut f.port), due);
    f.session.save_now(&mut f.port).unwrap();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert!(f.port.log.is_empty());
    assert_eq!(fan8_power(&f.port), 500);
    sample_report(&mut f, 2, &before_restart());
    f.session.tick(Some(&mut f.port), due).unwrap();
    assert_eq!(f.port.log, ["save"]);
}

#[test]
fn a_device_whose_query_shows_no_running_firmware_is_not_touched() {
    let mut f = fixture();
    for firmware in [1, 999] {
        let mut port = FakePort::new();
        let info = DeviceInfo { firmware, ..octo() };
        let connected = f.session.connected(&mut port, info);
        assert!(matches!(connected, Err(DeviceError::NotRunning(_))));
        assert!(port.log.is_empty() && port.looked.is_empty());
        assert!(port.sent.is_empty() && port.overrides.is_empty());
    }
}

#[test]
fn after_one_odd_status_report_no_request_reaches_the_device() {
    let mut f = fixture();
    let mut profiles = GlobalProfiles::default();
    profiles.profiles[1].actions = vec![device_profile(3)];
    handle(&mut f, Request::SetGlobalProfiles { profiles });
    f.session.config.play.hotkeys.push(Hotkey {
        reading: String::new(),
        id: "test".into(),
        name: "Test".into(),
        keys: String::new(),
        actions: vec![device_profile(2)],
    });
    let never = graph_of(vec![Block::new(2, Kind::Constant { value: 0.0 }, 0.0, 0.0)]);
    let switching = OutputAction {
        action: Action::SwitchProfile { profile: 2 },
        ..shutting_down("Switch", never)
    };
    handle(
        &mut f,
        Request::SetActions {
            protocol: PROTOCOL,
            actions: vec![switching],
        },
    );
    sample_report(&mut f, 1, &before_restart());
    f.port.log.clear();
    sample_report(&mut f, 2, &with_firmware(1));
    for request in [
        Request::SetSoftwareSensor {
            sensor: 1,
            source: Some("hwmon/cpu/temp1".into()),
            confirmed: false,
        },
        Request::RunAction { index: 0 },
        Request::SwitchGlobalProfile {
            profile: 2,
            again: false,
            ask: false,
        },
        Request::PressHotkey {
            hotkey: "test".into(),
        },
        set("fan8.power", 600),
    ] {
        handle(&mut f, request);
    }
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert_eq!(f.port.settings.get(Setting::ActiveProfile), 1);
}

#[test]
fn after_one_odd_status_report_no_alarm_or_state_request_reaches_the_device() {
    let mut f = failed_alarm_restore();
    let alarm = f.session.alarm_recovery().unwrap();
    f.port.looked.clear();
    sample_report(&mut f, 3, &with_firmware(1));
    let refused = |f: &mut Fixture, request: Request| {
        let outcome = handle(f, request.clone());
        assert!(
            matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
            "{request:?} was not refused"
        );
    };
    refused(
        &mut f,
        Request::ResolveAlarm {
            recovery: alarm,
            switch_on: true,
        },
    );
    refused(
        &mut f,
        Request::ForgetAlarms {
            alarms: FAN8_ALARM,
            confirmed: true,
        },
    );
    f.session.state.stored.check_alarms = true;
    let state = f.session.state_recovery().unwrap();
    refused(&mut f, Request::ReadState);
    refused(&mut f, Request::ConfirmState { recovery: state });
    assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    assert!(f.port.looked.is_empty(), "{:?}", f.port.looked);
}

#[test]
fn a_corrected_flow_scale_is_announced_once_where_the_flow_is_used() {
    let mut f = fixture();
    let report = with_firmware(1020);
    let seen = crate::state::DeviceSeen {
        starts: 1,
        firmware: 1020,
        ..Default::default()
    };
    let devices = &mut f.session.state.stored.devices;
    devices.insert("12345-00042".into(), seen);
    f.session.config.logs = vec![coldplate_ipc::LogSet {
        name: "Loop".into(),
        values: vec!["octo/flow".into()],
        ..Default::default()
    }];
    f.done.borrow_mut().clear();
    for time in 1..4 {
        sample_report(&mut f, time, &later(&report, time as u32, None));
    }
    let told = f.done.borrow();
    let told: Vec<_> = told.iter().filter(|line| line.contains("flow")).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Loop"));
}

#[test]
fn an_octo_with_an_unknown_firmware_takes_settings_without_a_word_about_it() {
    let mut f = fixture();
    let mut port = FakePort::new();
    let info = DeviceInfo {
        firmware: 4321,
        ..octo()
    };
    f.session.connected(&mut port, info).unwrap();
    f.port = port;
    sample_report(&mut f, 1, &with_firmware(4321));
    handle(&mut f, set("fan8.power", 600));
    assert_eq!(fan8_power(&f.port), 600);
    f.session.save_now(&mut f.port).unwrap();
    assert!(f.port.log.contains(&"save".into()), "{:?}", f.port.log);
    assert!(!copies::logged(&f).contains("tested on firmware"));
}
