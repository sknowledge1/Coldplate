use coldplate_proto::octo::CurvePoint;

use super::*;

pub(super) fn input(id: &str) -> InputValue {
    InputValue {
        id: id.into(),
        name: id.to_uppercase(),
        active: true,
        unit: Unit::Percent,
        decimals: 0,
        minimum: 0.0,
        maximum: 100.0,
        startup: 20.0,
        restore: true,
        controls: vec![InputControl::slider()],
        icon: String::new(),
    }
}

pub(super) fn status_holding(overrides: &[Override; OVERRIDE_CHANNELS]) -> Vec<u8> {
    let mut report = status_with_water(3400);
    for (index, one) in overrides.iter().enumerate() {
        let at = 0xE5 + 8 * index;
        report[at..at + 2].copy_from_slice(&one.input_offset.to_be_bytes());
        report[at + 2..at + 4].copy_from_slice(&one.output_offset.to_be_bytes());
        report[at + 4..at + 6].copy_from_slice(&one.output_scale.to_be_bytes());
    }
    report
}

pub(super) fn status_at(demand: u16, overrides: &[Override; OVERRIDE_CHANNELS]) -> Vec<u8> {
    let mut report = status_holding(overrides);
    for fan in 0..Fan::COUNT {
        let at = 0xEB + 8 * fan;
        report[at..at + 2].copy_from_slice(&demand.to_be_bytes());
    }
    report
}

#[test]
fn a_refused_override_is_never_sent_even_after_a_restart() {
    for blocked in ["engine.toml", "accounts.json"] {
        let mut f = fixture();
        let path = f.config_path.with_file_name(blocked);
        let automation = f.config_path.with_file_name("automation.json");
        let original = b"{ \"version\": 5, \"overrides\": [] }\n";
        fs::create_dir_all(&path).unwrap();
        fs::write(&automation, original).unwrap();
        let reply = handle(
            &mut f,
            Request::SetOverride {
                fan: 8,
                settings: FanOverride {
                    input_offset: 1.5,
                    ..FanOverride::default()
                },
                confirmed: false,
            },
        );
        assert!(matches!(&reply.reply[..], [Event::Failed { .. }]));
        assert_eq!(fs::read(&automation).unwrap(), original);
        let neutral = status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
        sample_report(&mut f, 1, &neutral);
        assert!(f.port.overrides.is_empty());
        fs::remove_dir(&path).unwrap();

        f.session = Session::new(
            Config::load_or_default(&f.config_path).unwrap(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            f.session.hardware.clone(),
            Box::new(FakeDoer {
                done: Rc::clone(&f.done),
            }),
        );
        f.session.connected(&mut f.port, octo()).unwrap();
        sample_report(&mut f, 2, &neutral);
        assert!(f.port.overrides.is_empty());
    }
}

#[test]
fn an_override_is_sent_when_the_device_holds_something_else() {
    let mut f = fixture();
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    let sample = |f: &mut Fixture, time: u64, held: &[Override; OVERRIDE_CHANNELS]| {
        f.session
            .sample(
                time,
                Some(&status_holding(held)),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
    };
    sample(&mut f, 1, &neutral);
    assert!(f.port.overrides.is_empty());

    let settings = FanOverride {
        input_offset: 1.5,
        output_offset: -10.0,
        output_scale: 1.2,
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings,
            confirmed: false,
        },
    );
    f.session.device.as_mut().unwrap().info.firmware = 1016;
    sample(&mut f, 2, &neutral);
    assert!(f.port.overrides.is_empty());
    f.session.device.as_mut().unwrap().info.firmware = 1017;
    sample(&mut f, 3, &neutral);
    let mut wanted = neutral;
    wanted[7] = Override {
        input_offset: 150,
        output_offset: -1000,
        output_scale: 1200,
    };
    assert_eq!(f.port.overrides, [wanted]);
    sample(&mut f, 4, &wanted);
    assert_eq!(f.port.overrides.len(), 1);
    sample(&mut f, 5, &neutral);
    assert_eq!(f.port.overrides.len(), 2);

    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings: FanOverride::default(),
            confirmed: false,
        },
    );
    sample(&mut f, 6, &wanted);
    assert_eq!(f.port.overrides.last(), Some(&neutral));

    let settings = FanOverride {
        input_offset: 5.0,
        output_offset: 5.0,
        output_scale: 0.5,
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetStripOverride { strip: 2, settings });
    sample(&mut f, 7, &neutral);
    let mut strips = neutral;
    strips[9].output_scale = 500;
    assert_eq!(f.port.overrides.last(), Some(&strips));
    let refused = handle(
        &mut f,
        Request::SetStripOverride {
            strip: 0,
            settings: FanOverride::default(),
        },
    );
    assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));

    for settings in [
        FanOverride {
            output_scale: -1.0,
            ..FanOverride::default()
        },
        FanOverride {
            input_offset: f64::NAN,
            ..FanOverride::default()
        },
    ] {
        let refused = handle(
            &mut f,
            Request::SetOverride {
                fan: 8,
                settings,
                confirmed: false,
            },
        );
        assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
    }
}

#[test]
fn an_override_from_a_percentage_scales_by_its_share() {
    let mut f = fixture();
    let mut level = input("inv");
    level.decimals = 1;
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![level],
        },
    );
    handle(
        &mut f,
        Request::SetInput {
            id: "inv".into(),
            value: 20.8,
        },
    );
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/inv".into(),
        output_source: "host/input/inv".into(),
        scale_source: "host/input/inv".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings,
            confirmed: false,
        },
    );
    let strip = FanOverride {
        linked: true,
        scale_source: "host/input/inv".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetStripOverride {
            strip: 1,
            settings: strip,
        },
    );
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    f.session
        .sample(
            1,
            Some(&status_holding(&neutral)),
            vec![Some(6550); 4],
            Some(&mut f.port),
        )
        .unwrap();
    let sent = f.port.overrides.last().expect("the override was sent");
    assert_eq!(
        sent[7],
        Override {
            input_offset: 2080,
            output_offset: 2080,
            output_scale: 208
        }
    );
    assert_eq!(
        sent[8],
        Override {
            output_scale: 208,
            ..Override::NONE
        }
    );
}

#[test]
fn raw_outputs_cannot_change_an_octo_override() {
    for settings in [
        FanOverride {
            linked: true,
            input_source: "host/aquaero/aux/led3".into(),
            output_source: "host/aquaero-usb/abc/aux/power2".into(),
            scale_source: "host/aquaero/aux/relay".into(),
            ..FanOverride::default()
        },
        FanOverride {
            linked: true,
            scale_source: "host/aquastreamultimate/abc/fan/torque-raw".into(),
            ..FanOverride::default()
        },
        FanOverride {
            linked: true,
            scale_source: "host/aquastreamultimate/abc/fan/output-raw".into(),
            ..FanOverride::default()
        },
    ] {
        let mut f = fixture();
        for request in [
            Request::SetOverride {
                fan: 8,
                settings: settings.clone(),
                confirmed: false,
            },
            Request::SetStripOverride {
                strip: 1,
                settings: settings.clone(),
            },
        ] {
            let refused = handle(&mut f, request);
            assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
        }
        assert!(f.session.config.play.overrides.is_empty());
        f.session.config.play.overrides = vec![settings; OVERRIDE_CHANNELS];
        let held = f
            .session
            .own_overrides(&|id| Some(if id.ends_with("relay") { 0.0 } else { 5882.0 }));
        assert_eq!(held, [Override::NONE; OVERRIDE_CHANNELS]);
    }
}

#[test]
fn a_linked_override_is_held_to_the_typed_ranges() {
    let mut f = fixture();
    let mut big = input("big");
    big.unit = Unit::Number;
    big.minimum = -1000.0;
    big.maximum = 1000.0;
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![big],
        },
    );
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/big".into(),
        output_source: "host/input/big".into(),
        scale_source: "host/input/big".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings,
            confirmed: false,
        },
    );
    let strip = FanOverride {
        linked: true,
        scale_source: "host/input/big".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetStripOverride {
            strip: 1,
            settings: strip,
        },
    );
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    for (time, value, offset, scale) in [(1, 500.0, 10_000, 10_000), (2, -500.0, -10_000, 0)] {
        handle(
            &mut f,
            Request::SetInput {
                id: "big".into(),
                value,
            },
        );
        f.session
            .sample(
                time,
                Some(&status_holding(&neutral)),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
        let sent = f.port.overrides.last().expect("the override was sent");
        assert_eq!(
            sent[7],
            Override {
                input_offset: offset,
                output_offset: offset,
                output_scale: scale
            }
        );
        assert_eq!(
            sent[8],
            Override {
                output_scale: scale,
                ..Override::NONE
            }
        );
    }
}

#[test]
fn an_override_linked_to_an_input_follows_it_while_inputs_are_off() {
    let mut f = fixture();
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![input("level")],
        },
    );
    handle(
        &mut f,
        Request::SetInput {
            id: "level".into(),
            value: 12.0,
        },
    );
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/level".into(),
        ..FanOverride::default()
    };
    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings,
            confirmed: false,
        },
    );
    f.session.config.service.modules.inputs = false;
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    f.session
        .sample(
            1,
            Some(&status_holding(&neutral)),
            vec![Some(6550); 4],
            Some(&mut f.port),
        )
        .unwrap();
    let mut wanted = neutral;
    wanted[7].input_offset = 1200;
    assert_eq!(f.port.overrides, [wanted]);
}

#[test]
fn an_override_linked_to_a_virtual_sensor_gets_its_neutral_number_while_virtual_sensors_are_off() {
    let mut f = fixture();
    let sensor = VirtualSensor {
        id: "water".into(),
        name: "Water".into(),
        active: true,
        unit: Unit::Celsius,
        keep: false,
        graph: graph_of(vec![reading(2, "host/hwmon/cpu/temp1")]),
    };
    handle(
        &mut f,
        Request::SetVirtualSensors {
            protocol: PROTOCOL,
            sensors: vec![sensor],
        },
    );
    let settings = FanOverride {
        linked: true,
        input_source: "host/virtual/water".into(),
        ..FanOverride::default()
    };
    assert_eq!(
        handle(
            &mut f,
            Request::SetOverride {
                fan: 8,
                settings,
                confirmed: false
            }
        )
        .reply,
        [Event::Done]
    );
    let sample = |f: &mut Fixture, time: u64, held: &[Override; OVERRIDE_CHANNELS]| {
        f.session
            .sample(
                time,
                Some(&status_holding(held)),
                vec![Some(4550), None, None, None],
                Some(&mut f.port),
            )
            .unwrap();
    };
    let neutral = [Override::NONE; OVERRIDE_CHANNELS];
    let mut following = neutral;
    following[7].input_offset = 4550;
    sample(&mut f, 1, &neutral);
    assert_eq!(f.port.overrides, [following]);
    f.session.config.service.modules.virtual_sensors = false;
    sample(&mut f, 2, &following);
    assert_eq!(f.port.overrides, [following, neutral]);
    f.session.config.service.modules.virtual_sensors = true;
    sample(&mut f, 3, &neutral);
    assert_eq!(f.port.overrides, [following, neutral, following]);
}

#[test]
fn a_refused_read_preserves_held_overrides_except_for_missing_links() {
    let mut f = fixture();
    let mut config = vec![FanOverride::default(); OVERRIDE_CHANNELS];
    config[0].output_scale = 0.9;
    config[1].linked = true;
    config[1].input_source = "host/hwmon/cpu/temp1".into();
    config[1].scale_source = "host/hwmon/cpu/temp1".into();
    config[FIRST_STRIP_CHANNEL].linked = true;
    config[FIRST_STRIP_CHANNEL].scale_source = "host/hwmon/cpu/temp1".into();
    f.session.config.play.overrides = config;
    let mut held = [Override::NONE; OVERRIDE_CHANNELS];
    held[0].output_scale = 1200;
    held[1].input_offset = -320;
    held[1].output_offset = 345;
    held[1].output_scale = 500;
    held[FIRST_STRIP_CHANNEL].output_scale = 750;
    held[FIRST_STRIP_CHANNEL + 1].output_scale = 125;
    f.session.listening.reports = Some(super::super::connection::Readback::Save);
    let sample = |f: &mut Fixture, time, value, reported: &[_; OVERRIDE_CHANNELS]| {
        f.session
            .sample(
                time,
                Some(&status_holding(reported)),
                vec![value; 4],
                Some(&mut f.port),
            )
            .unwrap();
    };
    sample(&mut f, 1, Some(1500), &held);
    assert!(f.port.overrides.is_empty());
    f.session.device.as_mut().unwrap().info.firmware = 1016;
    sample(&mut f, 2, None, &held);
    assert!(f.port.overrides.is_empty());
    f.session.device.as_mut().unwrap().info.firmware = 1021;
    sample(&mut f, 3, None, &held);
    let mut fallback = held;
    fallback[1].input_offset = 0;
    fallback[1].output_scale = 1000;
    fallback[FIRST_STRIP_CHANNEL].output_scale = 1000;
    assert_eq!(f.port.overrides, [fallback]);
    sample(&mut f, 4, None, &fallback);
    sample(&mut f, 5, Some(1500), &fallback);
    assert_eq!(f.port.overrides, [fallback]);
    f.session.listening.reports = None;
    sample(&mut f, 6, Some(1500), &fallback);
    let resumed = f.port.overrides.last().unwrap();
    assert_eq!(resumed[0].output_scale, 900);
    assert_eq!(resumed[1].input_offset, 1500);
    assert_eq!(resumed[FIRST_STRIP_CHANNEL + 1], Override::NONE);
}

#[test]
fn a_stop_releases_only_linked_parts_that_lower_a_fan() {
    let stopped = |firmware: u16, unseen: bool, fails: bool| {
        let mut f = fixture();
        let mut config = vec![FanOverride::default(); OVERRIDE_CHANNELS];
        for channel in [0, 1, FIRST_STRIP_CHANNEL] {
            config[channel] = FanOverride {
                linked: true,
                input_source: "host/input/level".into(),
                output_source: "host/input/level".into(),
                scale_source: "host/input/level".into(),
                ..FanOverride::default()
            };
        }
        config[2].output_scale = 0.4;
        config[2].input_offset = -5.0;
        let mut held = [Override::NONE; OVERRIDE_CHANNELS];
        held[0] = Override {
            input_offset: -500,
            output_offset: -2000,
            output_scale: 300,
        };
        held[1] = Override {
            input_offset: 500,
            output_offset: 1000,
            output_scale: 1500,
        };
        held[2].output_scale = 400;
        held[2].input_offset = -500;
        held[FIRST_STRIP_CHANNEL].output_scale = 300;
        f.session.config.play.overrides = config;
        let shown = if unseen {
            [Override::NONE; OVERRIDE_CHANNELS]
        } else {
            held
        };
        f.session.reading.0 = Some(Status::parse(&status_holding(&shown)).unwrap());
        f.session.overrides_unseen = unseen.then_some(held);
        f.session.device.as_mut().unwrap().info.firmware = firmware;
        f.port.fail_overrides = fails;
        f.session.finish(Some(&mut f.port));
        let mut released = held;
        released[0] = Override::NONE;
        (f.port.overrides, released)
    };
    for unseen in [false, true] {
        let (sent, released) = stopped(1017, unseen, false);
        assert_eq!(sent, [released]);
        assert!(stopped(1016, unseen, false).0.is_empty());
        assert!(stopped(1017, unseen, true).0.is_empty());
    }
}

#[test]
fn a_stop_keeps_a_linked_input_offset_only_where_it_speeds_up_a_fan() {
    let rising = |point: i32| 3000 + 100 * point;
    let falling = |point: i32| 6000 - 100 * point;
    let mixed = |point: i32| 3000 + 100 * (point - 8).abs();
    let stopped = |mode: i32, power: &dyn Fn(i32) -> i32, demand: u16| {
        let mut f = fixture();
        let fan = Fan::from_number(1).unwrap();
        let settings = &mut f.session.device.as_mut().unwrap().settings;
        settings.set(Setting::Mode(fan), mode).unwrap();
        for (point, at) in CurvePoint::all().zip(0..) {
            for (setting, value) in [
                (Setting::CurveTemperature(fan, point), 2000 + 100 * at),
                (Setting::CurvePower(fan, point), power(at)),
            ] {
                settings.set(setting, value).unwrap();
            }
        }
        f.session.config.play.overrides = vec![FanOverride {
            linked: true,
            input_source: "host/input/level".into(),
            ..FanOverride::default()
        }];
        let mut held = [Override::NONE; OVERRIDE_CHANNELS];
        held[0].input_offset = -500;
        f.session.reading.0 = Some(Status::parse(&status_at(demand, &held)).unwrap());
        f.session.finish(Some(&mut f.port));
        f.port.overrides
    };
    let released = [[Override::NONE; OVERRIDE_CHANNELS]];
    let (preset, target, curve, follows) = (0, 1, 2, 4);
    for mode in [preset, target, follows] {
        assert_eq!(stopped(mode, &falling, 4000), released, "mode {mode}");
    }
    assert_eq!(stopped(curve, &rising, 4000), released);
    assert_eq!(stopped(curve, &mixed, 4000), released);
    assert_eq!(stopped(curve, &|_| 4000, 4000), released);
    assert!(stopped(curve, &falling, 4000).is_empty());
    assert_eq!(stopped(curve, &falling, 0), released);
}

#[test]
fn a_stop_sends_no_override_when_nothing_lowers_a_fan() {
    let mut f = fixture();
    f.session.config.play.overrides = vec![
        FanOverride {
            linked: true,
            scale_source: "host/input/level".into(),
            ..FanOverride::default()
        };
        OVERRIDE_CHANNELS
    ];
    sample_report(
        &mut f,
        1,
        &status_holding(&[Override::NONE; OVERRIDE_CHANNELS]),
    );
    f.port.overrides.clear();
    f.session.finish(Some(&mut f.port));
    assert!(f.port.overrides.is_empty());
}

#[test]
fn an_override_that_could_slow_a_pump_needs_a_confirmation_from_every_client() {
    let mut f = fixture();
    let marked = handle(
        &mut f,
        Request::MarkPump {
            fan: 7,
            pump: Some(true),
        },
    );
    assert_eq!(marked.reply.last(), Some(&Event::Done));
    let set = |f: &mut Fixture, fan, settings: &FanOverride, confirmed| {
        let settings = settings.clone();
        handle(
            f,
            Request::SetOverride {
                fan,
                settings,
                confirmed,
            },
        )
        .reply
    };
    let held = |f: &Fixture| f.session.config.play.overrides.get(6).cloned();
    let stopped = FanOverride {
        output_scale: 0.0,
        ..FanOverride::default()
    };
    let faster = FanOverride {
        output_offset: 20.0,
        ..FanOverride::default()
    };
    let linked = FanOverride {
        linked: true,
        output_source: "host/cpu/load".into(),
        ..FanOverride::default()
    };
    let older = r#"{"type":"set-override","fan":7,"settings":{"output-scale":0.0}}"#;
    let older: Request = serde_json::from_str(older).unwrap();
    let refused = handle(&mut f, older).reply;
    assert!(
        matches!(&refused[..], [Event::Failed { message }] if message.contains("pump output 7")),
        "{refused:?}"
    );
    assert_eq!(held(&f), None);
    assert_eq!(set(&mut f, 1, &stopped, false), [Event::Done]);
    assert_eq!(set(&mut f, 7, &faster, false), [Event::Done]);
    let warmer = FanOverride {
        input_offset: 5.0,
        ..faster.clone()
    };
    for next in [&stopped, &linked, &warmer, &FanOverride::default()] {
        let refused = set(&mut f, 7, next, false);
        assert!(matches!(&refused[..], [Event::Failed { .. }]), "{next:?}");
        assert_eq!(held(&f), Some(faster.clone()));
    }
    let link = |confirmed| Request::LinkOverride {
        fan: 7,
        input_offset: false,
        output_offset: true,
        output_scale: false,
        confirmed,
    };
    let refused = handle(&mut f, link(false)).reply;
    assert!(matches!(&refused[..], [Event::Failed { .. }]));
    assert!(f.session.config.play.inputs.is_empty());
    assert_eq!(held(&f), Some(faster.clone()));
    assert_eq!(handle(&mut f, link(true)).reply, [Event::Done]);
    assert_eq!(f.session.config.play.inputs[0].icon, "fan");
    assert_eq!(handle(&mut f, link(false)).reply, [Event::Done]);
    assert_eq!(set(&mut f, 7, &stopped, true), [Event::Done]);
    assert_eq!(held(&f), Some(stopped.clone()));
    assert_eq!(set(&mut f, 7, &faster, false), [Event::Done]);
    f.session.disconnected();
    for confirmed in [false, true] {
        let refused = set(&mut f, 7, &stopped, confirmed);
        assert!(matches!(&refused[..], [Event::Failed { .. }]));
        assert_eq!(held(&f), Some(faster.clone()));
    }
}
