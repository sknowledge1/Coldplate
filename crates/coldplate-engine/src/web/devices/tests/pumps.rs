use coldplate_ipc::d5next::Snapshot;
use coldplate_proto::aquastream_xt;
use coldplate_proto::d5next::{self, Channel};

use super::super::pump::{D5Next, Xt};
use super::*;

const FOLLOWS_COOLANT: [(&str, i32); 4] = [
    ("mode", 1),
    ("target-temperature", 3500),
    ("minimum-power", 4000),
    ("fallback-power", 6000),
];

fn d5next(changes: &[(&str, i32)]) -> D5Next {
    let mut report = [0; d5next::SETTINGS_REPORT_LEN];
    report[0] = d5next::SETTINGS_REPORT_ID;
    for at in [0x32, 0x3b] {
        report[at..at + 2].copy_from_slice(&10_000_u16.to_be_bytes());
    }
    report[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
    for at in 0..16_u16 {
        let place = 0xab + 2 * usize::from(at);
        report[place..place + 2].copy_from_slice(&(2000 + 100 * at).to_be_bytes());
    }
    seal_report(&mut report);
    let settings = d5next::Settings::from_report(&report).unwrap();
    let status = d5next::Status {
        firmware: 1019,
        coolant_centidegrees: Some(3000),
        alarm_word: Some(0),
        ..Default::default()
    };
    let mut snapshot = Snapshot::new(&status, &settings);
    if !changes.is_empty() {
        let changes: Vec<SettingChange> = changes
            .iter()
            .map(|&(name, value)| SettingChange {
                name: name.into(),
                value,
            })
            .collect();
        let settings = snapshot.pump(&changes).unwrap();
        snapshot = Snapshot::new(&status, &settings);
    }
    D5Next(Some(snapshot))
}

fn set(fan: u8, key: &str, value: i32) -> Ask {
    let key = key.into();
    Ask::Fan { fan, key, value }
}

fn questions(pump: &D5Next, ask: &Ask) -> Vec<Option<String>> {
    let checks = pump.checks(&pump.edit(ask).unwrap()).unwrap();
    checks.into_iter().map(|check| check.once).collect()
}

#[test]
fn a_change_that_could_slow_the_d5_next_pump_asks_every_time_and_a_raise_does_not() {
    let preset = d5next(&[]);
    assert_eq!(questions(&preset, &set(1, "power", 7000)), []);
    assert_eq!(questions(&preset, &set(1, "power", 5000)), [None]);
    assert_eq!(questions(&preset, &set(1, "maximum-power", 9000)), [None]);

    let target = d5next(&FOLLOWS_COOLANT);
    assert_eq!(questions(&target, &set(1, "target-temperature", 3000)), []);
    let warmer = questions(&target, &set(1, "target-temperature", 4000));
    assert_eq!(warmer, [None, None]);
}

#[test]
fn a_lower_coolant_offset_asks_only_while_the_pump_follows_the_coolant() {
    let offset = |value| Ask::Set {
        name: "sensor1.offset".into(),
        value,
        alarm_now: false,
    };
    assert_eq!(questions(&d5next(&[]), &offset(-200)), []);
    let follows = d5next(&FOLLOWS_COOLANT);
    assert_eq!(questions(&follows, &offset(200)), []);
    assert!(!questions(&follows, &offset(-200)).is_empty());
}

#[test]
fn a_curve_outside_the_range_of_the_d5_next_is_refused() {
    let pump = d5next(&[]);
    let made = |from, to| Ask::MakeCurve {
        fan: 1,
        from,
        to,
        low: 3000,
        high: i32::MAX,
        shape: 0,
    };
    for (from, to) in [
        (i32::MIN, i32::MAX),
        (4000, 3000),
        (3000, 3050),
        (0, 20_000),
    ] {
        assert!(pump.edit(&made(from, to)).is_err(), "{from} {to}");
    }
    let Edit::Output(Channel::Pump, changes) = pump.edit(&made(2500, 4000)).unwrap() else {
        panic!("another output");
    };
    assert!(changes.iter().all(|change| change.value <= 10_000));
}

#[test]
fn the_aquastream_xt_goes_back_only_from_the_power_the_page_wrote() {
    let held = |percent: u8, undo: bool| {
        let mut report = [0; 52];
        report[0] = aquastream_xt::SETTINGS_REPORT_ID;
        report[0x1B] = aquastream_xt::fan_power_byte(percent).unwrap();
        Xt(Some((
            aquastream_xt::Settings::parse(&report).unwrap(),
            undo,
        )))
    };
    for percent in 0..=100 {
        let xt = held(percent, true);
        assert!(xt.can_go_back(&Edit::FanPower(percent)), "{percent}");
        assert!(!xt.can_go_back(&Edit::FanPower((percent + 1) % 101)));
        assert!(!held(percent, false).can_go_back(&Edit::FanPower(percent)));
    }
}
