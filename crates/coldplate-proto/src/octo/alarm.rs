use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use super::index::{CurvePoint, Fan, TemperatureSensor};
use super::setting::{FanMode, Setting};
use super::settings::Settings;
use super::status::{Alarms, Status};

const PULSE: i32 = 1;
const ON_DURING_ALARM: i32 = 2;
const OFF_DURING_ALARM: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlarmRisk {
    NoReading,
    Temperature {
        sensor: TemperatureSensor,
        reading: Option<i32>,
        limit: i32,
    },
    Flow {
        reading: i32,
        limit: i32,
    },
    Fan(Fan),
    FanStill(Fan),
    Acts {
        mode: i32,
        raised: usize,
    },
    OnNow,
    OnOnceClear {
        raised: usize,
    },
}

impl fmt::Display for AlarmRisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let celsius = |raw: i32| format!("{:.1}", f64::from(raw) / 100.0);
        let litres = |raw: i32| format!("{:.1}", f64::from(raw) / 10.0);
        let text = match *self {
            Self::NoReading => tr(
                "Coldplate has no reading from the OCTO now, so it counts every alarm that is switched on as raised.",
            ),
            Self::Temperature {
                sensor,
                reading: None,
                ..
            } => {
                // i18n: {0} is the number of a temperature sensor
                trf(
                    "Temperature sensor {0} reads nothing, so its alarm would be raised at once.",
                    &[&sensor.number()],
                )
            }
            Self::Temperature {
                sensor,
                reading: Some(reading),
                limit,
            } => {
                // i18n: {0} is the number of a temperature sensor; {1} and {2} are temperatures in °C
                trf(
                    "Temperature sensor {0} would read {1} °C, above its alarm limit of {2} °C, so its alarm would be raised at once.",
                    &[&sensor.number(), &celsius(reading), &celsius(limit)],
                )
            }
            Self::Flow { reading, limit } => {
                // i18n: {0} and {1} are flow rates in litres per hour
                trf(
                    "The flow would read {0} l/h, below its alarm limit of {1} l/h, so the flow alarm would be raised at once.",
                    &[&litres(reading), &litres(limit)],
                )
            }
            Self::Fan(fan) => {
                // i18n: {0} is the number of a fan output
                trf(
                    "Fan output {0} gets power but shows no speed, so its speed alarm would be raised at once.",
                    &[&fan.number()],
                )
            }
            Self::FanStill(fan) => {
                // i18n: {0} is the number of a fan output
                trf(
                    "Fan output {0} has no power and no speed now and its settings would change. If it then gets power but shows no speed, its speed alarm would be raised at once.",
                    &[&fan.number()],
                )
            }
            Self::Acts {
                mode: PULSE,
                raised,
            } => trn(
                "The signal output would pulse at once: {n} alarm is raised now.",
                "The signal output would pulse at once: {n} alarms are raised now.",
                raised,
                &[],
            ),
            Self::Acts { raised, .. } => trn(
                "The signal output would switch on at once: {n} alarm is raised now.",
                "The signal output would switch on at once: {n} alarms are raised now.",
                raised,
                &[],
            ),
            Self::OnNow => tr(
                "The signal output would switch on at once and stay on while no alarm is raised.",
            ),
            Self::OnOnceClear { raised } => trn(
                "The signal output would switch on as soon as no alarm is raised: {n} alarm is raised now.",
                "The signal output would switch on as soon as no alarm is raised: {n} alarms are raised now.",
                raised,
                &[],
            ),
        };
        f.write_str(&text)
    }
}

fn alarm_settings() -> impl Iterator<Item = Setting> {
    [
        Setting::SignalOutput,
        Setting::FlowAlarm,
        Setting::FlowAlarmLimit,
        Setting::FlowPulsesPerLitre,
        Setting::FlowCorrection,
    ]
    .into_iter()
    .chain(Fan::all().map(Setting::FanSpeedAlarm))
    .chain(TemperatureSensor::all().flat_map(|sensor| {
        [
            Setting::TemperatureAlarm(sensor),
            Setting::TemperatureAlarmLimit(sensor),
            Setting::TemperatureOffset(sensor),
        ]
    }))
}

pub fn is_alarm_setting(setting: Setting) -> bool {
    alarm_settings().any(|alarm| alarm == setting)
}

fn fan_output(fan: Fan) -> impl Iterator<Item = Setting> {
    [
        Setting::HoldMinimumPower(fan),
        Setting::StartBoost(fan),
        Setting::MinimumPower(fan),
        Setting::MaximumPower(fan),
        Setting::FallbackPower(fan),
        Setting::Mode(fan),
        Setting::PowerPreset(fan),
        Setting::Source(fan),
        Setting::TargetTemperature(fan),
        Setting::FactorP(fan),
        Setting::FactorI(fan),
        Setting::FactorD(fan),
        Setting::ResetTime(fan),
        Setting::Hysteresis(fan),
        Setting::StartupTemperature(fan),
    ]
    .into_iter()
    .chain(CurvePoint::all().flat_map(move |point| {
        [
            Setting::CurveTemperature(fan, point),
            Setting::CurvePower(fan, point),
        ]
    }))
}

pub fn output_differs(before: &Settings, after: &Settings, mut fan: Fan) -> bool {
    for _ in 0..Fan::COUNT {
        if fan_output(fan).any(|setting| before.get(setting) != after.get(setting)) {
            return true;
        }
        match after.mode(fan) {
            FanMode::Follows(next) => fan = next,
            FanMode::Unknown(_) => return true,
            _ => return false,
        }
    }
    true
}

pub fn alarm_settings_differ(before: &Settings, after: &Settings) -> bool {
    alarm_settings().any(|setting| before.get(setting) != after.get(setting))
        || Fan::all().any(|fan| {
            after.get(Setting::FanSpeedAlarm(fan)) != 0 && output_differs(before, after, fan)
        })
}

fn moved_flow(before: &Settings, after: &Settings, reading: u16) -> i32 {
    let pulses = |settings: &Settings| i64::from(settings.get(Setting::FlowPulsesPerLitre));
    let factor =
        |settings: &Settings| (10_000 + i64::from(settings.get(Setting::FlowCorrection))).max(0);
    let (pulses_before, pulses_after) = (pulses(before), pulses(after));
    let (factor_before, factor_after) = (factor(before), factor(after));
    if pulses_before == pulses_after && factor_before == factor_after {
        return i32::from(reading);
    }
    if pulses_after == 0 || factor_before == 0 || factor_after == 0 {
        return 0;
    }
    let scaled = i64::from(reading) * pulses_before / pulses_after;
    let lower_either_way =
        (scaled * factor_after / factor_before).min(scaled * factor_before / factor_after);
    i32::try_from(lower_either_way).unwrap_or(i32::MAX)
}

struct Check {
    new: bool,
    now: bool,
    said: bool,
    risk: AlarmRisk,
}

fn checks(before: &Settings, after: &Settings, status: Option<&Status>) -> Vec<Check> {
    let changed = |setting: Setting| before.get(setting) != after.get(setting);
    let on = |setting: Setting| after.get(setting) != 0;
    let said = status.map_or(Alarms::default(), |status| status.alarms_now);
    let mut checks = Vec::new();

    for sensor in TemperatureSensor::all() {
        if !on(Setting::TemperatureAlarm(sensor)) {
            continue;
        }
        let offset = Setting::TemperatureOffset(sensor);
        let limit = after.get(Setting::TemperatureAlarmLimit(sensor));
        let reading = status
            .and_then(|status| status.temperatures[sensor.index()])
            .map(|reading| i32::from(reading.0) + after.get(offset) - before.get(offset));
        checks.push(Check {
            new: changed(Setting::TemperatureAlarm(sensor))
                || changed(Setting::TemperatureAlarmLimit(sensor))
                || changed(offset),
            now: reading.is_none_or(|reading| reading > limit),
            said: said.temperature(sensor.index()),
            risk: AlarmRisk::Temperature {
                sensor,
                reading,
                limit,
            },
        });
    }
    if on(Setting::FlowAlarm) {
        let limit = after.get(Setting::FlowAlarmLimit);
        let reading =
            status.map(|status| moved_flow(before, after, status.flow_decilitres_per_hour));
        checks.push(Check {
            new: changed(Setting::FlowAlarm)
                || changed(Setting::FlowAlarmLimit)
                || changed(Setting::FlowPulsesPerLitre)
                || changed(Setting::FlowCorrection),
            now: reading.is_none_or(|reading| reading < limit),
            said: said.flow(),
            risk: AlarmRisk::Flow {
                reading: reading.unwrap_or(0),
                limit,
            },
        });
    }
    for fan in Fan::all() {
        if !on(Setting::FanSpeedAlarm(fan)) {
            continue;
        }
        let read = status.map(|status| &status.fans[fan.index()]);
        let still = read.is_some_and(|read| {
            read.power_centipercent == 0 && read.rpm == 0 && output_differs(before, after, fan)
        });
        checks.push(Check {
            new: changed(Setting::FanSpeedAlarm(fan)) || still,
            now: still || read.is_none_or(|read| read.no_speed),
            said: said.fan(fan.index()),
            risk: if still {
                AlarmRisk::FanStill(fan)
            } else {
                AlarmRisk::Fan(fan)
            },
        });
    }
    checks
}

pub fn alarms_raised_at_once(
    before: &Settings,
    after: &Settings,
    status: Option<&Status>,
) -> Vec<AlarmRisk> {
    let mode = after.get(Setting::SignalOutput);
    if !matches!(mode, PULSE | ON_DURING_ALARM | OFF_DURING_ALARM) {
        return Vec::new();
    }
    let checks_now = checks(before, before, status);
    let checks_after = checks(before, after, status);
    let raised_now = checks_now
        .iter()
        .filter(|check| check.now || check.said)
        .count();
    let raised = checks_after
        .iter()
        .filter(|check| check.now || (!check.new && check.said))
        .count();
    let mode_changed = before.get(Setting::SignalOutput) != mode;

    let mut risks = Vec::new();
    if mode == OFF_DURING_ALARM {
        if raised == 0 && (mode_changed || raised_now > 0) {
            risks.push(AlarmRisk::OnNow);
        } else if raised > 0 && mode_changed {
            risks.push(AlarmRisk::OnOnceClear { raised });
        }
    } else if mode_changed && raised > 0 {
        risks.push(AlarmRisk::Acts { mode, raised });
    }
    let mut new_raised = checks_after
        .iter()
        .filter(|check| check.new && check.now)
        .map(|check| check.risk)
        .peekable();
    if status.is_some() {
        risks.extend(new_raised);
    } else if raised_now + raised > 0 && (!risks.is_empty() || new_raised.peek().is_some()) {
        risks.insert(0, AlarmRisk::NoReading);
    }
    risks
}

#[cfg(test)]
mod tests {
    use super::super::status::{Alarms, Temperature};
    use super::super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
    use super::*;
    use crate::checksum::seal_report;

    fn blank() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn sensor(number: usize) -> TemperatureSensor {
        TemperatureSensor::from_number(number).unwrap()
    }

    #[test]
    fn a_speed_alarm_covers_every_link_but_only_its_own_chain() {
        let [first, middle, last, other] = [1, 2, 3, 4].map(|n| Fan::from_number(n).unwrap());
        let mut before = blank();
        before.set_mode(first, FanMode::Follows(middle)).unwrap();
        before.set_mode(middle, FanMode::Follows(last)).unwrap();
        before.set(Setting::FanSpeedAlarm(first), 1).unwrap();
        before.set(Setting::SignalOutput, PULSE).unwrap();
        let stopped = Status::default();
        let mut running = stopped.clone();
        running.fans[first.index()].rpm = 500;
        let mut unrelated = before.clone();
        unrelated.set(Setting::PowerPreset(other), 5000).unwrap();
        assert!(!alarm_settings_differ(&before, &unrelated));
        assert_eq!(
            alarms_raised_at_once(&before, &unrelated, Some(&stopped)),
            []
        );

        let mut relinked = before.clone();
        relinked.set_mode(middle, FanMode::Follows(other)).unwrap();
        let mut changed = before.clone();
        changed.set(Setting::PowerPreset(last), 5000).unwrap();
        for after in [relinked, changed] {
            assert!(alarm_settings_differ(&before, &after));
            assert_eq!(
                alarms_raised_at_once(&before, &after, Some(&stopped)),
                [AlarmRisk::FanStill(first)]
            );
            assert_eq!(alarms_raised_at_once(&before, &after, Some(&running)), []);
        }
    }

    #[test]
    fn a_full_chain_can_be_unchanged_but_an_unresolved_chain_cannot_be_trusted() {
        use super::super::setting::Layout;

        let mut chain = blank();
        let first = Fan::from_number(1).unwrap();
        let mut last = first;
        for next in Fan::all().skip(1) {
            chain.set_mode(last, FanMode::Follows(next)).unwrap();
            last = next;
        }
        assert!(!output_differs(&chain, &chain, first));
        let mut changed = chain.clone();
        changed.set(Setting::PowerPreset(last), 5000).unwrap();
        assert!(output_differs(&chain, &changed, first));
        chain.set_mode(last, FanMode::Follows(first)).unwrap();
        assert!(output_differs(&chain, &chain, first));

        let Layout::U8(offset) = Setting::Mode(last).layout() else {
            unreachable!()
        };
        let mut report = chain.as_report().to_vec();
        report[offset] = 255;
        seal_report(&mut report);
        let unknown = Settings::from_report(&report).unwrap();
        assert!(output_differs(&unknown, &unknown, first));
    }

    #[test]
    fn an_alarm_change_that_would_act_on_the_signal_output_at_once_is_found() {
        let fan8 = Fan::from_number(8).unwrap();
        let mut before = blank();
        for number in 1..=4 {
            before
                .set(Setting::TemperatureAlarmLimit(sensor(number)), 4000)
                .unwrap();
        }
        before.set(Setting::FlowAlarmLimit, 450).unwrap();
        before.set(Setting::FlowPulsesPerLitre, 169).unwrap();
        let mut status = Status {
            temperatures: [Some(Temperature(3000)), None, None, None],
            flow_decilitres_per_hour: 2065,
            ..Status::default()
        };
        status.fans[fan8.index()].no_speed = true;
        let read = Some(&status);

        let mut after = before.clone();
        for alarm in [
            Setting::TemperatureAlarm(sensor(1)),
            Setting::TemperatureAlarm(sensor(2)),
            Setting::FlowAlarm,
            Setting::FanSpeedAlarm(fan8),
        ] {
            after.set(alarm, 1).unwrap();
        }
        assert!(alarm_settings_differ(&before, &after));
        assert!(
            alarms_raised_at_once(&before, &after, read).is_empty(),
            "speed signal: nothing acts"
        );

        after.set(Setting::SignalOutput, PULSE).unwrap();
        assert_eq!(
            alarms_raised_at_once(&before, &after, read),
            [
                AlarmRisk::Acts {
                    mode: PULSE,
                    raised: 2
                },
                AlarmRisk::Temperature {
                    sensor: sensor(2),
                    reading: None,
                    limit: 4000
                },
                AlarmRisk::Fan(fan8),
            ]
        );
        assert_eq!(
            alarms_raised_at_once(&before, &after, None),
            [
                AlarmRisk::NoReading,
                AlarmRisk::Acts {
                    mode: PULSE,
                    raised: 4
                },
            ],
            "with no report every alarm switched on counts as raised"
        );

        let mut moved = after.clone();
        moved
            .set(Setting::TemperatureOffset(sensor(1)), 1500)
            .unwrap();
        moved.set(Setting::TemperatureAlarm(sensor(2)), 0).unwrap();
        moved.set(Setting::FanSpeedAlarm(fan8), 0).unwrap();
        moved.set(Setting::SignalOutput, ON_DURING_ALARM).unwrap();
        assert_eq!(
            alarms_raised_at_once(&after, &moved, read),
            [
                AlarmRisk::Acts {
                    mode: ON_DURING_ALARM,
                    raised: 1
                },
                AlarmRisk::Temperature {
                    sensor: sensor(1),
                    reading: Some(4500),
                    limit: 4000
                },
            ]
        );

        let mut kept = moved.clone();
        kept.set(Setting::TemperatureOffset(sensor(1)), 0).unwrap();
        assert_eq!(
            alarms_raised_at_once(&moved, &kept, read),
            [],
            "an offset taken back raises nothing"
        );
        let said = Status {
            alarms_now: Alarms(1 << 12),
            ..status.clone()
        };
        let mut pulse = kept.clone();
        pulse.set(Setting::SignalOutput, PULSE).unwrap();
        assert_eq!(
            alarms_raised_at_once(&kept, &pulse, Some(&said)),
            [AlarmRisk::Acts {
                mode: PULSE,
                raised: 1
            }],
            "an alarm the device says is raised counts while it is left as it is"
        );

        let mut off_during = blank();
        off_during
            .set(Setting::SignalOutput, OFF_DURING_ALARM)
            .unwrap();
        assert_eq!(
            alarms_raised_at_once(&blank(), &off_during, read),
            [AlarmRisk::OnNow]
        );
        let mut raised = off_during.clone();
        raised.set(Setting::TemperatureAlarm(sensor(3)), 1).unwrap();
        let sensor3 = AlarmRisk::Temperature {
            sensor: sensor(3),
            reading: None,
            limit: 0,
        };
        assert_eq!(alarms_raised_at_once(&off_during, &raised, read), [sensor3]);
        assert_eq!(
            alarms_raised_at_once(&raised, &off_during, read),
            [AlarmRisk::OnNow],
            "the last raised alarm switched off closes the contact"
        );
        assert_eq!(
            alarms_raised_at_once(&blank(), &raised, read),
            [AlarmRisk::OnOnceClear { raised: 1 }, sensor3]
        );

        let mut limit = pulse.clone();
        limit.set(Setting::FlowAlarmLimit, 3000).unwrap();
        assert!(alarm_settings_differ(&pulse, &limit));
        assert_eq!(
            alarms_raised_at_once(&pulse, &limit, read),
            [AlarmRisk::Flow {
                reading: 2065,
                limit: 3000
            }]
        );
        let mut recalibrated = pulse.clone();
        recalibrated.set(Setting::FlowPulsesPerLitre, 1000).unwrap();
        assert!(alarm_settings_differ(&pulse, &recalibrated));
        assert_eq!(
            alarms_raised_at_once(&pulse, &recalibrated, read),
            [AlarmRisk::Flow {
                reading: 348,
                limit: 450
            }]
        );

        let mut watched = pulse.clone();
        watched.set(Setting::FanSpeedAlarm(fan8), 1).unwrap();
        let mut powered = watched.clone();
        powered.set(Setting::PowerPreset(fan8), 5000).unwrap();
        assert!(alarm_settings_differ(&watched, &powered));
        let mut still = status.clone();
        still.fans[fan8.index()].no_speed = false;
        assert_eq!(
            alarms_raised_at_once(&watched, &powered, Some(&still)),
            [AlarmRisk::FanStill(fan8)],
            "a fan at 0 % shows no speed mark, so new power to it counts as raised"
        );
        still.fans[fan8.index()].power_centipercent = 3000;
        still.fans[fan8.index()].rpm = 900;
        assert_eq!(alarms_raised_at_once(&watched, &powered, Some(&still)), []);
    }
}
