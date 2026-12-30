use super::*;

#[test]
fn a_virtual_sensor_on_a_source_set_to_no_value_sends_nothing_while_it_is_missing() {
    let celsius = |hundredths: i16| Some(SoftwareSensorValue::Temperature(Temperature(hundredths)));
    for (missing, gone) in [
        (Missing::Fallback, celsius(10_000)),
        (Missing::NoValue, None),
    ] {
        let mut f = fixture();
        let mut source = reading(2, "host/hwmon/cpu/temp1");
        if let Kind::Source {
            missing: mode,
            fallback_seconds,
            ..
        } = &mut source.kind
        {
            *mode = missing;
            *fallback_seconds = 2;
        }
        let sensor = VirtualSensor {
            id: "water".into(),
            name: "Water".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(vec![source]),
        };
        handle(
            &mut f,
            Request::SetVirtualSensors {
                protocol: PROTOCOL,
                sensors: vec![sensor],
            },
        );
        feed(&mut f, 1, "virtual/water");
        let send = |f: &mut Fixture, time: u64, cpu: Option<i64>| {
            f.session
                .sample(
                    time,
                    Some(&status_report()),
                    vec![cpu, None, None, None],
                    Some(&mut f.port),
                )
                .unwrap();
            f.port.sent.last().unwrap()[0]
        };
        assert_eq!(send(&mut f, 1, None), gone, "{missing:?}");
        assert_eq!(send(&mut f, 2, Some(4550)), celsius(4550), "{missing:?}");
        assert_eq!(send(&mut f, 3, None), celsius(4550), "{missing:?}");
        assert_eq!(send(&mut f, 4, None), gone, "{missing:?}");
    }

    let mut f = fixture();
    let mut source = reading(2, "host/hwmon/cpu/temp1");
    if let Kind::Source { missing, .. } = &mut source.kind {
        *missing = Missing::NoValue;
    }
    let mut rate = Block::new(
        3,
        Kind::Rate {
            rise: 1.0,
            fall: 1.0,
        },
        0.0,
        0.0,
    );
    rate.set_input(0, Input::From { from: 2 });
    let sensor = VirtualSensor {
        id: "water".into(),
        name: "Water".into(),
        active: true,
        unit: Unit::Celsius,
        keep: false,
        graph: graph_of(vec![rate, source]),
    };
    handle(
        &mut f,
        Request::SetVirtualSensors {
            protocol: PROTOCOL,
            sensors: vec![sensor],
        },
    );
    feed(&mut f, 1, "virtual/water");
    let mut send = |time: u64, cpu: Option<i64>| {
        f.session
            .sample(
                time,
                Some(&status_report()),
                vec![cpu, None, None, None],
                Some(&mut f.port),
            )
            .unwrap();
        f.port.sent.last().unwrap()[0]
    };
    assert_eq!(send(1, None), None);
    assert_eq!(
        send(2, Some(4000)),
        celsius(4000),
        "taken whole, not from 0"
    );
    assert_eq!(send(3, Some(4500)), celsius(4100));
}

#[test]
fn a_sensor_a_controller_follows_gets_no_value_while_fed_with_no_temperature() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    feed(&mut f, 2, "hwmon/board/fan1");
    feed(&mut f, 3, "cpu/load");
    let host = || vec![Some(4550), Some(4000), Some(1234), Some(90_000)];
    let send = |f: &mut Fixture| {
        f.session
            .sample(1, Some(&status_report()), host(), Some(&mut f.port))
            .unwrap();
        *f.port.sent.last().unwrap()
    };
    let celsius = Some(SoftwareSensorValue::Temperature(Temperature(4550)));
    let rpm = Some(SoftwareSensorValue::Rpm(900));
    let percent = Some(SoftwareSensorValue::Percent(1234));
    assert_eq!(send(&mut f)[..3], [celsius, rpm, percent]);

    f.session
        .handle(set("fan7.source", 6), Some(&mut f.port), f.start);
    assert_eq!(send(&mut f)[..3], [celsius, None, percent]);
}

#[test]
fn software_sensors_get_value_times_scale_plus_offset_as_measured() {
    let scaled = |hundredths: i64, unit: Unit, scale: f64, offset: f64| {
        software_sensor_value(hundredths, unit, SensorScaling { scale, offset }).unwrap()
    };
    let celsius = |raw: i16| SoftwareSensorValue::Temperature(Temperature(raw));
    assert_eq!(scaled(0, Unit::Celsius, 2.0, 25.5), celsius(2550));
    assert_eq!(scaled(0, Unit::Celsius, 1.0, 400.0), celsius(32766));
    assert_eq!(scaled(0, Unit::Celsius, 1.0, -400.0), celsius(-32766));
    assert_eq!(scaled(0, Unit::Celsius, 1.0, 1.235), celsius(123));
    assert_eq!(scaled(29, Unit::Celsius, 1.0, 0.0), celsius(29));
    assert_eq!(scaled(-4525, Unit::Celsius, 1.0, 0.0), celsius(-4525));
    assert_eq!(
        scaled(3538, Unit::Percent, 1.0, 0.0),
        SoftwareSensorValue::Percent(3538)
    );
    assert_eq!(
        scaled(1234, Unit::Watt, 1.0, 0.0),
        SoftwareSensorValue::Watts(12)
    );
    assert_eq!(
        scaled(2600, Unit::Number, 1.0, 0.0),
        SoftwareSensorValue::Number(26)
    );
    let flow = SoftwareSensorValue::Flow;
    assert_eq!(scaled(1234, Unit::LitrePerHour, 1.0, 0.0), flow(123));
    assert_eq!(scaled(1234, Unit::LitrePerMinute, 1.0, 0.0), flow(7404));
    assert_eq!(scaled(1234, Unit::GallonPerHour, 1.0, 0.0), flow(467));
    assert_eq!(scaled(1234, Unit::GallonPerMinute, 1.0, 0.0), flow(28027));
    assert_eq!(scaled(10_000, Unit::Fahrenheit, 1.0, 0.0), celsius(3777));
    assert_eq!(scaled(10_000, Unit::Fahrenheit, 1.0, 12.0), celsius(4444));
    assert_eq!(scaled(30_000, Unit::Kelvin, 1.0, 0.0), celsius(2685));
}

#[test]
fn a_software_sensor_scaled_into_no_number_sends_no_value() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    feed(&mut f, 2, "hwmon/board/fan1");
    feed(&mut f, 3, "cpu/load");
    f.session.config.software_scaling[0] = SensorScaling {
        scale: f64::NAN,
        offset: 0.0,
    };
    f.session.config.software_scaling[1] = SensorScaling {
        scale: 1.0,
        offset: f64::NAN,
    };
    f.session
        .sample(
            1,
            Some(&status_report()),
            vec![Some(0), Some(4000), Some(1234), Some(90_000)],
            Some(&mut f.port),
        )
        .unwrap();
    let percent = Some(SoftwareSensorValue::Percent(1234));
    assert_eq!(f.port.sent.last().unwrap()[..3], [None, None, percent]);
}

#[test]
fn a_kernel_flow_in_tenths_is_sent_as_flow_and_its_rpm_value_stays() {
    let dir = tempfile::tempdir().unwrap();
    let chip = dir.path().join("hwmon0");
    fs::create_dir_all(&chip).unwrap();
    for (file, text) in [
        ("name", "quadro\n"),
        ("fan5_input", "1500\n"),
        ("fan5_label", "Flow speed [dL/h]\n"),
        ("power1_input", "4294967235\n"),
    ] {
        fs::write(chip.join(file), text).unwrap();
    }
    let roots = crate::host::Roots {
        block: dir.path().join("block"),
        net: dir.path().join("net"),
        board: None,
    };
    let sensors = crate::host::discover_in(dir.path(), &roots);
    let sensor = |id: &str| sensors.iter().find(|sensor| sensor.id == id).unwrap();
    let sent = |id: &str| {
        let sensor = sensor(id);
        software_sensor_value(sensor.read().unwrap(), sensor.unit, SensorScaling::NONE).unwrap()
    };
    assert_eq!(sensor("hwmon/quadro/flow5").read().unwrap(), 15_000);
    assert_eq!(sent("hwmon/quadro/flow5"), SoftwareSensorValue::Flow(1500));
    assert!(
        sensor("hwmon/quadro/power1").read().is_err(),
        "an error number read as unsigned feeds nothing"
    );
}

#[test]
fn a_stalled_automatic_export_leaves_sensor_packets_and_the_sleep_save_running() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let (release, wait) = std::sync::mpsc::channel();
    f.session
        .automatic
        .stall(f.session.folders.exports.clone(), wait);
    let path = f._dir.path().join("panel.json");
    let export = ExportSet {
        path: path.display().to_string(),
        interval: 1,
        values: vec!["host/hwmon/cpu/temp1".into()],
        ..Default::default()
    };
    assert!(
        handle(
            &mut f,
            Request::SetExports {
                exports: vec![export],
                protocol: PROTOCOL,
            }
        )
        .reply
        .contains(&Event::Done)
    );
    assert!(
        handle(&mut f, set("fan8.power", 520))
            .reply
            .contains(&Event::Done)
    );
    for second in 1..=4 {
        let before = f.port.sent.len();
        sample_report(
            &mut f,
            second,
            &later(&status_report(), second as u32, None),
        );
        assert_eq!(f.port.sent.len(), before + 1);
        assert_eq!(
            f.port.sent[before][0],
            Some(SoftwareSensorValue::Temperature(Temperature(4000)))
        );
    }
    assert!(f.session.automatic.writing(&path));
    let before = f.port.log.len();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(&f.port.log[before..], ["save"]);
    assert!(!path.exists());
    drop(release);
    f.session.finish(Some(&mut f.port));
}

#[test]
fn two_active_exports_cannot_share_a_file() {
    let mut f = fixture();
    let path = f._dir.path().join("values.csv");
    let export = |id: &str, name: &str| ExportSet {
        id: id.into(),
        name: name.into(),
        path: path.display().to_string(),
        interval: 1,
        format: ExportFormat::Csv,
        values: vec![format!("octo/{id}")],
        ..Default::default()
    };
    let first = export("sensor1", "Panel");
    let second = export("sensor2", "Sheet");
    let ask = |f: &mut Fixture, exports: Vec<ExportSet>| {
        handle(
            f,
            Request::SetExports {
                exports,
                protocol: PROTOCOL,
            },
        )
        .reply
    };
    assert_eq!(ask(&mut f, vec![first.clone()]), [Event::Done]);
    let reply = ask(&mut f, vec![first.clone(), second.clone()]);
    assert!(
        matches!(&reply[..], [Event::Failed { message }] if message.contains("Panel") && message.contains("Sheet"))
    );
    let off = ExportSet {
        active: false,
        ..second.clone()
    };
    assert_eq!(ask(&mut f, vec![first.clone(), off]), [Event::Done]);

    f.session.config.exports = vec![first.clone(), second.clone()];
    let renamed = ExportSet {
        name: "Table".into(),
        ..second.clone()
    };
    assert_eq!(ask(&mut f, vec![first.clone(), renamed]), [Event::Done]);
    for second in 1..=3 {
        sample_report(
            &mut f,
            second,
            &later(&status_report(), second as u32, None),
        );
    }
    assert_eq!(
        f.session
            .automatic
            .problems()
            .into_keys()
            .collect::<Vec<_>>(),
        ["sensor1"]
    );
    let elsewhere = ExportSet {
        path: f._dir.path().join("other.csv").display().to_string(),
        ..first
    };
    assert_eq!(ask(&mut f, vec![elsewhere, second]), [Event::Done]);
    sample_report(&mut f, 4, &later(&status_report(), 4, None));
    f.session.finish(Some(&mut f.port));
    assert!(f.session.automatic.problems().is_empty());
    let rows = |name: &str| {
        let text = std::fs::read_to_string(f._dir.path().join(name)).unwrap();
        text.lines().count() - 1
    };
    assert_eq!((rows("values.csv"), rows("other.csv")), (4, 1));
    let files = std::fs::read_dir(f._dir.path()).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    assert_eq!(names.filter(|name| name.contains(".csv")).count(), 2);
}

/// A CSV export of an OCTO sensor and a sensor of the computer, one row a second.
pub(super) fn csv_of_two_devices(f: &mut Fixture) -> PathBuf {
    let path = f._dir.path().join("values.csv");
    f.session.config.exports = vec![ExportSet {
        path: path.display().to_string(),
        interval: 1,
        format: ExportFormat::Csv,
        values: vec!["octo/sensor1".into(), "host/cpu/load".into()],
        ..Default::default()
    }];
    path
}

pub(super) fn export_seconds(f: &mut Fixture, seconds: std::ops::RangeInclusive<u64>) {
    for second in seconds {
        if f.session.device.is_some() {
            let report = later(&status_report(), second as u32, None);
            sample_report(f, second, &report);
        } else {
            f.session
                .sample(second, None, vec![Some(4000); 4], None)
                .unwrap();
        }
        while f.session.automatic.busy() {
            f.session.automatic.completed(&f.session.events);
            std::thread::yield_now();
        }
    }
}

pub(super) fn csv_files(f: &Fixture) -> usize {
    let files = std::fs::read_dir(f._dir.path()).unwrap();
    let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
    names.filter(|name| name.contains(".csv")).count()
}

#[test]
fn a_csv_export_goes_on_with_its_file_while_a_device_is_missing() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    export_seconds(&mut f, 1..=2);
    let before = std::fs::read_to_string(&path).unwrap();
    f.session.disconnected();
    f.session.automatic = Default::default();
    export_seconds(&mut f, 3..=30);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(&before));
    assert_eq!(text.lines().count(), 1 + 30);
    assert!(text.ends_with("\n30,,40\n"), "{text}");
    connect_again(&mut f);
    export_seconds(&mut f, 31..=32);
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 33);
    assert_eq!(csv_files(&f), 1);

    // Another sensor, a new name or a new unit still begins a file.
    f.session.config.exports[0].values[1] = "host/hwmon/cpu/temp1".into();
    export_seconds(&mut f, 33..=33);
    assert_eq!(csv_files(&f), 2);
    f.session.host_sensors[0].name = "Water block".into();
    export_seconds(&mut f, 34..=34);
    assert_eq!(csv_files(&f), 3);
    f.session.host_sensors[0].unit = Unit::Percent;
    export_seconds(&mut f, 35..=35);
    assert_eq!(csv_files(&f), 4);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("Water block (%)"), "{text}");
}

#[test]
fn a_new_csv_export_waits_ten_seconds_for_a_missing_device() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    f.session.disconnected();
    export_seconds(&mut f, 1..=10);
    assert!(!path.exists());
    export_seconds(&mut f, 11..=12);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, "time,octo/sensor1,CPU load (%)\n11,,40\n12,,40\n");
    connect_again(&mut f);
    export_seconds(&mut f, 13..=13);
    // The IDs stay in the first file. The real names begin another, once.
    assert_eq!(csv_files(&f), 2);
    let kept = f._dir.path().join("values.csv.until-13");
    assert_eq!(std::fs::read_to_string(kept).unwrap(), text);
    f.session.disconnected();
    f.session.automatic = Default::default();
    export_seconds(&mut f, 14..=15);
    assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 4);
    assert_eq!(csv_files(&f), 2);

    std::fs::remove_file(&path).unwrap();
    f.session.disconnected();
    f.session.automatic = Default::default();
    export_seconds(&mut f, 16..=17);
    connect_again(&mut f);
    // Also with a long interval the first row comes as soon as the device is there.
    f.session.config.exports[0].interval = 60;
    export_seconds(&mut f, 18..=19);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(text.lines().nth(1).unwrap().starts_with("18,"));
}

#[test]
fn a_sensor_that_came_late_never_mixes_two_units_in_one_csv_column() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    f.session.config.exports[0].values = vec!["host/hwmon/cpu/temp1".into()];
    let all = f.session.host_sensors.clone();
    f.session.host_sensors[0].id = "gone".into();
    export_seconds(&mut f, 1..=11);
    let read = || std::fs::read_to_string(&path).unwrap();
    assert_eq!(read(), "time,host/hwmon/cpu/temp1\n11,\n");
    f.session.host_sensors = all;
    export_seconds(&mut f, 12..=12);
    assert!(read().contains("°C)") && read().ends_with("\n12,40\n"));
    // The unit changes while the service is off.
    f.session.automatic = Default::default();
    f.session.host_sensors[0].unit = Unit::Percent;
    export_seconds(&mut f, 13..=13);
    assert!(read().contains("(%)") && !read().contains("°C"));
    assert_eq!(read().lines().count(), 2);
    assert_eq!(csv_files(&f), 3);
}

#[test]
fn the_first_json_or_xml_waits_ten_seconds_at_most_for_a_missing_device() {
    for format in [ExportFormat::Json, ExportFormat::Xml] {
        let mut f = fixture();
        let path = csv_of_two_devices(&mut f);
        f.session.config.exports[0].format = format;
        f.session.config.exports[0].interval = 60;
        std::fs::write(&path, "older").unwrap();
        let read = || std::fs::read_to_string(&path).unwrap();
        let celsius = |f: &mut Fixture, second: u32| {
            let mut report = later(&status_report(), second, None);
            report[0x3D..0x3F].copy_from_slice(&3500i16.to_be_bytes());
            sample_report(f, u64::from(second), &report);
            while f.session.automatic.busy() {
                f.session.automatic.completed(&f.session.events);
                std::thread::yield_now();
            }
        };
        f.session.disconnected();
        export_seconds(&mut f, 1..=3);
        assert_eq!(read(), "older");
        connect_again(&mut f);
        celsius(&mut f, 4);
        assert!(read().contains("35") && read().contains("40"), "{}", read());

        // One that stays away holds the others up only once.
        f.session.disconnected();
        f.session.automatic = Default::default();
        std::fs::write(&path, "older").unwrap();
        export_seconds(&mut f, 5..=14);
        assert_eq!(read(), "older");
        export_seconds(&mut f, 15..=15);
        assert!(read().contains("octo/sensor1") && read().contains("40"));
        assert_eq!(csv_files(&f), 1);
    }
}

#[test]
fn a_sensor_lost_after_the_first_json_does_not_hold_the_next_up() {
    for format in [ExportFormat::Json, ExportFormat::Xml] {
        let mut f = fixture();
        let path = csv_of_two_devices(&mut f);
        f.session.config.exports[0].format = format;
        f.session.config.exports[0].values =
            vec!["host/hwmon/cpu/temp1".into(), "host/cpu/load".into()];
        let read = || std::fs::read_to_string(&path).unwrap();
        export_seconds(&mut f, 1001..=1002);
        assert!(read().contains("1002"));
        f.session.host_sensors[0].id = "gone".into();
        export_seconds(&mut f, 1003..=1003);
        assert!(read().contains("1003"), "{}", read());
    }
}

#[test]
fn csv_rows_are_kept_when_the_export_becomes_json_or_xml() {
    for (format, values) in [
        (ExportFormat::Json, vec!["host/cpu/load".into()]),
        (ExportFormat::Json, vec![]),
        (ExportFormat::Xml, vec![]),
    ] {
        let mut f = fixture();
        let path = csv_of_two_devices(&mut f);
        f.session.config.exports[0].values = values;
        export_seconds(&mut f, 1..=2);
        let rows = std::fs::read_to_string(&path).unwrap();
        assert_eq!(rows.lines().count(), 3);
        f.session.automatic = Default::default();
        f.session.config.exports[0].format = format;
        export_seconds(&mut f, 3..=4);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .starts_with(['{', '<'])
        );
        let kept = f._dir.path().join("values.csv.until-3");
        assert_eq!(std::fs::read_to_string(kept).unwrap(), rows);
        assert_eq!(csv_files(&f), 2);
    }
}

#[test]
fn a_changed_choice_is_written_at_once_and_replaces_no_older_csv() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    f.session.config.exports[0].values = vec!["host/cpu/load".into()];
    export_seconds(&mut f, 1..=1);
    let older = f._dir.path().join("values.csv.until-2");
    std::fs::write(&older, "older").unwrap();
    super::layouts::edit(&mut f, |export| export.values.push("host/gone".into()));
    export_seconds(&mut f, 2..=3);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, "time,CPU load (%),host/gone\n2,40,\n3,40,\n");
    assert_eq!(std::fs::read_to_string(older).unwrap(), "older");
    assert!(f._dir.path().join("values.csv.until-2-2").exists());
}

#[test]
fn a_held_software_sensor_value_goes_only_under_its_own_unit() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    f.session.config.exports[0].values = vec!["octo/soft1".into()];
    f.session.config.software_sensors[0] = Some("hwmon/gone".into());
    let read = || std::fs::read_to_string(&path).unwrap();
    let mut second = 0;
    let mut held = |f: &mut Fixture, value: i16, code: u8| {
        second += 1;
        let mut report = later(&status_report(), second, None);
        report[0x45..0x47].copy_from_slice(&value.to_be_bytes());
        report[0x65] = code;
        sample_report(f, u64::from(second), &report);
        while f.session.automatic.busy() {
            f.session.automatic.completed(&f.session.events);
            std::thread::yield_now();
        }
    };
    let name = SoftwareSensor::from_number(1).unwrap();
    let names = &f.session.device.as_ref().unwrap().names;
    let name = names.get(NameSlot::SoftwareSensor(name));

    std::fs::write(&path, format!("time,{name} (%)\n0,25\n")).unwrap();
    held(&mut f, 3500, 3);
    held(&mut f, 7500, 5);
    assert_eq!(read(), format!("time,{name} (%)\n0,25\n1,\n2,75\n"));
    assert_eq!(csv_files(&f), 1);

    std::fs::write(&path, "time,Pump (%)\n0,25\n").unwrap();
    held(&mut f, 3500, 3);
    held(&mut f, 7500, 5);
    assert_eq!(read(), format!("time,{name} (°C)\n3,35\n4,\n"));
    assert_eq!(csv_files(&f), 2);
}

#[test]
fn a_csv_heading_with_equal_names_stays_the_same_whichever_device_is_missing() {
    let mut f = fixture();
    let path = csv_of_two_devices(&mut f);
    f.session.host_sensors[0].name = "Water, \"left\"".into();
    f.session.host_sensors[1].name = "Water, \"left\"".into();
    f.session.config.exports[0].values = vec![
        "host/hwmon/cpu/temp1".into(),
        "host/nvidia/gpu0/temperature".into(),
    ];
    export_seconds(&mut f, 1..=1);
    let all = f.session.host_sensors.clone();
    for (second, missing) in [(2, 0), (3, 1)] {
        f.session.host_sensors[missing].id = "gone".into();
        export_seconds(&mut f, second..=second);
        f.session.host_sensors = all.clone();
    }
    export_seconds(&mut f, 4..=4);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.lines().count(), 5, "{text}");
    assert!(text.contains(" #2"), "{text}");
    assert_eq!(csv_files(&f), 1);
}

#[test]
fn an_export_writes_no_file_before_it_has_a_type() {
    let mut f = fixture();
    let path = f._dir.path().join("values.json");
    let export = |id: &str| ExportSet {
        id: id.into(),
        path: path.display().to_string(),
        interval: 1,
        ..Default::default()
    };
    for (second, id, written) in [(1, "untyped", false), (2, "export", true)] {
        let exports = vec![export(id)];
        let reply = handle(
            &mut f,
            Request::SetExports {
                exports,
                protocol: PROTOCOL,
            },
        )
        .reply;
        assert_eq!(reply, [Event::Done]);
        sample_report(
            &mut f,
            second,
            &later(&status_report(), second as u32, None),
        );
        f.session.finish(Some(&mut f.port));
        assert_eq!(path.exists(), written);
    }
}

#[test]
fn stalled_log_writes_leave_the_sensor_packets_and_sleep_save_running() {
    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let (release, wait) = std::sync::mpsc::channel();
    f.session.logs.stall(wait);
    let log = LogSet {
        interval: 1,
        values: vec!["host/hwmon/cpu/temp1".into()],
        ..Default::default()
    };
    assert!(
        handle(&mut f, Request::SetLogs { logs: vec![log] })
            .reply
            .is_empty()
    );
    assert!(
        handle(&mut f, set("fan8.power", 520))
            .reply
            .contains(&Event::Done)
    );
    for second in 1..=260 {
        let before = f.port.sent.len();
        sample_report(
            &mut f,
            second,
            &later(&status_report(), second as u32, None),
        );
        assert_eq!(f.port.sent.len(), before + 1);
        assert_eq!(
            f.port.sent[before][0],
            Some(SoftwareSensorValue::Temperature(Temperature(4000)))
        );
    }
    assert!(f.session.changing_log(0));
    let before = f.port.log.len();
    f.session.going_to_sleep(Some(&mut f.port)).unwrap();
    assert_eq!(&f.port.log[before..], ["save"]);
    drop(release);
    f.session.finish(Some(&mut f.port));
    assert!(
        f.session
            .storage_updates()
            .iter()
            .any(|(_, outcome)| outcome.reply.contains(&Event::Done))
    );
}

#[test]
fn queued_edits_leave_time_for_software_sensor_packets_and_the_sleep_save() {
    use crate::server::{self, Command};
    use crate::sleep::Sleep;

    let mut f = fixture();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    f.port.log.clear();
    let (sender, inbox) = server::channel();
    const EDITS: i32 = 10;
    for edit in 1..=EDITS {
        assert!(sender.send(Command::Request {
            client: 1,
            queued: f.start,
            request: set("fan8.power", 500 + edit),
        }));
    }

    let mut now = f.start;
    let mut last = now;
    let mut due = now;
    let mut longest = Duration::ZERO;
    let mut edits = 0;
    while edits < EDITS {
        if now >= due {
            let seconds = (due - f.start).as_secs();
            let report = later(&status_report(), seconds as u32, None);
            let before = f.port.sent.len();
            sample_report(&mut f, seconds + 1, &report);
            assert_eq!(f.port.sent.len(), before + 1);
            assert_eq!(
                f.port.sent[before][0],
                Some(SoftwareSensorValue::Temperature(Temperature(4000)))
            );
            longest = longest.max(now - last);
            last = now;
            due += Duration::from_secs(1);
        }
        inbox.batch(now, last, |command| {
            let Command::Request {
                client,
                request,
                queued,
            } = command
            else {
                panic!()
            };
            let outcome =
                f.session
                    .handle_from(client, request, Some(&mut f.port), Some(queued), now);
            assert!(outcome.reply.contains(&Event::Done));
            edits += 1;
            assert_eq!(fan8_power(&f.port), 500 + edits);
            now += Duration::from_millis(400);
            Some(now)
        });
        assert!(now - last <= Duration::from_secs(2));
        now += Duration::from_millis(20);
    }
    assert!(f.port.sent.len() >= 4);
    assert!(longest <= Duration::from_secs(2));

    assert!(sender.send(Command::Request {
        client: 1,
        queued: now,
        request: set("fan8.power", 600)
    }));
    assert!(sender.send(Command::Sleep(Sleep::Going(None))));
    inbox.batch(now, last, |command| {
        assert!(matches!(command, Command::Sleep(Sleep::Going(_))));
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        Some(now)
    });
    assert_eq!(fan8_power(&f.port), 500 + EDITS);
    assert_eq!(f.port.log.last().unwrap(), "save");
    let (reply, _) = std::sync::mpsc::sync_channel(1);
    assert!(sender.send(Command::Quit {
        client: 1,
        sender: reply,
        submitted: 1
    }));
    inbox.batch(now, last, |command| {
        assert!(matches!(command, Command::Quit { .. }));
        f.session.finish(Some(&mut f.port));
        Some(now)
    });
    assert_eq!(fan8_power(&f.port), 500 + EDITS);
    assert_eq!(
        f.port.log.iter().filter(|&entry| entry == "save").count(),
        1
    );
}

#[test]
fn switching_off_inputs_or_virtual_sensors_clears_only_their_software_sensor_slots() {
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
    let level = InputValue {
        id: "level".into(),
        name: "Level".into(),
        active: true,
        unit: Unit::Percent,
        decimals: 0,
        minimum: 0.0,
        maximum: 100.0,
        startup: 40.0,
        restore: true,
        controls: vec![InputControl::slider()],
        icon: String::new(),
    };
    handle(
        &mut f,
        Request::SetInputs {
            protocol: PROTOCOL,
            inputs: vec![level],
        },
    );
    feed(&mut f, 1, "virtual/water");
    feed(&mut f, 2, "input/level");
    let send = |f: &mut Fixture, time| {
        f.session
            .sample(
                time,
                Some(&status_report()),
                vec![Some(4550), None, None, None],
                Some(&mut f.port),
            )
            .unwrap();
        let packet = f.port.sent.last().unwrap();
        [packet[0], packet[1]]
    };
    let celsius = Some(SoftwareSensorValue::Temperature(Temperature(4550)));
    let percent = Some(SoftwareSensorValue::Percent(4000));
    assert_eq!(send(&mut f, 1), [celsius, percent]);
    f.session.config.service.modules.virtual_sensors = false;
    assert_eq!(send(&mut f, 2), [None, percent]);
    f.session.config.service.modules.virtual_sensors = true;
    f.session.config.service.modules.inputs = false;
    assert_eq!(send(&mut f, 3), [celsius, None]);
    f.session.config.service.modules.inputs = true;
    assert_eq!(send(&mut f, 4), [celsius, percent]);
}

#[test]
fn a_failed_packet_stops_the_sample_and_leaves_the_start_profile_for_the_next_one() {
    let mut f = fixture();
    f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let settings = FanOverride {
        input_offset: 1.5,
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
    f.port.writes.clear();
    let sample = |f: &mut Fixture, time| {
        f.session.sample(
            time,
            Some(&status_report()),
            vec![Some(4000); 4],
            Some(&mut f.port),
        )
    };
    f.port.fail_software_sensors = true;
    assert!(sample(&mut f, 1).is_err());
    assert!(f.port.writes.is_empty());
    f.port.fail_software_sensors = false;
    f.port.fail_overrides = true;
    assert!(sample(&mut f, 2).is_err());
    let order = ["software sensors", "overrides", "settings"];
    assert_eq!(written(&f.port, &order), ["software sensors"]);
    f.port.fail_overrides = false;
    f.port.writes.clear();
    sample(&mut f, 3).unwrap();
    assert_eq!(written(&f.port, &order), order);
    assert_eq!(f.port.overrides.last().unwrap()[7].input_offset, 150);
}

#[test]
fn the_status_watch_writes_before_the_software_sensor_packet_of_its_sample() {
    let mut f = fan8_alarm_raised_earlier();
    feed(&mut f, 1, "hwmon/cpu/temp1");
    let start = f.start;
    forget_fan8(&mut f, false, start);
    f.port.writes.clear();
    sample_report(&mut f, 2, &status_with_alarms(0, 0));
    assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    assert_eq!(
        written(&f.port, &["settings", "software sensors"]),
        ["settings", "software sensors"]
    );
}

#[test]
fn an_input_told_to_keep_its_value_after_it_was_set_has_it_after_a_restart() {
    let mut f = fixture();
    let set = |f: &mut Fixture, input: InputValue| {
        let reply = handle(
            f,
            Request::SetInputs {
                protocol: PROTOCOL,
                inputs: vec![input],
            },
        );
        assert_eq!(reply.reply, [Event::Done]);
    };
    let after_a_restart = |f: &mut Fixture| {
        f.session.finish(Some(&mut f.port));
        f.session.config = Config::load_or_default(&f.config_path).unwrap();
        let state = State::load(Some(f.session.folders.state.clone()));
        Session::starting_inputs(&f.session.config.play.inputs, &state)
    };
    set(&mut f, boost());
    link_fan1_to_boost(&mut f);
    let moved = Request::SetInput {
        id: "boost".into(),
        value: 70.0,
    };
    assert_eq!(handle(&mut f, moved).reply, [Event::Done]);
    let mut kept = boost();
    kept.restore = true;
    set(&mut f, kept);
    assert_eq!(f.session.input_values, [70.0]);
    assert_eq!(after_a_restart(&mut f), [70.0]);

    for on in [false, true] {
        let mut service = f.session.config.service.clone();
        service.modules.inputs = on;
        assert_eq!(
            handle(&mut f, Request::SetService { settings: service })
                .reply
                .last(),
            Some(&Event::Done)
        );
    }
    assert_eq!(f.session.input_values, [70.0]);

    set(&mut f, boost());
    assert_eq!(f.session.input_values, [70.0]);
    assert_eq!(after_a_restart(&mut f), [10.0]);
    let state = State::load(Some(f.session.folders.state.clone()));
    assert!(!state.stored.inputs.contains_key("boost"));
}

#[test]
fn a_new_input_does_not_wake_up_with_the_value_of_a_deleted_one() {
    let mut f = fixture();
    let mut set = |request| assert_eq!(handle(&mut f, request).reply.last(), Some(&Event::Done));
    let mut kept = boost();
    kept.restore = true;
    let inputs = vec![kept];
    set(Request::SetInputs {
        protocol: PROTOCOL,
        inputs: inputs.clone(),
    });
    set(Request::SetInput {
        id: "boost".into(),
        value: 80.0,
    });
    set(Request::SetInputs {
        protocol: PROTOCOL,
        inputs: vec![],
    });
    set(Request::SetInputs {
        protocol: PROTOCOL,
        inputs,
    });
    assert_eq!(f.session.input_values, [10.0]);
    f.session.finish(Some(&mut f.port));
    let state = State::load(Some(f.session.folders.state.clone()));
    let inputs = &f.session.config.play.inputs;
    assert_eq!(Session::starting_inputs(inputs, &state), [10.0]);
}

#[test]
fn a_new_virtual_sensor_does_not_start_with_the_memory_of_a_deleted_one() {
    let mut f = fixture();
    let mut store = Block::new(3, Kind::Storage, 0.0, 0.0);
    store.set_input(0, Input::From { from: 2 });
    store.set_input(1, Input::From { from: 4 });
    let mut above = Block::new(4, Kind::Greater, 0.0, 0.0);
    above.set_input(0, Input::From { from: 2 });
    above.set_input(1, Input::From { from: 3 });
    let mut graph = Graph::empty();
    graph
        .blocks
        .extend([reading(2, "host/hwmon/cpu/temp1"), store, above]);
    graph.blocks[0].set_input(0, Input::From { from: 3 });
    let sensor = |id: &str| VirtualSensor {
        id: id.into(),
        name: "Highest".into(),
        active: true,
        unit: Unit::Celsius,
        keep: true,
        graph: graph.clone(),
    };
    let set = |f: &mut Fixture, ids: &[&str]| {
        let sensors = ids.iter().map(|id| sensor(id)).collect();
        let reply = handle(
            f,
            Request::SetVirtualSensors {
                sensors,
                protocol: PROTOCOL,
            },
        )
        .reply;
        assert_eq!(reply.last(), Some(&Event::Done));
    };
    let at = |f: &mut Fixture, time, cpu| {
        f.session
            .sample(
                time,
                Some(&status_report()),
                vec![Some(cpu), None, None, None],
                Some(&mut f.port),
            )
            .unwrap();
    };
    set(&mut f, &["sensor", "other"]);
    at(&mut f, 1, 9000);
    at(&mut f, 2, 9000);
    at(&mut f, 3, 3000);
    assert_eq!(f.session.virtual_last, [Some(9000), Some(9000)]);
    set(&mut f, &["other"]);
    set(&mut f, &["other", "sensor"]);
    f.session.finish(Some(&mut f.port));
    let state = State::load(Some(f.session.folders.state.clone()));
    let kept: Vec<_> = state.stored.kept.keys().map(String::as_str).collect();
    assert_eq!(kept, ["other"]);
    for time in 4..=6 {
        at(&mut f, time, 3000);
    }
    assert_eq!(f.session.virtual_last, [Some(9000), Some(3000)]);
}

#[test]
fn an_accepted_input_value_is_the_one_its_next_sample_brings() {
    use coldplate_ipc::{play::from_fine, values::Source};

    let mut f = fixture();
    let mut fine = boost();
    fine.decimals = 2;
    let mut finest = boost();
    finest.decimals = 5;
    let mut off = boost();
    off.active = false;
    for (input, asked, expected) in [
        (boost(), 70.4, Some(70.0)),
        (boost(), 130.0, Some(100.0)),
        (boost(), -5.0, Some(0.0)),
        (fine, 33.337, Some(33.34)),
        (finest, 33.333_337, Some(33.333_34)),
        (off, 70.0, None),
    ] {
        let inputs = vec![input];
        let set = Request::SetInputs {
            protocol: PROTOCOL,
            inputs: inputs.clone(),
        };
        assert_eq!(handle(&mut f, set).reply.last(), Some(&Event::Done));
        let set = Request::SetInput {
            id: "boost".into(),
            value: asked,
        };
        let answer = handle(&mut f, set);
        assert_eq!(answer.reply, [Event::Done]);
        assert!(answer.broadcast.is_empty());
        let mut accepted = crate::inputs::Accepted::default();
        accepted.set(&inputs, "boost", asked);
        let events = f
            .session
            .sample(1, Some(&status_report()), vec![None; 4], Some(&mut f.port))
            .unwrap();
        let Some(Event::Sample(sample)) = events.first() else {
            panic!("no sample");
        };
        let sampled = Source::parse("host/input/boost", &f.session.host_sensors, &[])
            .unwrap()
            .read(None, &sample.host);
        let fine = sample.fine.get("boost").copied().map(from_fine);
        let sampled = fine.or(sampled);
        assert_eq!(sampled, expected, "{asked}");
        assert_eq!(accepted.get("host/input/boost"), sampled, "{asked}");
    }
}

#[test]
fn an_input_value_compares_as_typed_and_one_sample_holds_one_value_of_it() {
    use coldplate_ipc::play::finely;

    let mut f = fixture();
    let mut same = Block::new(2, Kind::Equal, 0.0, 0.0);
    same.set_input(0, Input::From { from: 3 });
    same.set_input(1, Input::From { from: 4 });
    let typed = Block::new(4, Kind::Constant { value: 0.3 }, 0.0, 0.0);
    let sensor = VirtualSensor {
        id: "same".into(),
        name: "Same".into(),
        active: true,
        unit: Unit::Number,
        keep: false,
        graph: graph_of(vec![same, reading(3, "host/input/boost"), typed]),
    };
    let sensors = vec![sensor];
    handle(
        &mut f,
        Request::SetVirtualSensors {
            sensors,
            protocol: PROTOCOL,
        },
    );
    for (time, decimals) in [(1, 1), (2, 2), (3, 5)] {
        let mut input = boost();
        input.decimals = decimals;
        assert_eq!(input.fitted(0.3), 0.3);
        let inputs = vec![input];
        handle(
            &mut f,
            Request::SetInputs {
                protocol: PROTOCOL,
                inputs,
            },
        );
        let set = Request::SetInput {
            id: "boost".into(),
            value: 0.3,
        };
        assert_eq!(handle(&mut f, set).reply, [Event::Done]);
        sample_report(&mut f, time, &status_report());
        let place = |f: &Fixture, id: &str| {
            let sensors = &f.session.host_sensors;
            sensors.iter().position(|sensor| sensor.id == id).unwrap()
        };
        let same = place(&f, "virtual/same");
        assert_eq!(f.session.reading.1[same], Some(100), "{decimals}");
    }

    let on = Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0);
    let action = OutputAction {
        action: Action::SetInput {
            input: "boost".into(),
            value: 7.123_45,
            control: String::new(),
        },
        ..shutting_down("Sets", graph_of(vec![on]))
    };
    let actions = vec![action];
    assert_eq!(
        handle(
            &mut f,
            Request::SetActions {
                actions,
                protocol: PROTOCOL
            }
        )
        .reply,
        [Event::Done]
    );
    let mut seen = Vec::new();
    for time in 4..60 {
        let events = sample_report(&mut f, time, &status_report());
        let Some(Event::Sample(sample)) = events.first() else {
            panic!("no sample");
        };
        let input = |sensor: &HostSensorInfo| sensor.id == "input/boost";
        let place = f.session.host_sensors.iter().position(input).unwrap();
        let fine = sample.fine["boost"];
        assert_eq!(sample.host[place], Some((fine + 500) / 1000), "{time}");
        if seen.last() != Some(&fine) {
            seen.push(fine);
        }
    }
    assert_eq!(seen, [finely(0.3), finely(7.123_45)]);
}

#[test]
fn a_log_file_keeps_five_decimals() {
    let f = fixture();
    let folder = f.config_path.parent().unwrap().join("five-decimals");
    let mut log = crate::datalog::DataLog::new(folder);
    let columns = ["host/input/boost".to_string(), "octo/flow".to_string()];
    log.record(1, 1, &columns, &[Some(25.123_45), Some(0.1)])
        .unwrap();
    let mut read = Vec::new();
    for column in &columns {
        log.readings(column, 0, 9, |time, value| {
            read.push((time, value));
            Ok(())
        })
        .unwrap();
    }
    assert_eq!(read, [(1, 25.123_45), (1, 0.1)]);
}

#[test]
fn a_refused_input_value_changes_nothing_and_the_last_client_to_set_one_wins() {
    let mut f = fixture();
    let set = Request::SetInputs {
        protocol: PROTOCOL,
        inputs: vec![boost()],
    };
    assert_eq!(handle(&mut f, set).reply.last(), Some(&Event::Done));
    let ask = |f: &mut Fixture, client: u64, id: &str, value: f64| {
        let request = Request::SetInput {
            id: id.into(),
            value,
        };
        let start = f.start;
        f.session
            .handle_queued(client, request, &mut None::<FakePort>, start, start)
            .reply
    };
    let sampled = |f: &mut Fixture, time: u64| {
        let events = f
            .session
            .sample(
                time,
                Some(&status_report()),
                vec![None; 4],
                Some(&mut f.port),
            )
            .unwrap();
        let Some(Event::Sample(sample)) = events.first() else {
            panic!("no sample");
        };
        sample.host.clone()
    };
    let at = f
        .session
        .host_sensors
        .iter()
        .position(|sensor| sensor.id == "input/boost")
        .unwrap();
    assert_eq!(ask(&mut f, 1, "boost", 70.0), [Event::Done]);
    for (id, value) in [("removed", 20.0), ("boost", f64::NAN)] {
        let reply = ask(&mut f, 1, id, value);
        assert!(matches!(reply.as_slice(), [Event::Failed { .. }]), "{id}");
    }
    assert_eq!(sampled(&mut f, 1)[at], Some(7000));
    assert_eq!(ask(&mut f, 1, "boost", 40.0), [Event::Done]);
    assert_eq!(ask(&mut f, 2, "boost", 30.0), [Event::Done]);
    assert_eq!(sampled(&mut f, 2)[at], Some(3000));
    f.session.config.service.modules.inputs = false;
    let reply = ask(&mut f, 1, "boost", 90.0);
    assert!(matches!(reply.as_slice(), [Event::Failed { .. }]));
    f.session.config.service.modules.inputs = true;
    assert_eq!(sampled(&mut f, 3)[at], Some(3000));
}

fn soft1_holds(raw: i16, unit: u8) -> Vec<u8> {
    let mut report = status_report();
    report[0x45..0x47].copy_from_slice(&raw.to_be_bytes());
    report[0x65] = unit;
    report
}

#[test]
fn a_held_reading_never_reaches_a_controller_with_the_unit_of_the_next_source() {
    let mut f = fixture();
    let mut source = reading(2, "octo/soft1");
    if let Kind::Source {
        missing,
        fallback_seconds,
        ..
    } = &mut source.kind
    {
        *missing = Missing::NoValue;
        *fallback_seconds = 2;
    }
    let copy = VirtualSensor {
        id: "copy".into(),
        name: "Copy".into(),
        active: true,
        unit: Unit::Celsius,
        keep: false,
        graph: graph_of(vec![source]),
    };
    handle(
        &mut f,
        Request::SetVirtualSensors {
            protocol: PROTOCOL,
            sensors: vec![copy],
        },
    );
    feed(&mut f, 1, "hwmon/board/fan1");
    feed(&mut f, 2, "virtual/copy");
    let send = |f: &mut Fixture, time: u64, report: &[u8], host: Vec<Option<i64>>| {
        f.session
            .sample(time, Some(report), host, Some(&mut f.port))
            .unwrap();
        f.port.sent.last().unwrap()[1]
    };
    let celsius = |raw| Some(SoftwareSensorValue::Temperature(Temperature(raw)));
    send(&mut f, 1, &status_report(), vec![None; 4]);
    feed(&mut f, 1, "hwmon/cpu/temp1");
    for time in 2..6 {
        assert_eq!(
            send(&mut f, time, &soft1_holds(1590, 4), vec![None; 4]),
            None,
            "1590 rpm is not 15.9 °C"
        );
    }
    assert_eq!(
        send(&mut f, 6, &soft1_holds(5341, 3), vec![None; 4]),
        celsius(5341)
    );
    feed(&mut f, 1, "hwmon/board/fan1");
    assert_eq!(
        send(&mut f, 7, &soft1_holds(5341, 3), vec![None; 4]),
        celsius(5341),
        "the last good value is kept for one sample"
    );
    assert_eq!(
        send(&mut f, 8, &soft1_holds(5341, 3), vec![None; 4]),
        None,
        "53.41 °C is not 5341 rpm"
    );
}

#[test]
fn a_reading_with_an_unexpected_unit_code_stays_while_its_source_keeps_sending() {
    for code in [0, 3, 6, 9, 200] {
        let mut f = fixture();
        feed(&mut f, 1, "hwmon/board/fan1");
        let step = |f: &mut Fixture, time: u64, fan: Option<i64>| {
            let events = f
                .session
                .sample(
                    time,
                    Some(&soft1_holds(1590, code)),
                    vec![None, None, None, fan],
                    Some(&mut f.port),
                )
                .unwrap();
            let units = events.into_iter().find_map(|event| match event {
                Event::Sample(sample) => Some(sample.units),
                _ => None,
            });
            let source = Source::parse(
                "octo/soft1",
                &f.session.host_sensors,
                &f.session.config.software_sensors,
            );
            let read = source.unwrap().read(f.session.reading.0.as_ref(), &[]);
            (read, units.unwrap().first().map(|(_, unit)| *unit))
        };
        let rpm = Some(159_000);
        step(&mut f, 1, rpm);
        assert_eq!(step(&mut f, 2, rpm).0, None, "code {code}, not sure yet");
        for time in 3..40 {
            let missing = time % 5 == 0;
            assert_eq!(
                step(&mut f, time, rpm.filter(|_| !missing)),
                (Some(1590.0), Some(Unit::Rpm)),
                "code {code}"
            );
        }
        feed(&mut f, 1, "hwmon/cpu/temp1");
        assert_eq!(step(&mut f, 40, None), (None, Some(Unit::Rpm)));
        handle(
            &mut f,
            Request::SetSoftwareSensor {
                sensor: 1,
                source: None,
                confirmed: false,
            },
        );
        assert_eq!(step(&mut f, 41, None), (None, Some(Unit::Rpm)));
    }
}

#[test]
fn a_value_another_program_sent_keeps_the_unit_the_octo_reports() {
    let mut f = fixture();
    f.session
        .sample(
            1,
            Some(&soft1_holds(5341, 3)),
            vec![None; 4],
            Some(&mut f.port),
        )
        .unwrap();
    let read = Source::parse("octo/soft1", &[], &[])
        .unwrap()
        .read(f.session.reading.0.as_ref(), &[]);
    assert_eq!(read, Some(53.41));
}

#[test]
fn a_whole_number_has_a_unit_only_after_its_own_source_sent_it() {
    let mut f = fixture();
    let sensor = |id: &str, unit| VirtualSensor {
        id: id.into(),
        name: id.into(),
        active: true,
        unit,
        keep: false,
        graph: graph_of(vec![reading(
            2,
            &format!(
                "host/{}",
                if id == "count" {
                    "cpu/load"
                } else {
                    "hwmon/cpu/temp1"
                }
            ),
        )]),
    };
    handle(
        &mut f,
        Request::SetVirtualSensors {
            protocol: PROTOCOL,
            sensors: vec![
                sensor("count", Unit::Number),
                sensor("pressure", Unit::Millibar),
            ],
        },
    );
    let step = |f: &mut Fixture, time: u64, host: Vec<Option<i64>>| {
        let events = f
            .session
            .sample(time, Some(&soft1_holds(12, 0)), host, Some(&mut f.port))
            .unwrap();
        let unit = events.into_iter().find_map(|event| match event {
            Event::Sample(sample) => sample.units.first().map(|(_, unit)| *unit),
            _ => None,
        });
        let known = f.session.reading.0.as_ref().unwrap().software_sensors[0].is_some();
        (unit, known)
    };
    let load = || vec![None, None, Some(1200), None];
    let pressure = || vec![Some(101_300), None, None, None];
    feed(&mut f, 1, "virtual/count");
    assert_eq!(step(&mut f, 1, load()).0, None);
    assert_eq!(step(&mut f, 2, load()), (None, false));
    assert_eq!(step(&mut f, 3, load()), (Some(Unit::Number), true));

    feed(&mut f, 1, "virtual/pressure");
    let held = step(&mut f, 4, pressure());
    assert_eq!(
        held,
        (Some(Unit::Number), false),
        "nothing in mbar was sent yet"
    );
    assert_eq!(step(&mut f, 5, pressure()), (None, false));
    assert_eq!(step(&mut f, 6, pressure()), (Some(Unit::Millibar), true));
}
