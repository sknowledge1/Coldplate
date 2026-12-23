use coldplate_ipc::pumps::Marks;
use coldplate_proto::octo::{CurvePoint, Fan, FanMode, Names, Setting, Settings, Status};

use crate::curve;

pub const CONTROLLER_SPEEDS: [(i32, i32, i32, i32, i32); 5] = [
    (4000, 3500, 1000, 5, 10),
    (2500, 2000, 500, 10, 10),
    (1400, 1200, 0, 40, 20),
    (1000, 800, 0, 80, 30),
    (500, 300, 0, 100, 30),
];

pub fn speed_changes(fan: Fan, speed: i32) -> [(Setting, i32); 5] {
    let (p, i, d, reset_time, hysteresis) = CONTROLLER_SPEEDS[(2 - speed.clamp(-2, 2)) as usize];
    [
        (Setting::FactorP(fan), p),
        (Setting::FactorI(fan), i),
        (Setting::FactorD(fan), d),
        (Setting::ResetTime(fan), reset_time),
        (Setting::Hysteresis(fan), hysteresis),
    ]
}

pub fn speed_choice(settings: &Settings, fan: Fan) -> usize {
    let get = |setting: Setting| settings.get(setting);
    let factors = (
        get(Setting::FactorP(fan)),
        get(Setting::FactorI(fan)),
        get(Setting::FactorD(fan)),
        get(Setting::ResetTime(fan)),
        get(Setting::Hysteresis(fan)),
    );
    CONTROLLER_SPEEDS
        .iter()
        .position(|speed| *speed == factors)
        .unwrap_or(CONTROLLER_SPEEDS.len())
}

pub fn follow_changes(
    settings: &Settings,
    fan: Fan,
    mode: i32,
    pump: impl Fn(Fan) -> bool,
) -> Vec<(Setting, i32)> {
    let Ok(FanMode::Follows(leader)) = FanMode::try_from(mode) else {
        return Vec::new();
    };
    let copied: [fn(Fan) -> Setting; 5] = [
        Setting::HoldMinimumPower,
        Setting::StartBoost,
        Setting::MinimumPower,
        Setting::MaximumPower,
        Setting::ChartMaximumSpeed,
    ];
    let mut changes = vec![(Setting::Mode(fan), mode)];
    for other in Fan::all() {
        let follows = settings.mode(other) == FanMode::Follows(leader);
        if other == fan || (follows && !pump(other)) {
            changes.extend(copied.map(|make| (make(other), settings.get(make(leader)))));
        }
    }
    changes
}

pub fn boost_changes(
    settings: &Settings,
    fan: Fan,
    on: i32,
    pump: impl Fn(Fan) -> bool,
) -> Vec<(Setting, i32)> {
    Fan::all()
        .filter(|&other| {
            other == fan || (settings.mode(other) == FanMode::Follows(fan) && !pump(other))
        })
        .map(|other| (Setting::StartBoost(other), on))
        .collect()
}

pub fn trimmed(settings: &Settings, names: &Names, marks: &[Option<bool>]) -> Vec<Fan> {
    let marks = Marks::new(settings, names, marks);
    let pumps = marks.pumps(None);
    Fan::all()
        .filter(|&fan| {
            let off = settings.mode(fan) == FanMode::PowerPreset
                && settings.get(Setting::PowerPreset(fan)) == 0;
            !off && !pumps.contains(&fan)
                && marks.leader_of(&pumps, fan).is_none()
                && settings.mode(fan).leader().is_none()
        })
        .collect()
}

pub fn curve_of(settings: &Settings, fan: Fan) -> Vec<(i32, i32)> {
    CurvePoint::all()
        .map(|point| {
            (
                settings.get(Setting::CurveTemperature(fan, point)),
                settings.get(Setting::CurvePower(fan, point)),
            )
        })
        .collect()
}

pub fn curve_changes(fan: Fan, curve: &[(i32, i32)], wanted: &[(i32, i32)]) -> Vec<(Setting, i32)> {
    let mut changes = Vec::new();
    for ((point, was), now) in CurvePoint::all().zip(curve).zip(wanted) {
        if was.0 != now.0 {
            changes.push((Setting::CurveTemperature(fan, point), now.0));
        }
        if was.1 != now.1 {
            changes.push((Setting::CurvePower(fan, point), now.1));
        }
    }
    changes
}

pub fn made_curve(
    fan: Fan,
    from: i32,
    to: i32,
    low: i32,
    high: i32,
    shape: i32,
) -> Vec<(Setting, i32)> {
    let (points, startup) = curve::automatic(from, to, low, high, shape);
    let mut changes = Vec::new();
    for (point, (temperature, power)) in CurvePoint::all().zip(points) {
        changes.push((Setting::CurveTemperature(fan, point), temperature));
        changes.push((Setting::CurvePower(fan, point), power));
    }
    changes.push((Setting::StartupTemperature(fan), startup));
    changes
}

pub fn source_reading(status: &Status, raw: i32) -> Option<i16> {
    match usize::try_from(raw).ok()? {
        index @ 0..=3 => status.temperatures[index].map(|value| value.0),
        4 => Some(i16::try_from(status.flow_decilitres_per_hour).unwrap_or(i16::MAX)),
        index @ 5..=20 => status.software_sensors[index - 5].map(|value| value.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    use super::*;

    #[test]
    fn followers_get_the_limits_and_boost_of_their_leader_but_no_pump() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let mut settings = Settings::from_report(&report).unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        let (leader, other, pump, new) = (fan(3), fan(6), fan(7), fan(8));
        for (setting, value) in [
            (Setting::HoldMinimumPower(leader), 1),
            (Setting::StartBoost(leader), 0),
            (Setting::MinimumPower(leader), 400),
            (Setting::MaximumPower(leader), 9900),
            (Setting::ChartMaximumSpeed(leader), 2200),
            (Setting::StartBoost(new), 1),
            (Setting::MinimumPower(new), 700),
            (Setting::FallbackPower(new), 5500),
        ] {
            settings.set(setting, value).unwrap();
        }
        settings.set_mode(other, FanMode::Follows(leader)).unwrap();
        settings.set_mode(pump, FanMode::Follows(leader)).unwrap();

        let mode = i32::from(FanMode::Follows(leader));
        let changes = follow_changes(&settings, new, mode, |fan| fan == pump);

        let copied = |fan| {
            [
                (Setting::HoldMinimumPower(fan), 1),
                (Setting::StartBoost(fan), 0),
                (Setting::MinimumPower(fan), 400),
                (Setting::MaximumPower(fan), 9900),
                (Setting::ChartMaximumSpeed(fan), 2200),
            ]
        };
        let mut expected = vec![(Setting::Mode(new), mode)];
        expected.extend(copied(other));
        expected.extend(copied(new));
        assert_eq!(changes, expected);
        assert!(follow_changes(&settings, new, i32::from(FanMode::Curve), |_| false).is_empty());
        assert_eq!(
            boost_changes(&settings, leader, 1, |fan| fan == pump),
            [
                (Setting::StartBoost(leader), 1),
                (Setting::StartBoost(other), 1)
            ]
        );
    }
}
