use coldplate_proto::checksum::seal_report;
use coldplate_proto::{d5next, farbwerk360, highflow, octo, quadro};

fn report(length: usize, structure: u16) -> Vec<u8> {
    let mut bytes = vec![0; length];
    bytes[0] = 3;
    bytes[1..3].copy_from_slice(&structure.to_be_bytes());
    seal_report(&mut bytes);
    bytes
}

macro_rules! controller {
    ($model:ident, $length:literal, $structure:literal, $fans:literal) => {
        #[test]
        fn $model() {
            use coldplate_proto::$model::{Kind, Setting, Settings};

            let bytes = report($length, $structure);
            let initial = Settings::from_report(&bytes).unwrap();
            let mut wrong = bytes.clone();
            wrong[8] ^= 1;
            assert!(Settings::from_report(&wrong).is_err());
            assert!(Settings::from_report(&report($length, $structure + 1)).is_err());
            assert!(Settings::from_report(&bytes[1..]).is_err());

            let mut checked = 0;
            for field in Setting::all() {
                let key = field.to_string();
                if let Some(fan) = field.controller_output() {
                    assert!(key.starts_with(&format!("fan{}.", fan.number())));
                } else if !key.starts_with("flow.") && !key.starts_with("sensor") {
                    continue;
                }
                assert_eq!(key.parse::<Setting>().unwrap(), field);
                let (low, high) = match field {
                    Setting::Mode(_) => (0, 2),
                    Setting::Source(_) => (0, 65535),
                    Setting::HoldMinimumPower(_) | Setting::StartBoost(_) => (0, 1),
                    _ => {
                        let Kind::Number { min, max, .. } = field.kind() else {
                            panic!("unexpected controller field {key}");
                        };
                        (min, max)
                    }
                };
                let mut changed = initial.clone();
                for value in [low, high] {
                    changed.set(field, value).unwrap();
                    let copy = Settings::from_report(changed.as_report()).unwrap();
                    assert_eq!(copy.get(field), value, "{key}");
                }
                let before = changed.clone();
                let invalid = match field {
                    Setting::Mode(_) => $fans + 3,
                    Setting::Source(_) => 21,
                    _ => high + 1,
                };
                for value in [low - 1, invalid] {
                    assert!(changed.set(field, value).is_err(), "{key}");
                    assert_eq!(before, changed);
                }
                checked += 1;
            }
            assert_eq!(checked, 6 + 48 * $fans);
            for (field, value) in Setting::demo_defaults() {
                assert!(field.accepts(value));
            }
            assert!(
                format!("fan{}.power", $fans + 1)
                    .parse::<Setting>()
                    .is_err()
            );
            assert!("fan1.curve17.power".parse::<Setting>().is_err());
        }
    };
}

controller!(octo, 1631, 2, 8);
controller!(quadro, 961, 3, 4);

macro_rules! typed {
    ($model:ident, $key:literal) => {
        |text| {
            let setting: $model::Setting = $key.parse().unwrap();
            setting.parse(text).ok()
        }
    };
}

#[test]
fn a_typed_number_keeps_its_value_or_is_refused() {
    type Read = fn(&str) -> Option<i32>;
    let readers: [(&str, Read, i32); 6] = [
        ("OCTO", typed!(octo, "fan1.power"), 1000),
        ("QUADRO", typed!(quadro, "fan1.power"), 1000),
        (
            "high flow NEXT",
            typed!(highflow, "flow.point1.correction"),
            1000,
        ),
        ("farbwerk 360", typed!(farbwerk360, "sensor1.offset"), 1000),
        (
            "farbwerk 360 lights",
            typed!(farbwerk360, "rgbpx.led1.flags"),
            10,
        ),
        (
            "D5 NEXT",
            |text| d5next::FanField::Power.parse(text).ok(),
            1000,
        ),
    ];
    for (device, read, ten) in readers {
        assert_eq!(read("10"), Some(ten), "{device}");
        for text in [
            "42949697.96",
            "4294967306",
            "18446744073709551626",
            "10.001",
            "1e1",
            "\u{FF11}0",
            "NaN",
            "+",
            "",
        ] {
            assert_eq!(read(text), None, "{device} {text:?}");
        }
    }
}

#[track_caller]
fn octo_takes(key: &str, accepted: &[(&str, i32)], refused: &[&str]) {
    let setting: octo::Setting = key.parse().unwrap();
    for &(text, raw) in accepted {
        assert_eq!(setting.parse(text), Ok(raw), "{key} {text:?}");
        assert_eq!(setting.format(raw), text.trim(), "{key}");
    }
    for text in refused {
        assert!(setting.parse(text).is_err(), "{key} {text:?}");
    }
}

#[test]
fn an_octo_takes_modes_sources_and_switches_by_name() {
    octo_takes(
        "fan1.mode",
        &[
            ("power-preset", 0),
            ("target-temperature", 1),
            ("curve", 2),
            (" fan8 ", 10),
        ],
        &["fan0", "fan9", "fan18446744073709551617", "flow", "2", ""],
    );
    octo_takes(
        "fan1.source",
        &[
            ("sensor1", 0),
            ("sensor4", 3),
            ("flow", 4),
            ("soft1", 5),
            ("soft16", 20),
            ("none", 0xFFFF),
        ],
        &["sensor5", "soft17", "fan1", "4", ""],
    );
    octo_takes("fan1.start-boost", &[("on", 1), ("off", 0)], &["2", "ON"]);
    octo_takes("alarm.signal-output", &[("power-switch", 1)], &["1", ""]);
    octo_takes("rgbpx.brightness", &[("100", 255)], &["101", "-1"]);
    octo_takes("rgbpx.led1.effect", &[("wave", 10)], &["10", "waves"]);
    octo_takes("rgbpx.led1.source", &[("fan1-speed", 21)], &["21"]);
}

#[test]
fn controller_backups_keep_their_device_type_and_layout() {
    let bytes = report(1631, 2);
    let settings = octo::Settings::from_report(&bytes).unwrap();
    let backup = octo::Backup {
        serial: String::new(),
        firmware: 1021,
        time: String::new(),
        title: String::new(),
        comment: String::new(),
        made_with: String::new(),
        settings,
        names: None,
    };
    let xml = backup.to_xml();
    assert!(xml.contains("<DeviceType>octo</DeviceType>"));
    assert_eq!(
        octo::Backup::from_xml(&xml).unwrap().settings,
        backup.settings
    );
    assert!(octo::Backup::from_xml(&xml.replace(">octo<", ">quadro<")).is_err());
    assert!(quadro::Settings::from_report(&bytes).is_err());
    assert!(octo::Settings::from_report(&report(961, 3)).is_err());
    assert_eq!(quadro::BACKUP_FORMAT, "coldplate-quadro-1");
}
