use coldplate_proto::checksum::seal_report;
use coldplate_proto::octo::ParseValueError;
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
                assert_eq!(key.parse::<Setting>().unwrap(), field);
                if let Some(fan) = field.controller_output() {
                    assert!(key.starts_with(&format!("fan{}.", fan.number())));
                } else if !key.starts_with("flow.") && !key.starts_with("sensor") {
                    continue;
                }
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

macro_rules! reads_its_names {
    ($model:ident, $refused:expr) => {
        for setting in $model::Setting::all() {
            let key = setting.to_string();
            assert_eq!(key.parse(), Ok(setting), "{key}");
            let zeros = key.replace("led1.", "led01.");
            let zeros = zeros.replace(".p", ".p00").replace(".colour", ".colour0");
            let zeros = zeros.replace(".threshold", ".threshold0");
            if key.starts_with("rgbpx.led") {
                assert_eq!(zeros.parse(), Ok(setting), "{zeros}");
            }
            if let Some(fan) = key.strip_prefix("fan") {
                assert_eq!(format!("fan0{fan}").parse(), Ok(setting), "{key}");
            }
        }
        for key in $refused {
            assert!(key.parse::<$model::Setting>().is_err(), "{key}");
        }
    };
}

#[test]
fn a_setting_is_read_by_the_name_it_is_written_with() {
    let lights = [
        "",
        "rgbpx.led1",
        "rgbpx.led1.",
        "rgbpx.led0.effect",
        "rgbpx.led21.effect",
        "rgbpx.led1.p0",
        "rgbpx.led1.p13",
        "rgbpx.led1.p",
        "rgbpx.led1.p+1",
        "rgbpx.led1.colour0.hue",
        "rgbpx.led1.colour7.hue",
        "rgbpx.led1.0colour1.hue",
        "rgbpx.led1.first-led.",
        "rgbpx.led1.First-led",
    ];
    reads_its_names!(octo, lights);
    reads_its_names!(quadro, lights);
    reads_its_names!(highflow, lights);
    reads_its_names!(farbwerk360, lights);
}

#[test]
fn an_unknown_setting_gets_one_message_on_every_device() {
    let messages = [
        "fan9.x".parse::<octo::Setting>().unwrap_err().to_string(),
        "fan9.x".parse::<quadro::Setting>().unwrap_err().to_string(),
        "fan9.x"
            .parse::<highflow::Setting>()
            .unwrap_err()
            .to_string(),
        "fan9.x"
            .parse::<farbwerk360::Setting>()
            .unwrap_err()
            .to_string(),
    ];
    for message in messages {
        assert_eq!(message, "there is no setting called \"fan9.x\"");
    }
}

fn light_names(names: &str, parameter: &str, count: usize, colour: &[&str]) -> Vec<String> {
    let mut all: Vec<_> = names.split(' ').map(str::to_owned).collect();
    all.extend((1..=count).map(|number| format!("{parameter}{number}")));
    for number in 1..=6 {
        all.extend(colour.iter().map(|part| format!("colour{number}{part}")));
    }
    all
}

macro_rules! lights_of {
    ($model:ident) => {
        $model::Setting::all()
            .iter()
            .filter_map(|setting| {
                setting
                    .to_string()
                    .strip_prefix("rgbpx.led1.")
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>()
    };
}

#[test]
fn lights_keep_their_names() {
    let hsv = [".hue", ".saturation", ".value"];
    let octo = light_names(
        "strip first-led led-count effect flags source rising falling speed-from speed-to \
         speed-at-from speed-at-to brightness-from brightness-to brightness-at-from \
         brightness-at-to",
        "p",
        12,
        &hsv,
    );
    assert_eq!(lights_of!(octo), octo);
    assert_eq!(lights_of!(highflow), octo);
    let quadro = light_names(
        "first-led led-count speed smoothing change-speed width rainbow-range fade blink \
         brightness-by-source source",
        "threshold",
        5,
        &hsv,
    );
    assert_eq!(lights_of!(quadro), quadro);
}

macro_rules! takes {
    ($model:ident, $key:literal, $accepted:expr, $refused:expr $(,)?) => {
        let setting: $model::Setting = $key.parse().unwrap();
        for (text, raw) in $accepted {
            assert_eq!(setting.parse(text), Ok(raw), "{} {text:?}", $key);
            assert_eq!(setting.format(raw), text.trim(), "{}", $key);
        }
        for text in $refused {
            assert!(setting.parse(text).is_err(), "{} {text:?}", $key);
        }
    };
}

#[test]
fn a_quadro_knows_only_its_own_four_fans() {
    takes!(
        quadro,
        "fan1.mode",
        [
            ("power-preset", 0),
            ("target-temperature", 1),
            ("curve", 2),
            ("fan2", 4),
            ("fan4", 6)
        ],
        ["fan0", "fan1", "fan5", "fan8", "2", ""]
    );
    takes!(
        quadro,
        "fan1.source",
        [
            ("sensor1", 0),
            ("sensor4", 3),
            ("flow", 4),
            ("soft1", 5),
            ("soft16", 20),
            ("none", 0xFFFF)
        ],
        ["sensor5", "soft17", "4"]
    );
    let mode: quadro::Setting = "fan1.mode".parse().unwrap();
    assert_eq!(mode.parse("fan5"), Err(ParseValueError::UnknownName));
    for unknown in 7..=11 {
        assert_eq!(mode.format(unknown), unknown.to_string());
        assert!(!mode.accepts(unknown));
    }
    let light: quadro::Setting = "rgbpx.led1.source".parse().unwrap();
    assert!(light.accepts(3) && !light.accepts(4) && !light.accepts(0xFFFF));
    let brightness: quadro::Setting = "rgbpx.brightness".parse().unwrap();
    assert_eq!((brightness.parse("255"), brightness.unit()), (Ok(255), ""));
}

#[test]
fn a_high_flow_next_takes_effects_sources_and_signals_by_name() {
    takes!(
        highflow,
        "alarm.signal-output",
        [
            ("speed-signal", 0),
            ("flow-signal", 1),
            ("speed-from-flow", 2),
            ("power-switch", 3),
            ("on-during-alarm", 4),
            ("off-during-alarm", 5)
        ],
        ["3", "off", ""]
    );
    for signal in highflow::SignalOutput::ALL {
        let text = highflow::Setting::SignalOutput.format(signal.code());
        assert_eq!(signal.key(), text);
    }
    takes!(
        highflow,
        "rgbpx.led1.source",
        [
            ("none", 0xFFFF),
            ("flow", 0),
            ("water-quality", 4),
            ("power", 5)
        ],
        ["supply-voltage", "sensor1", "0"]
    );
    takes!(
        highflow,
        "rgbpx.led1.effect",
        [("none", 0), ("wave", 10)],
        ["10", "waves"]
    );
    takes!(
        highflow,
        "display.rotate",
        [("on", 1), ("off", 0)],
        ["2", "ON"]
    );
    let effect: highflow::Setting = "rgbpx.led1.effect".parse().unwrap();
    assert!(!effect.accepts(255));
}

#[test]
fn a_high_flow_next_keeps_its_alarm_limits() {
    for (key, low, high) in [
        ("alarm.flow.limit", 0, 10_000),
        ("alarm.internal.limit", 500, 10_000),
        ("alarm.external.limit", 500, 10_000),
        ("alarm.water-quality.limit", 500, 10_000),
        ("alarm.startup-delay", 5, 100),
    ] {
        let setting: highflow::Setting = key.parse().unwrap();
        assert!(setting.accepts(low) && setting.accepts(high), "{key}");
        assert!(!setting.accepts(low - 1), "{key}");
        assert!(!setting.accepts(high + 1), "{key}");
    }
}

#[test]
fn an_octo_takes_modes_sources_and_switches_by_name() {
    takes!(
        octo,
        "fan1.mode",
        [
            ("power-preset", 0),
            ("target-temperature", 1),
            ("curve", 2),
            (" fan8 ", 10),
        ],
        ["fan0", "fan9", "fan18446744073709551617", "flow", "2", ""],
    );
    takes!(
        octo,
        "fan1.source",
        [
            ("sensor1", 0),
            ("sensor4", 3),
            ("flow", 4),
            ("soft1", 5),
            ("soft16", 20),
            ("none", 0xFFFF),
        ],
        ["sensor5", "soft17", "fan1", "4", ""],
    );
    takes!(
        octo,
        "fan1.start-boost",
        [("on", 1), ("off", 0)],
        ["2", "ON"]
    );
    takes!(
        octo,
        "alarm.signal-output",
        [("power-switch", 1)],
        ["1", ""]
    );
    takes!(octo, "rgbpx.brightness", [("100", 255)], ["101", "-1"]);
    takes!(octo, "rgbpx.led1.effect", [("wave", 10)], ["10", "waves"]);
    takes!(octo, "rgbpx.led1.source", [("fan1-speed", 21)], ["21"]);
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
