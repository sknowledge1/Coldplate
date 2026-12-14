use super::*;

fn input(id: &str) -> InputValue {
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

fn status_holding(overrides: &[Override; OVERRIDE_CHANNELS]) -> Vec<u8> {
    let mut report = status_with_water(3400);
    for (index, one) in overrides.iter().enumerate() {
        let at = 0xE5 + 8 * index;
        report[at..at + 2].copy_from_slice(&one.input_offset.to_be_bytes());
        report[at + 2..at + 4].copy_from_slice(&one.output_offset.to_be_bytes());
        report[at + 4..at + 6].copy_from_slice(&one.output_scale.to_be_bytes());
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
    handle(&mut f, Request::SetOverride { fan: 8, settings });
    sample(&mut f, 2, &neutral);
    let mut wanted = neutral;
    wanted[7] = Override {
        input_offset: 150,
        output_offset: -1000,
        output_scale: 1200,
    };
    assert_eq!(f.port.overrides, [wanted]);
    sample(&mut f, 3, &wanted);
    assert_eq!(f.port.overrides.len(), 1);
    sample(&mut f, 4, &neutral);
    assert_eq!(f.port.overrides.len(), 2);

    handle(
        &mut f,
        Request::SetOverride {
            fan: 8,
            settings: FanOverride::default(),
        },
    );
    sample(&mut f, 5, &wanted);
    assert_eq!(f.port.overrides.last(), Some(&neutral));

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
        let refused = handle(&mut f, Request::SetOverride { fan: 8, settings });
        assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
    }
}

fn wanting_an_override_on_fan_8(firmware: u16) -> Fixture {
    let mut f = fixture();
    let settings = FanOverride {
        input_offset: 1.5,
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetOverride { fan: 8, settings });
    f.session.device.as_mut().unwrap().info.firmware = firmware;
    let neutral = status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
    for time in 1..=3 {
        f.session
            .sample(time, Some(&neutral), vec![None; 4], Some(&mut f.port))
            .unwrap();
    }
    f
}

#[test]
fn no_override_packet_goes_to_an_octo_below_firmware_1017() {
    let f = wanting_an_override_on_fan_8(1016);
    assert!(f.port.overrides.is_empty());
    let f = wanting_an_override_on_fan_8(1017);
    assert_eq!(f.port.overrides.len(), 3);
}

#[test]
fn a_strip_override_scales_its_brightness_as_recorded() {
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
    let mut wanted = neutral;
    let settings = FanOverride {
        input_offset: 5.0,
        output_offset: 5.0,
        output_scale: 0.5,
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetStripOverride { strip: 2, settings });
    sample(&mut f, 1, &neutral);
    wanted[9].output_scale = 500;
    assert_eq!(f.port.overrides.last(), Some(&wanted));

    let refused = handle(
        &mut f,
        Request::SetStripOverride {
            strip: 0,
            settings: FanOverride::default(),
        },
    );
    assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
}

#[test]
fn an_override_from_a_percentage_scales_by_its_share() {
    let mut f = fixture();
    let mut level = input("inv");
    level.decimals = 1;
    handle(
        &mut f,
        Request::SetInputs {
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
    handle(&mut f, Request::SetOverride { fan: 8, settings });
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
            .overrides_now(&|id| Some(if id.ends_with("relay") { 0.0 } else { 5882.0 }));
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
    handle(&mut f, Request::SetInputs { inputs: vec![big] });
    let settings = FanOverride {
        linked: true,
        input_source: "host/input/big".into(),
        output_source: "host/input/big".into(),
        scale_source: "host/input/big".into(),
        ..FanOverride::default()
    };
    handle(&mut f, Request::SetOverride { fan: 8, settings });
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
    handle(&mut f, Request::SetOverride { fan: 8, settings });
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
            sensors: vec![sensor],
        },
    );
    let settings = FanOverride {
        linked: true,
        input_source: "host/virtual/water".into(),
        ..FanOverride::default()
    };
    assert_eq!(
        handle(&mut f, Request::SetOverride { fan: 8, settings }).reply,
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
