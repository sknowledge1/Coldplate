use coldplate_ipc::pumps::{Marks, chain};
use coldplate_proto::octo::{CurvePoint, Fan, FanMode, Names, Override, Setting, Settings, Status};

use crate::curve;

const LOWEST_RUNNING: i32 = 1_000;
const STEADY: i32 = 100;

pub const CONTROLLER_SPEEDS: [(i32, i32, i32, i32, i32); 5] = [
    (4000, 3500, 1000, 5, 10),
    (2500, 2000, 500, 10, 10),
    (1400, 1200, 0, 40, 20),
    (1000, 800, 0, 80, 30),
    (500, 300, 0, 100, 30),
];

pub fn speed_changes(fan: Fan, speed: i32) -> [(Setting, i32); 5] {
    let [p, i, d, reset_time, hysteresis] = speed_factors(speed);
    [
        (Setting::FactorP(fan), p),
        (Setting::FactorI(fan), i),
        (Setting::FactorD(fan), d),
        (Setting::ResetTime(fan), reset_time),
        (Setting::Hysteresis(fan), hysteresis),
    ]
}

pub const USER_DEFINED: usize = CONTROLLER_SPEEDS.len();

pub fn speed_factors(speed: i32) -> [i32; 5] {
    CONTROLLER_SPEEDS[(2 - speed.clamp(-2, 2)) as usize].into()
}

pub fn factors_choice(factors: [i32; 5]) -> usize {
    CONTROLLER_SPEEDS
        .iter()
        .position(|speed| *speed == factors.into())
        .unwrap_or(USER_DEFINED)
}

pub fn speed_choice(settings: &Settings, fan: Fan) -> usize {
    let get = |setting: Setting| settings.get(setting);
    factors_choice([
        get(Setting::FactorP(fan)),
        get(Setting::FactorI(fan)),
        get(Setting::FactorD(fan)),
        get(Setting::ResetTime(fan)),
        get(Setting::Hysteresis(fan)),
    ])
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

#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    Again,
    Never,
    Before,
    After,
}

pub fn turn(
    settings: &Settings,
    asked: &[(Setting, i32)],
    new: &[(Setting, i32)],
    pressed: bool,
) -> Turn {
    let same = new
        .iter()
        .any(|(new, _)| asked.iter().any(|(old, _)| old == new));
    let mut after = settings.clone();
    for &(setting, value) in asked.iter().chain(new) {
        let _ = after.set(setting, value);
    }
    let crossed = |settings: &Settings, fan| {
        settings.get(Setting::MinimumPower(fan)) > settings.get(Setting::MaximumPower(fan))
    };
    match (same, pressed) {
        (true, true) => Turn::Never,
        (true, false) => Turn::Again,
        (false, true) => Turn::Before,
        _ if Fan::all().any(|fan| crossed(&after, fan) && !crossed(settings, fan)) => Turn::Never,
        (false, false) => Turn::After,
    }
}

pub fn follows_itself(settings: &Settings, fan: Fan, mode: i32) -> bool {
    let mut next = settings.clone();
    let _ = next.set(Setting::Mode(fan), mode);
    chain(&next, fan)
        .last()
        .is_some_and(|last| next.mode(*last).leader() == Some(fan))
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

pub fn limit_changes(
    settings: &Settings,
    fan: Fan,
    (low, high): (i32, i32),
    pump: impl Fn(Fan) -> bool,
) -> Vec<(Setting, i32)> {
    let limits = |fan| {
        let (low, high) = (Setting::MinimumPower(fan), Setting::MaximumPower(fan));
        (settings.get(low), settings.get(high))
    };
    let before = limits(fan);
    let leads = settings.mode(fan).controls_itself();
    let mut changes = Vec::new();
    for other in Fan::all() {
        let own = limits(other);
        let taken = if other == fan {
            (low, high)
        } else if leads && settings.mode(other) == FanMode::Follows(fan) && !pump(other) {
            let kept = |new, old, own| if new == old { own } else { new };
            let taken = (kept(low, before.0, own.0), kept(high, before.1, own.1));
            if taken.0 > taken.1 {
                (low, high)
            } else {
                taken
            }
        } else {
            continue;
        };
        if other == fan || taken.0 != own.0 {
            changes.push((Setting::MinimumPower(other), taken.0));
        }
        if other == fan || taken.1 != own.1 {
            changes.push((Setting::MaximumPower(other), taken.1));
        }
    }
    changes
}

pub fn chart_changes(settings: &Settings, fan: Fan, top: i32) -> Vec<(Setting, i32)> {
    let leads = settings.mode(fan).controls_itself();
    Fan::all()
        .filter(|&other| other == fan || (leads && settings.mode(other) == FanMode::Follows(fan)))
        .map(|other| (Setting::ChartMaximumSpeed(other), top))
        .collect()
}

pub fn trimmed(
    settings: &Settings,
    names: &Names,
    marks: &[Option<bool>],
    apart: &[bool],
) -> Vec<Fan> {
    let marks = Marks::new(settings, names, marks);
    let pumps = marks.pumps(None);
    Fan::all()
        .filter(|&fan| {
            let off = settings.mode(fan) == FanMode::PowerPreset
                && settings.get(Setting::PowerPreset(fan)) == 0;
            !off && apart.get(fan.index()) != Some(&true)
                && !pumps.contains(&fan)
                && marks.leader_of(&pumps, fan).is_none()
                && settings.mode(fan).leader().is_none()
        })
        .collect()
}

pub fn quieter(
    settings: &Settings,
    status: Option<&Status>,
    fan: Fan,
    own: Override,
    wanted: i16,
) -> i16 {
    let get = |setting: Setting| settings.get(setting);
    let own_offset = i32::from(own.output_offset);
    let (wanted, scale) = (i32::from(wanted), i32::from(own.output_scale));
    let minimum = get(Setting::MinimumPower(fan));
    let lowest = minimum.max(LOWEST_RUNNING);
    if scale == 0 {
        return 0;
    }
    let up = |value: i32, by: i32| (value + by - 1) / by;
    if settings.mode(fan) == FanMode::PowerPreset {
        let demand = get(Setting::PowerPreset(fan)) + i32::from(own.input_offset) + own_offset;
        return (up(lowest * 1000, scale) - demand).clamp(wanted, 0) as i16;
    }
    let Some(status) = status else {
        return 0;
    };
    let now = &status.fans[fan.index()];
    let range = get(Setting::MaximumPower(fan)) - minimum;
    let Some(source) = source_reading(status, get(Setting::Source(fan))) else {
        return 0;
    };
    if range < 0 || now.output_scale == 0 {
        return 0;
    }
    let held = i32::from(now.output_offset);
    if now.controller_centipercent == 0 {
        let source = i32::from(source) + i32::from(own.input_offset);
        let stuck = held < own_offset
            && settings.mode(fan) == FanMode::Curve
            && source < get(Setting::StartupTemperature(fan))
            && curve_power(&curve_of(settings, fan), source) > 0;
        return if stuck {
            (STEADY - own_offset) as i16
        } else {
            0
        };
    }
    let demand = i32::from(now.controller_centipercent) * 1000 / i32::from(now.output_scale) - held;
    let least = if range > 0 {
        up((lowest - minimum) * 10_000, range)
    } else {
        0
    };
    let limit = up(least * 1000, scale) + STEADY - demand - own_offset;
    let held = held - own_offset;
    let steady = (limit..limit + 2 * STEADY).contains(&held) && (wanted..=0).contains(&held);
    (if steady {
        held
    } else {
        (limit + STEADY).clamp(wanted, 0)
    }) as i16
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

/// Whether the fan runs on a curve that asks for less power the warmer it gets, and never for more.
pub fn on_falling_curve(settings: &Settings, fan: Fan) -> bool {
    let curve = curve_of(settings, fan);
    settings.mode(fan) == FanMode::Curve
        && curve
            .windows(2)
            .all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 >= pair[1].1)
        && curve.first().map(|point| point.1) > curve.last().map(|point| point.1)
}

fn curve_power(curve: &[(i32, i32)], at: i32) -> i32 {
    let after = curve.partition_point(|point| point.0 <= at);
    let (low, high) = (
        curve[after.saturating_sub(1)],
        curve[after.min(curve.len() - 1)],
    );
    low.1 + (high.1 - low.1) * (at - low.0) / (high.0 - low.0).max(1)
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

    fn settings_with(mode: i32, preset: i32, minimum: i32, maximum: i32) -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let mut settings = Settings::from_report(&report).unwrap();
        let fan = Fan::from_number(1).unwrap();
        for (setting, value) in [
            (Setting::Mode(fan), mode),
            (Setting::PowerPreset(fan), preset),
            (Setting::MinimumPower(fan), minimum),
            (Setting::MaximumPower(fan), maximum),
        ] {
            settings.set(setting, value).unwrap();
        }
        settings
    }

    #[test]
    fn quieter_leaves_a_preset_at_ten_percent_or_its_minimum() {
        let fan = Fan::from_number(1).unwrap();
        let given = |preset, minimum, own: Override, wanted| {
            let settings = settings_with(0, preset, minimum, 10_000);
            let added = quieter(&settings, None, fan, own, wanted);
            let offsets = own.input_offset + own.output_offset + added;
            (preset + i32::from(offsets)) * i32::from(own.output_scale) / 1000
        };
        let own = |output_offset, output_scale| Override {
            output_offset,
            output_scale,
            ..Override::NONE
        };
        assert_eq!(given(5000, 0, Override::NONE, -2000), 3000);
        assert_eq!(given(2000, 0, Override::NONE, -5000), 1000);
        assert_eq!(given(5000, 3000, Override::NONE, -5000), 3000);
        assert_eq!(given(800, 0, Override::NONE, -5000), 800);
        assert_eq!(given(2000, 3000, Override::NONE, -5000), 2000);
        assert_eq!(given(4000, 0, own(1000, 500), -5000), 1000);
        assert_eq!(given(4000, 0, own(-3500, 1000), -5000), 500);
    }

    #[test]
    fn quieter_follows_the_demand_of_a_curve_and_keeps_the_fan_running() {
        let fan = Fan::from_number(1).unwrap();
        for (minimum, maximum) in [(0, 10_000), (500, 6000), (2000, 10_000), (3000, 3000)] {
            let settings = settings_with(2, 0, minimum, maximum);
            let output = |demand: i32| match demand {
                0 => 0,
                demand => minimum + demand * (maximum - minimum) / 10_000,
            };
            let mut held = 0;
            for asked in (0..=10_000)
                .rev()
                .step_by(50)
                .chain((0..=10_000).step_by(50))
            {
                let demand = (asked + held).clamp(0, 10_000);
                let mut status = Status::default();
                status.temperatures[0] = Some(coldplate_proto::octo::Temperature(3000));
                status.fans[0].output_scale = 1000;
                status.fans[0].output_offset = held as i16;
                status.fans[0].controller_centipercent = demand as u16;
                held = i32::from(quieter(
                    &settings,
                    Some(&status),
                    fan,
                    Override::NONE,
                    -3000,
                ));
                assert!((-3000..=0).contains(&held));
                let now = output((asked + held).clamp(0, 10_000));
                let floor = output(asked).min(minimum.max(LOWEST_RUNNING));
                assert!(now >= floor, "{minimum} {maximum} {asked}: {now} {floor}");
                if asked >= 5000 && maximum > 9000 {
                    assert_eq!(held, -3000);
                }
            }
        }
    }

    #[test]
    fn a_typed_number_is_asked_about_before_the_click_that_follows() {
        let mut settings = settings_with(2, 0, 3000, 8000);
        let fan = Fan::from_number(1).unwrap();
        let low = |value| [(Setting::MinimumPower(fan), value)];
        let high = |value| [(Setting::MaximumPower(fan), value)];
        let switch = [(Setting::HoldMinimumPower(fan), 1)];
        assert_eq!(turn(&settings, &low(4000), &switch, false), Turn::After);
        assert_eq!(turn(&settings, &high(7000), &low(4000), true), Turn::Before);
        assert_eq!(turn(&settings, &low(5000), &low(4000), true), Turn::Never);
        assert_eq!(turn(&settings, &low(5000), &low(4000), false), Turn::Again);
        assert_eq!(turn(&settings, &low(5000), &high(4000), false), Turn::Never);
        settings.set(Setting::MaximumPower(fan), 2000).unwrap();
        assert_eq!(turn(&settings, &low(3000), &switch, false), Turn::After);
    }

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

    #[test]
    fn the_limits_of_a_leader_go_to_its_followers_but_to_no_pump() {
        let [other, pump, leader, apart, alone] =
            [1, 2, 3, 5, 8].map(|number| Fan::from_number(number).unwrap());
        let mut settings = settings_with(2, 0, 400, 9900);
        for fan in Fan::all() {
            settings.set(Setting::MinimumPower(fan), 400).unwrap();
            settings.set(Setting::MaximumPower(fan), 9900).unwrap();
        }
        for fan in [other, pump, apart] {
            settings.set_mode(fan, FanMode::Follows(leader)).unwrap();
        }
        settings.set(Setting::MaximumPower(apart), 3000).unwrap();
        let set = |fan, limits| limit_changes(&settings, fan, limits, |fan| fan == pump);
        assert_eq!(
            set(leader, (2000, 9900)),
            [
                (Setting::MinimumPower(other), 2000),
                (Setting::MinimumPower(leader), 2000),
                (Setting::MaximumPower(leader), 9900),
                (Setting::MinimumPower(apart), 2000),
            ]
        );
        let raised = set(leader, (5000, 9900));
        assert!(
            raised.contains(&(Setting::MaximumPower(apart), 9900)),
            "a follower's minimum never passes its maximum"
        );
        for fan in [other, alone] {
            assert_eq!(
                set(fan, (400, 8000)),
                [
                    (Setting::MinimumPower(fan), 400),
                    (Setting::MaximumPower(fan), 8000)
                ]
            );
        }
    }

    #[test]
    fn the_top_of_the_chart_goes_to_a_leader_and_all_its_followers() {
        let mut settings = settings_with(2, 0, 3000, 8000);
        let fan = |number| Fan::from_number(number).unwrap();
        for follower in [1, 6, 7] {
            settings
                .set_mode(fan(follower), FanMode::Follows(fan(3)))
                .unwrap();
        }
        let tops = |settings: &Settings, number| {
            let changes = chart_changes(settings, fan(number), 1500);
            let changed = |(setting, top)| match setting {
                Setting::ChartMaximumSpeed(fan) if top == 1500 => fan.number(),
                other => panic!("{other:?}"),
            };
            changes.into_iter().map(changed).collect::<Vec<_>>()
        };
        assert_eq!(tops(&settings, 3), [1, 3, 6, 7]);
        assert_eq!(tops(&settings, 6), [6]);
        assert_eq!(tops(&settings, 8), [8]);
        settings.set_mode(fan(3), FanMode::Follows(fan(8))).unwrap();
        assert_eq!(tops(&settings, 3), [3], "a follower changes only itself");
        assert_eq!(tops(&settings, 8), [3, 8]);
    }
}
