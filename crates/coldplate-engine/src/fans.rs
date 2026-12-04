use coldplate_proto::octo::{CurvePoint, Fan, Setting, Settings, Status};

use crate::curve;

pub const FOLLOWER_MINIMUM: i32 = 300;
pub const FOLLOWER_CHART_SPEED: i32 = 2000;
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

pub fn follow_changes(fan: Fan, mode: i32) -> [(Setting, i32); 6] {
    [
        (Setting::Mode(fan), mode),
        (Setting::HoldMinimumPower(fan), 0),
        (Setting::StartBoost(fan), 0),
        (Setting::MinimumPower(fan), FOLLOWER_MINIMUM),
        (Setting::MaximumPower(fan), 10_000),
        (Setting::ChartMaximumSpeed(fan), FOLLOWER_CHART_SPEED),
    ]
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
