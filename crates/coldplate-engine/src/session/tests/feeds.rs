use super::*;
use crate::usb_readings::{sensors, values};

#[test]
fn a_leakshield_can_receive_d5_pump_speed_and_flow_but_never_the_fan_or_stale_values() {
    use coldplate_ipc::leakshield::{Sources, Values};
    use coldplate_proto::d5next::{ChannelStatus, Status, USB_PRODUCT_ID};

    let mut f = fixture();
    let serial = "00000-00010";
    f.session
        .seen
        .push(seen_device(USB_PRODUCT_ID, serial, "D5 NEXT"));
    let mut pump = Status {
        pump: ChannelStatus {
            rpm: 2840,
            ..Default::default()
        },
        fan: ChannelStatus {
            rpm: 1820,
            ..Default::default()
        },
        flow_decilitres_per_hour: Some(1245),
        ..Default::default()
    };
    f.session.set_hardware(sensors::<Status>(serial).collect());
    f.session.reading.1 = values(Some(&pump)).collect();
    let id = crate::readings::serial_id(serial);
    let mut sources = Sources {
        pump: Some(format!("host/d5next/{id}/pump/speed")),
        flow: Some(format!("host/d5next/{id}/flow")),
    };
    let stale = f.session.leak_inputs(|_, _| false);
    assert!(f.session.leak_values(&sources, &stale).is_err());
    let inputs = f
        .session
        .leak_inputs(|product, s| product == USB_PRODUCT_ID && s == serial);
    assert_eq!(
        f.session.leak_values(&sources, &inputs).unwrap(),
        Values {
            rpm: Some(2840),
            flow: Some(1245)
        }
    );
    let expansion = crate::aquaero::usb_sensors(
        "00000-00003",
        std::iter::once(crate::aquaero::Slot::Temperature(8)),
    );
    f.session
        .set_hardware(expansion.chain(sensors::<Status>(serial)).collect());
    assert_eq!(
        f.session.leak_values(&sources, &inputs).unwrap(),
        Values {
            rpm: Some(2840),
            flow: Some(1245)
        }
    );
    f.session.set_hardware(sensors::<Status>(serial).collect());
    pump.flow_decilitres_per_hour = None;
    f.session.reading.1 = values(Some(&pump)).collect();
    assert!(f.session.leak_values(&sources, &inputs).is_err());
    sources.flow = None;
    sources.pump = Some(format!("host/d5next/{id}/fan/speed"));
    assert!(f.session.leak_values(&sources, &inputs).is_err());
}

#[test]
fn leakshield_uses_only_the_chosen_aquastream_even_if_another_has_the_same_serial() {
    use coldplate_ipc::leakshield::{Sources, Values};
    use coldplate_proto::{aquastream, aquastream_xt};

    let mut f = fixture();
    let serial = "00014-00000";
    let mut xt = seen_device(aquastream_xt::USB_PRODUCT_ID, serial, "aquastream XT");
    xt.hwmon = Some(coldplate_ipc::LinuxSensors {
        chip: "hwmon/xt".into(),
        usb_problem: String::new(),
        port: String::new(),
    });
    f.session.seen = vec![
        xt,
        seen_device(aquastream::USB_PRODUCT_ID, serial, "aquastream ULTIMATE"),
    ];
    let linux =
        [("fan1", Unit::Rpm), ("flow1", Unit::LitrePerHour)].map(|(slot, unit)| HostSensorInfo {
            id: format!("hwmon/xt/{slot}"),
            name: slot.into(),
            unit,
            folder: Vec::new(),
        });
    f.session.set_hardware(
        sensors::<aquastream::Status>(serial)
            .chain(sensors::<aquastream_xt::Status>(serial))
            .chain(linux)
            .collect(),
    );
    let mut pump = aquastream::Status::default();
    pump.pump.rpm = 4795;
    pump.fan.rpm = 1873;
    pump.flow_decilitres_per_hour = Some(1045);
    let sample = |pump_rpm| {
        let xt = aquastream_xt::Status {
            pump_rpm,
            fan_rpm: Some(1700),
            ..Default::default()
        };
        values(Some(&pump))
            .chain(values(Some(&xt)))
            .chain([Some(3100 * 100), Some(100 * 100)])
            .collect::<Vec<_>>()
    };
    f.session.reading.1 = sample(Some(3846));
    let id = crate::readings::serial_id(serial);
    let mut sources = Sources {
        pump: Some(format!("host/aquastreamxt/{id}/pump/speed")),
        flow: Some(format!("host/aquastreamultimate/{id}/flow")),
    };
    let inputs = f.session.leak_inputs(|_, s| s == serial);
    assert!(inputs.iter().any(|i| i.id == "host/hwmon/xt/fan1"));
    assert!(!inputs.iter().any(|i| i.id.ends_with("/fan/speed")
        || i.id.ends_with("/flow1")
        || i.id == format!("host/aquastreamxt/{id}/flow")));
    assert_eq!(
        f.session.leak_values(&sources, &inputs).unwrap(),
        Values {
            rpm: Some(3846),
            flow: Some(1045)
        }
    );
    let stale_xt = f
        .session
        .leak_inputs(|product, _| product == aquastream::USB_PRODUCT_ID);
    assert!(f.session.leak_values(&sources, &stale_xt).is_err());
    for rpm in [None, Some(0), Some(999), Some(32767), Some(45_000_000)] {
        f.session.reading.1 = sample(rpm);
        assert!(f.session.leak_values(&sources, &inputs).is_err());
    }
    sources.pump = Some(format!("host/aquastreamultimate/{id}/pump/speed"));
    assert_eq!(
        f.session.leak_values(&sources, &stale_xt).unwrap().rpm,
        Some(4795)
    );
}

#[test]
fn leakshield_stops_when_the_meter_model_changes_even_with_the_same_serial() {
    use coldplate_ipc::leakshield::Sources;
    use coldplate_proto::highflow_usb::{Status, USB_PRODUCT_ID};

    let mut f = fixture();
    let serial = "00016";
    let mut meter = seen_device(USB_PRODUCT_ID, serial, "MPS");
    meter.hwmon = Some(coldplate_ipc::LinuxSensors {
        chip: "hwmon/highflow".into(),
        usb_problem: String::new(),
        port: String::new(),
    });
    f.session.seen = vec![meter];
    let linux = HostSensorInfo {
        id: "hwmon/highflow/flow1".into(),
        name: "Flow".into(),
        unit: Unit::LitrePerHour,
        folder: Vec::new(),
    };
    f.session
        .set_hardware(sensors::<Status>(serial).chain([linux]).collect());
    let sample = |flow| {
        values(Some(&Status {
            flow_decilitres_per_hour: flow,
            ..Default::default()
        }))
        .chain([Some(7000)])
        .collect::<Vec<_>>()
    };
    let mut feed = crate::leakshield::Feeder::default();
    let mut shield = coldplate_proto::leakshield::Status::default();
    let sources = Sources {
        pump: None,
        flow: Some(format!(
            "host/highflow-usb/{}/flow",
            crate::readings::serial_id(serial)
        )),
    };
    f.session.reading.1 = sample(Some(0));
    feed.demo(&f.session, &mut shield, 100);
    let old = feed.state().unwrap().revision;
    assert!(feed.change(&f.session, old, Some(sources.clone())).is_err());
    let linux = Sources {
        pump: None,
        flow: Some("host/hwmon/highflow/flow1".into()),
    };
    assert_eq!(
        f.session
            .leak_values(&linux, &feed.state().unwrap().inputs)
            .unwrap()
            .flow,
        Some(700)
    );
    for name in ["high flow USB / MPS", "mps pressure"] {
        f.session.seen[0].name = name.into();
        let inputs = f.session.leak_inputs(|_, _| true);
        assert!(f.session.leak_values(&linux, &inputs).is_err());
        assert!(f.session.leak_values(&sources, &inputs).is_err());
    }
    f.session.seen[0].name = "mps flow 100".into();
    feed.demo(&f.session, &mut shield, 101);
    let revision = feed.state().unwrap().revision;
    assert_ne!(old, revision);
    for flow in [None, Some(0x7fff), Some(0xffff)] {
        f.session.reading.1 = sample(flow);
        assert!(
            feed.change(&f.session, revision, Some(sources.clone()))
                .is_err()
        );
    }
    f.session.reading.1 = sample(Some(0));
    feed.change(&f.session, revision, Some(sources)).unwrap();
    feed.demo(&f.session, &mut shield, 102);
    assert_eq!(shield.flow_decilitres_per_hour, Some(0));
    f.session.seen[0].name = "high flow USB".into();
    f.session.reading.1 = sample(Some(5803));
    feed.demo(&f.session, &mut shield, 103);
    assert!(feed.state().unwrap().active.is_none());
    for time in 104..=113 {
        feed.demo(&f.session, &mut shield, time);
    }
    assert_eq!(shield.flow_decilitres_per_hour, Some(0));
}

#[test]
fn a_leakshield_feed_needs_fresh_readings_and_a_new_start_after_sleep() {
    use coldplate_ipc::leakshield::{Sources, Values};

    let mut f = fixture();
    let mut feed = crate::leakshield::Feeder::default();
    let mut shield = coldplate_proto::leakshield::Status {
        firmware: 1018,
        ..Default::default()
    };
    let mut status = Status::parse(&status_report()).unwrap();
    status.serial = (12345, 42);
    status.flow_decilitres_per_hour = 1265;
    f.session.reading.0 = Some(status);
    let sources = Sources {
        flow: Some("octo/flow".into()),
        pump: None,
    };
    feed.demo(&f.session, &mut shield, 100);
    let rev = feed.state().unwrap().revision;
    assert_eq!(shield.flow_decilitres_per_hour, None);
    let bad = Sources {
        pump: Some("host/hwmon/board/fan1".into()),
        ..sources.clone()
    };
    assert!(feed.change(&f.session, rev, Some(bad)).is_err());
    feed.change(&f.session, rev, Some(sources.clone())).unwrap();
    feed.demo(&f.session, &mut shield, 101);
    let sent = feed.state().unwrap().sent.unwrap();
    assert_eq!(
        sent.values,
        Values {
            rpm: None,
            flow: Some(1265)
        }
    );
    assert!(!sent.confirmed);
    assert!(feed.change(&f.session, rev, None).is_err());
    feed.demo(&f.session, &mut shield, 102);
    assert!(feed.state().unwrap().sent.unwrap().confirmed);
    f.session
        .reading
        .0
        .as_mut()
        .unwrap()
        .flow_decilitres_per_hour = 1187;
    for time in 103..=110 {
        feed.demo(&f.session, &mut shield, time);
    }
    assert_eq!(shield.flow_decilitres_per_hour, Some(1265));
    feed.demo(&f.session, &mut shield, 111);
    assert_eq!(shield.flow_decilitres_per_hour, Some(1187));
    f.session.going_to_sleep(None).unwrap();
    feed.demo(&f.session, &mut shield, 112);
    assert!(feed.state().is_none());
    f.session.woke();
    feed.demo(&f.session, &mut shield, 113);
    assert!(feed.state().unwrap().active.is_none());
    assert!(feed.change(&f.session, rev, Some(sources.clone())).is_err());
    let rev = feed.state().unwrap().revision;
    feed.change(&f.session, rev, Some(sources.clone())).unwrap();
    feed.demo(&f.session, &mut shield, 123);
    assert!(feed.state().unwrap().active.is_none());
    let rev = feed.state().unwrap().revision;
    feed.change(&f.session, rev, Some(sources)).unwrap();
    f.session.reading.0 = None;
    feed.demo(&f.session, &mut shield, 124);
    assert!(feed.state().unwrap().active.is_none());
    assert!(feed.state().unwrap().sent.is_none());
}

#[test]
fn a_reading_from_before_sleep_counts_for_three_seconds_after_waking() {
    for (fallback, held) in [(1, 0), (10, 3), (3600, 3)] {
        let mut f = fixture();
        let mut sensor = virtual_sensor("cpu", Unit::Celsius, "host/hwmon/cpu/temp1");
        for block in &mut sensor.graph.blocks {
            if let Kind::Source {
                fallback_seconds, ..
            } = &mut block.kind
            {
                *fallback_seconds = fallback;
            }
        }
        let sensors = vec![sensor];
        handle(
            &mut f,
            Request::SetVirtualSensors {
                sensors,
                protocol: PROTOCOL,
            },
        );
        assert_eq!(feed(&mut f, 1, "virtual/cpu").reply, [Event::Done]);
        let sample = |f: &mut Fixture, time, cpu| {
            f.session
                .sample(time, Some(&status_report()), vec![cpu], Some(&mut f.port))
                .unwrap();
            f.port.sent.last().unwrap()[0]
        };
        let celsius = |value| Some(SoftwareSensorValue::Temperature(Temperature(value)));
        assert_eq!(sample(&mut f, 100, Some(3000)), celsius(3000));
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        f.session.woke();
        for second in 0..6 {
            let expected = if second < held { 3000 } else { 10000 };
            assert_eq!(sample(&mut f, 3701 + second, None), celsius(expected));
        }
        assert_eq!(sample(&mut f, 3707, Some(3100)), celsius(3100));
    }
}

#[test]
fn a_device_that_is_late_after_waking_leaves_no_fallback_in_a_record() {
    let cpu = "host/hwmon/cpu/temp1";
    let highest = |id: &str, source: &str| {
        let mut larger = Block::new(3, Kind::Larger, 0.0, 0.0);
        larger.set_input(0, Input::From { from: 2 });
        larger.set_input(1, Input::From { from: 4 });
        let mut held = Block::new(4, Kind::Storage, 0.0, 0.0);
        held.set_input(0, Input::From { from: 3 });
        held.set_input(1, Input::Fixed(1.0));
        let mut sensor = virtual_sensor(id, Unit::Celsius, source);
        sensor.graph = Graph::empty();
        let blocks = [reading(2, source), larger, held];
        sensor.graph.blocks.extend(blocks);
        sensor.graph.blocks[0].set_input(0, Input::From { from: 4 });
        sensor
    };
    let sensors = vec![
        virtual_sensor("fan", Unit::Celsius, cpu),
        virtual_sensor("water", Unit::Celsius, cpu),
        highest("direct", cpu),
        highest("second", "host/virtual/water"),
    ];
    let mut f = fixture();
    handle(
        &mut f,
        Request::SetVirtualSensors {
            sensors,
            protocol: PROTOCOL,
        },
    );
    let sample = |f: &mut Fixture, time, cpu| {
        f.session
            .sample(time, Some(&status_report()), vec![cpu], Some(&mut f.port))
            .unwrap();
    };
    for time in 90..100 {
        sample(&mut f, time, Some(3000));
    }
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    f.session.woke();
    for time in 3701..3706 {
        sample(&mut f, time, None);
    }
    let kept = Some(3000);
    assert_eq!(f.session.virtual_last, [Some(10000), kept, kept, kept]);
    for time in 3706..3712 {
        sample(&mut f, time, Some(3000));
    }
    let stored: Vec<_> = f.session.state.stored.blocks.values().copied().collect();
    assert_eq!(stored, [30.0; 2]);
}

#[test]
fn quadro_packets_follow_only_the_saved_controller_after_restart_and_drop_missing_values() {
    use coldplate_ipc::quadro::{Feed, Feeds, Target};
    let mut f = fixture();
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1033,
        profile: Some(1),
        demo: false,
    };
    let other = Target {
        serial: "00000-00005".into(),
        ..target
    };
    let source = Feed {
        sensor: 16,
        source: "hwmon/cpu/temp1".into(),
        thousandths: 500,
        offset_hundredths: 500,
    };
    let mut set = Feeds {
        target: target.clone(),
        slots: Vec::new(),
    };
    let add = set.change(16, Some(source.clone()));
    assert_eq!(
        f.session.handle(add.clone(), None, f.start).reply,
        [Event::Done]
    );
    assert!(matches!(
        f.session.handle(add, None, f.start).reply[..],
        [Event::Failed { .. }]
    ));
    set.slots.push(source);
    f.session.config = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(f.session.config.quadro_feeds, [set.clone()]);
    let sample = |session: &mut Session, cpu| {
        session
            .sample(100, None, vec![cpu, Some(4000), None, None], None)
            .unwrap();
    };
    sample(&mut f.session, Some(5303));
    let mut expected = coldplate_proto::quadro::SoftwareValues::default();
    expected[15] = Some(celsius(3151));
    assert_eq!(f.session.quadro_values(&target), Some(&expected));
    assert!(f.session.quadro_values(&other).is_none());
    let loaded = Target {
        profile: Some(2),
        ..target.clone()
    };
    assert_eq!(f.session.quadro_values(&loaded), Some(&expected));
    for wrong in [
        Target {
            firmware: 1034,
            ..target.clone()
        },
        Target {
            demo: true,
            ..target.clone()
        },
    ] {
        assert!(f.session.quadro_values(&wrong).is_none());
    }
    for lost in [None, Some(i64::MAX)] {
        sample(&mut f.session, lost);
        assert_eq!(f.session.quadro_values(&target), Some(&Default::default()));
    }
    f.session.config.service.monitor.quadro = false;
    sample(&mut f.session, Some(5300));
    assert!(f.session.quadro_values(&target).is_none());
    assert_eq!(
        f.session.handle(set.change(16, None), None, f.start).reply,
        [Event::Done]
    );
    assert!(
        Config::load_or_default(&f.config_path)
            .unwrap()
            .quadro_feeds
            .is_empty()
    );
}

#[test]
fn a_quadro_feed_from_a_virtual_sensor_holds_no_value_while_virtual_sensors_are_off() {
    use coldplate_ipc::quadro::{Feed, Feeds, Target};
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
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1033,
        profile: Some(1),
        demo: false,
    };
    let set = Feeds {
        target: target.clone(),
        slots: Vec::new(),
    };
    let water = Feed {
        sensor: 1,
        source: "virtual/water".into(),
        thousandths: 1000,
        offset_hundredths: 0,
    };
    assert_eq!(
        f.session
            .handle(set.change(1, Some(water)), None, f.start)
            .reply,
        [Event::Done]
    );
    let sample = |f: &mut Fixture, time| {
        f.session
            .sample(time, None, vec![Some(4550), None, None, None], None)
            .unwrap();
        f.session.quadro_values(&target).unwrap()[0]
    };
    assert_eq!(sample(&mut f, 1), Some(celsius(4550)));
    f.session.config.service.modules.virtual_sensors = false;
    assert_eq!(sample(&mut f, 2), None);
    f.session.config.service.modules.virtual_sensors = true;
    assert_eq!(sample(&mut f, 3), Some(celsius(4550)));
}

#[test]
fn a_quadro_software_sensor_takes_a_speed_and_a_power_with_their_units() {
    use coldplate_ipc::quadro::{Feeds, Target};
    use coldplate_proto::quadro::SoftwareValue;
    let mut f = fixture();
    let sources = f.session.host_sensors.iter();
    let sources: Vec<_> = sources.map(|info| (info.id.clone(), info.unit)).collect();
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1099,
        profile: Some(1),
        demo: false,
    };
    let slots = (1..).zip(&sources);
    let set = Feeds {
        target: target.clone(),
        slots: slots.map(|(n, (id, _))| aquaero_feed(n, id)).collect(),
    };
    let nothing = Feeds {
        target: target.clone(),
        slots: Vec::new(),
    };
    let reply = f.session.handle(nothing.to(&set), None, f.start).reply;
    assert_eq!(reply, [Event::Done]);
    let measured = vec![Some(5303), Some(4000), Some(3300), Some(145_600)];
    f.session.sample(100, None, measured, None).unwrap();
    let values = f.session.quadro_values(&target).unwrap();
    assert_eq!(sources[2].1, Unit::Percent);
    assert_eq!(sources[3].1, Unit::Rpm);
    let value = |raw, code| Some(SoftwareValue { raw, code });
    let expected = [
        Some(celsius(5303)),
        Some(celsius(4000)),
        value(3300, 5),
        value(1456, 4),
    ];
    assert_eq!(values[..4], expected);
}

#[test]
fn a_quadro_software_sensor_takes_a_conductivity_and_no_volume() {
    use coldplate_ipc::quadro::{Feeds, Target};
    use coldplate_proto::highflow::Status;
    use coldplate_proto::quadro::SoftwareValue;
    let mut f = fixture();
    let serial = "00014-00000";
    let status = Status {
        conductivity_deci_microsiemens: Some(349),
        ..Default::default()
    };
    let volume = HostSensorInfo {
        id: "hwmon/leakshield/volume1".into(),
        name: "Volume".into(),
        unit: Unit::Number,
        folder: Vec::new(),
    };
    f.session
        .set_hardware(sensors::<Status>(serial).chain([volume]).collect());
    let find = |f: &Fixture, end: &str| {
        let mut all = f.session.host_sensors.iter();
        all.find(|info| info.id.ends_with(end)).unwrap().id.clone()
    };
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1099,
        profile: Some(1),
        demo: false,
    };
    let set = |slots| Feeds {
        target: target.clone(),
        slots,
    };
    let both = set(vec![
        aquaero_feed(1, &find(&f, "/conductivity")),
        aquaero_feed(2, &find(&f, "/volume1")),
    ]);
    let request = set(Vec::new()).to(&both);
    assert_eq!(
        f.session.handle(request, None, f.start).reply,
        [Event::Done]
    );
    let measured = values(Some(&status)).chain([Some(15_000)]).collect();
    f.session.sample(100, None, measured, None).unwrap();
    let conductivity = SoftwareValue { raw: 349, code: 8 };
    let sent = f.session.quadro_values(&target).unwrap();
    assert_eq!(sent[..2], [Some(conductivity), None]);
}

#[test]
fn a_wide_quadro_scale_has_its_own_list_and_leaves_with_a_new_source() {
    use coldplate_ipc::quadro::{Sources, Target, WideFeed};
    let mut f = fixture();
    let target = Target {
        serial: "00000-00004".into(),
        firmware: 1034,
        profile: Some(1),
        demo: false,
    };
    let feed = |sensor, scale, offset| WideFeed {
        sensor,
        source: "hwmon/cpu/temp1".into(),
        scale,
        offset,
    };
    let none = Sources::new(target.clone(), &[], &[]);
    let both = none.with(feed(1, 2.0, 0.0)).with(feed(2, -0.5, 60.125));
    let version = |f: &Fixture| {
        let bytes = std::fs::read(f.config_path.with_file_name("automation.json")).unwrap();
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["version"].clone()
    };
    assert_eq!(
        f.session.handle(none.to(&both), None, f.start).reply,
        [Event::Done]
    );
    assert_eq!(version(&f), 14);
    f.session.config = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(f.session.config.quadro_feeds[0].slots.len(), 1);
    assert_eq!(f.session.config.quadro_wide_feeds[0].slots.len(), 1);
    assert_eq!(
        f.session.config.quadro_sources(),
        std::slice::from_ref(&both)
    );
    let measured = vec![Some(3000), None, None, None];
    f.session.sample(100, None, measured, None).unwrap();
    let values = f.session.quadro_values(&target).unwrap();
    assert_eq!(values[..2], [Some(celsius(6000)), Some(celsius(4512))]);

    // An older window knows only the first list.
    let shown = f.session.config.quadro_feeds[0].clone();
    let more = shown.change(3, Some(aquaero_feed(3, "hwmon/cpu/temp1")));
    assert_eq!(f.session.handle(more, None, f.start).reply, [Event::Done]);
    assert_eq!(f.session.config.quadro_wide_feeds[0].slots.len(), 1);
    let shown = f.session.config.quadro_feeds[0].clone();
    let instead = shown.change(2, Some(aquaero_feed(2, "hwmon/cpu/temp1")));
    let reply = f.session.handle(instead, None, f.start).reply;
    assert_eq!(reply, [Event::Done]);
    assert!(f.session.config.quadro_wide_feeds.is_empty());
    assert_eq!(f.session.config.quadro_sources()[0].slots.len(), 3);
    assert_eq!(version(&f), 13, "older versions read all of it again");

    let stale = both.to(&none);
    let reply = f.session.handle(stale, None, f.start).reply;
    assert!(matches!(reply[..], [Event::Failed { .. }]));
}

fn celsius(raw: i16) -> coldplate_proto::quadro::SoftwareValue {
    coldplate_proto::quadro::SoftwareValue { raw, code: 3 }
}

fn aquaero_feed(sensor: u8, source: &str) -> coldplate_ipc::quadro::Feed {
    coldplate_ipc::quadro::Feed {
        sensor,
        source: source.into(),
        thousandths: 1000,
        offset_hundredths: 0,
    }
}

fn virtual_sensor(id: &str, unit: Unit, source: &str) -> VirtualSensor {
    VirtualSensor {
        id: id.into(),
        name: id.into(),
        active: true,
        unit,
        keep: false,
        graph: graph_of(vec![reading(2, source)]),
    }
}

#[test]
fn aquaero_values_follow_the_saved_unit_after_a_restart_and_leave_out_missing_ones() {
    use coldplate_ipc::aquaero::Feeds;
    let mut f = fixture();
    let mut set = Feeds {
        serial: "12345-00001".into(),
        slots: Vec::new(),
    };
    let difference = coldplate_ipc::quadro::Feed {
        offset_hundredths: -5500,
        ..aquaero_feed(6, "hwmon/cpu/temp1")
    };
    for slot in [difference, aquaero_feed(1, "hwmon/cpu/temp1")] {
        let add = set.change(slot.sensor, Some(slot.clone()));
        assert_eq!(
            f.session.handle(add.clone(), None, f.start).reply,
            [Event::Done]
        );
        assert!(matches!(
            f.session.handle(add, None, f.start).reply[..],
            [Event::Failed { .. }]
        ));
        set.slots.push(slot);
        set.slots.sort_by_key(|s| s.sensor);
    }
    f.session.config = Config::load_or_default(&f.config_path).unwrap();
    assert_eq!(f.session.config.aquaero_feeds, [set.clone()]);
    let sample = |session: &mut Session, cpu| {
        session
            .sample(100, None, vec![cpu, Some(4000), None, None], None)
            .unwrap();
        session.aquaero_values("12345-00001").copied()
    };
    let mut expected = coldplate_proto::aquaero::SoftwareValues::default();
    expected[0] = Some(5303);
    expected[5] = Some(-197);
    assert_eq!(sample(&mut f.session, Some(5303)), Some(expected));
    assert!(f.session.aquaero_values("12345-00002").is_none());
    assert_eq!(f.session.aquaero_feed_gap("12345-00001"), "");
    for lost in [None, Some(i64::MAX)] {
        assert_eq!(sample(&mut f.session, lost), Some(Default::default()));
        let gap = f.session.aquaero_feed_gap("12345-00001");
        assert!(gap.contains("sensors 1, 6."), "{gap}");
    }
    f.session.config.service.monitor.aquaero = false;
    assert_eq!(sample(&mut f.session, Some(5303)), None);
    f.session.config.service.monitor.aquaero = true;
    f.session.config.service.safe_mode = true;
    assert_eq!(sample(&mut f.session, Some(5303)), None);
    for sensor in [1, 6] {
        let off = set.change(sensor, None);
        assert_eq!(f.session.handle(off, None, f.start).reply, [Event::Done]);
        set.slots.retain(|s| s.sensor != sensor);
    }
    assert!(
        Config::load_or_default(&f.config_path)
            .unwrap()
            .aquaero_feeds
            .is_empty()
    );
}

#[test]
fn a_plain_number_reaches_the_aquaero_unchanged_and_a_loop_is_refused() {
    use coldplate_ipc::aquaero::Feeds;
    let mut f = fixture();
    let mut hardware = f.session.hardware.clone();
    hardware[1].id = "aquaero/soft1".into();
    f.session.set_hardware(hardware);
    handle(
        &mut f,
        Request::SetVirtualSensors {
            protocol: PROTOCOL,
            sensors: vec![
                virtual_sensor("setpoint", Unit::Number, "host/hwmon/cpu/temp1"),
                virtual_sensor("loop", Unit::Celsius, "host/aquaero/soft1"),
                virtual_sensor("again", Unit::Celsius, "host/virtual/loop"),
            ],
        },
    );
    let set = Feeds {
        serial: "12345-00001".into(),
        slots: Vec::new(),
    };
    for source in ["aquaero/soft1", "virtual/loop", "virtual/again"] {
        let refused = set.change(1, Some(aquaero_feed(1, source)));
        assert!(
            matches!(
                f.session.handle(refused, None, f.start).reply[..],
                [Event::Failed { .. }]
            ),
            "{source}"
        );
    }
    let add = set.change(6, Some(aquaero_feed(6, "virtual/setpoint")));
    assert_eq!(f.session.handle(add, None, f.start).reply, [Event::Done]);
    f.session
        .sample(1, None, vec![Some(1639), Some(4000), None, None], None)
        .unwrap();
    assert_eq!(
        f.session.aquaero_values("12345-00001").unwrap()[5],
        Some(1639)
    );
    handle(
        &mut f,
        Request::SetVirtualSensors {
            protocol: PROTOCOL,
            sensors: vec![
                virtual_sensor("loop", Unit::Celsius, "host/aquaero/soft1"),
                virtual_sensor("setpoint", Unit::Number, "host/virtual/loop"),
            ],
        },
    );
    f.session
        .sample(2, None, vec![Some(1639), Some(4000), None, None], None)
        .unwrap();
    assert_eq!(f.session.aquaero_values("12345-00001").unwrap()[5], None);
    let gap = f.session.aquaero_feed_gap("12345-00001");
    assert!(gap.contains("sensors 6."), "{gap}");
}

#[test]
fn a_value_that_home_assistant_can_switch_by_profile_stays_away_from_an_aquaero() {
    let mut f = super::assistant::remote_fixture();
    let sensors = vec![VirtualSensor {
        id: "by-profile".into(),
        name: "By profile".into(),
        active: true,
        unit: Unit::Number,
        keep: false,
        graph: graph_of(vec![reading(2, "host/coldplate/global-profile")]),
    }];
    handle(
        &mut f,
        Request::SetVirtualSensors {
            sensors,
            protocol: PROTOCOL,
        },
    );
    let set = coldplate_ipc::aquaero::Feeds {
        serial: "12345-00001".into(),
        slots: Vec::new(),
    };
    let feed = coldplate_ipc::quadro::Feed {
        sensor: 6,
        source: "virtual/by-profile".into(),
        thousandths: 1000,
        offset_hundredths: 0,
    };
    let choose = |f: &mut Fixture, profiles: &[u8]| {
        let account = f.session.config.accounts.home_assistant.get_mut("demo");
        account.unwrap().access.profiles = profiles.iter().copied().collect();
        handle(f, set.change(6, Some(feed.clone()))).reply
    };
    assert!(matches!(choose(&mut f, &[2])[..], [Event::Failed { .. }]));
    assert_eq!(choose(&mut f, &[]), [Event::Done]);
}

#[test]
fn a_marked_pump_changes_the_multiplier_and_offset_it_reads_only_with_the_confirmation_the_page_sends()
 {
    use super::asks::{ask, mark};

    let mut f = fixture();
    let pump = Fan::from_number(1).unwrap();
    f.port.settings.set_mode(pump, FanMode::Curve).unwrap();
    f.port.settings.set(Setting::Source(pump), 5).unwrap();
    connect_again(&mut f);
    sample_report(&mut f, 1, &status_report());
    f.session.config.software_sensors[0] = Some("hwmon/cpu/temp1".into());
    let kept = |f: &Fixture| {
        let scaling = f.session.config.software_scaling[0];
        (scaling.scale, scaling.offset)
    };
    let edit = |scale, offset| Ask::SoftwareScale {
        sensor: 1,
        scale,
        offset,
    };
    assert_eq!(ask(&mut f, edit(1.5, 0.0)).outcome.reply, [Event::Done]);
    assert_eq!(ask(&mut f, mark(1, true)).outcome.reply, [Event::Done]);
    assert_eq!(ask(&mut f, edit(1.5, 0.0)).outcome.reply, [Event::Done]);

    for (scale, offset) in [(0.5, 0.0), (0.5, -10.0)] {
        let before = kept(&f);
        let older = format!(
            r#"{{"type":"set-software-sensor-scale","sensor":1,"scale":{scale},"offset":{offset}}}"#
        );
        let refused = handle(&mut f, serde_json::from_str(&older).unwrap()).reply;
        assert!(matches!(&refused[..], [Event::Failed { .. }]));
        assert_eq!(kept(&f), before);
        let done = ask(&mut f, edit(scale, offset));
        assert_eq!(done.outcome.reply, [Event::Done]);
        assert_eq!(kept(&f), (scale, offset));
    }

    f.session.disconnected();
    let done = |f: &mut Fixture, asks| ask(f, asks).outcome.reply == [Event::Done];
    assert!(done(&mut f, edit(0.5, -10.0)) && !done(&mut f, edit(1.5, -10.0)));
    assert_eq!(kept(&f), (0.5, -10.0));
}

#[test]
fn another_source_starts_with_multiplier_1_and_offset_0_and_the_same_one_keeps_them() {
    let mut f = fixture();
    let first = f.session.host_sensors[0].id.clone();
    let mut other = f.session.host_sensors[0].clone();
    other.id = "hwmon/other/temp1".into();
    f.session.host_sensors.push(other.clone());
    let choose = |f: &mut Fixture, id: &str| {
        let request = Request::SetSoftwareSensor {
            sensor: 1,
            source: Some(id.into()),
            confirmed: true,
        };
        assert_eq!(handle(f, request).reply, [Event::Done]);
        let scaling = f.session.config.software_scaling[0];
        (scaling.scale, scaling.offset)
    };
    assert_eq!(choose(&mut f, &first), (1.0, 0.0));
    let edit = Request::SetSoftwareSensorScale {
        sensor: 1,
        scale: 1.5,
        offset: -3.25,
        confirmed: true,
    };
    assert_eq!(handle(&mut f, edit).reply, [Event::Done]);
    assert_eq!(choose(&mut f, &first), (1.5, -3.25));
    assert_eq!(choose(&mut f, &other.id), (1.0, 0.0));
}
