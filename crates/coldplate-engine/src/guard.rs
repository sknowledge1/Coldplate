use coldplate_ipc::i18n::trf;
use coldplate_ipc::{PumpFloor, is_pump};
use coldplate_proto::octo::{
    CurvePoint, Fan, FanMode, NameSlot, Names, OVERRIDE_CHANNELS, Override, Setting, Settings,
    Status,
};

use crate::state::DeviceSeen;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub restarted: bool,
    pub other_settings: bool,
    pub firmware_changed: Option<(u16, u16)>,
}

const LEAP: u32 = 100;
const ONE_PERCENT: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    starts: u32,
    uptime: u32,
    restarted: bool,
    other_settings: bool,
}

impl Held {
    pub fn settled(self) -> bool {
        !self.restarted && !self.other_settings
    }
}

pub fn look(
    last: &mut Option<DeviceSeen>,
    pending: &mut Option<Held>,
    status: &Status,
    written: &dyn Fn(u16) -> bool,
) -> Option<(Seen, bool)> {
    let checksum = status.settings_checksum;
    let uptime = status.uptime_deciseconds;
    let seen = match last {
        Some(last) => {
            let restarted = status.starts != last.starts || uptime < last.uptime;
            let other_settings = checksum != last.checksum && (restarted || !written(checksum));
            let firmware_changed = (last.firmware != 0 && last.firmware != status.firmware)
                .then_some((last.firmware, status.firmware));
            Seen {
                restarted,
                other_settings,
                firmware_changed,
            }
        }
        None => Seen::default(),
    };
    let follows = pending.take().filter(|held| {
        held.starts == status.starts
            && (held.uptime..=held.uptime.saturating_add(LEAP)).contains(&uptime)
    });
    let held = Held {
        starts: status.starts,
        uptime,
        restarted: seen.restarted,
        other_settings: seen.other_settings,
    };
    let confirmed = follows.is_some_and(|before| {
        if seen.restarted {
            before.restarted
        } else {
            before.other_settings
        }
    });
    if (seen.restarted || seen.other_settings) && !confirmed {
        *pending = Some(held);
        return None;
    }
    *pending = Some(Held {
        restarted: false,
        other_settings: false,
        ..held
    });
    let worth_keeping = last.as_ref().is_none_or(|last| {
        last.starts != status.starts
            || last.checksum != checksum
            || last.firmware != status.firmware
    });
    let before = last.take();
    let last_kept = before.as_ref().is_some_and(|before| before.last_kept);
    let uptime = match (&before, follows) {
        (None, _) => uptime,
        (Some(_), Some(follows)) if seen.restarted => follows.uptime,
        (Some(before), Some(follows)) => before.uptime.max(follows.uptime),
        (Some(before), None) => before.uptime,
    };
    *last = Some(DeviceSeen {
        starts: status.starts,
        uptime,
        checksum,
        firmware: status.firmware,
        notice: before.and_then(|before| before.notice),
        last_kept,
    });
    Some((seen, worth_keeping))
}

pub fn leader(settings: &Settings, fan: Fan) -> Option<(Fan, FanMode)> {
    let mut fan = fan;
    for _ in 0..=Fan::COUNT {
        match settings.mode(fan) {
            FanMode::Follows(leader) => fan = leader,
            mode => return Some((fan, mode)),
        }
    }
    None
}

pub fn holding(settings: &Settings, fan: Fan, offset: i16) -> Option<(i16, i32)> {
    let get = |key| settings.get(key);
    let low = get(Setting::MinimumPower(fan));
    let high = get(Setting::MaximumPower(fan));
    if !(0..=10_000).contains(&low) || !(low..=10_000).contains(&high) {
        return None;
    }
    let (input, asked) = match settings.mode(fan) {
        FanMode::Curve => {
            let mut previous = None;
            let mut peak = None;
            for point in CurvePoint::all() {
                let temperature = get(Setting::CurveTemperature(fan, point));
                let power = get(Setting::CurvePower(fan, point));
                if previous.is_some_and(|last| temperature <= last)
                    || !(0..=10_000).contains(&power)
                {
                    return None;
                }
                previous = Some(temperature);
                if peak.is_none_or(|(_, max)| power >= max) {
                    peak = Some((temperature, power));
                }
            }
            let (temperature, power) = peak?;
            if temperature < get(Setting::StartupTemperature(fan)) || power == 0 {
                return None;
            }
            (temperature, power)
        }
        FanMode::TargetTemperature => {
            let p = get(Setting::FactorP(fan));
            let i = get(Setting::FactorI(fan));
            if p == 0 && i == 0 {
                return None;
            }
            let target = get(Setting::TargetTemperature(fan));
            let limit = i32::from(coldplate_proto::octo::SOFTWARE_SENSOR_LIMIT);
            let error = (limit - target + i32::from(offset))
                .min(limit - target)
                .min(134_217_727 / p.max(1))
                .min((i32::MAX - 10_000 * 131_072) / i.max(1))
                .min(10_000.max((2_560_000 + p.max(1) - 1) / p.max(1)));
            if error <= 0
                || error < get(Setting::Hysteresis(fan))
                || (i == 0 && error * p < 2_560_000)
            {
                return None;
            }
            (target + error, 10_000)
        }
        _ => return None,
    };
    let raw = i16::try_from(input - i32::from(offset)).ok()?;
    if raw.unsigned_abs() > coldplate_proto::octo::SOFTWARE_SENSOR_LIMIT as u16 {
        return None;
    }
    Some((raw, low + asked * (high - low) / 10_000))
}

pub fn lowest_output(settings: &Settings, fan: Fan) -> i32 {
    lowest_under(settings, fan, &[Override::NONE; OVERRIDE_CHANNELS])
}

fn lowest_under(settings: &Settings, fan: Fan, held: &[Override; OVERRIDE_CHANNELS]) -> i32 {
    match leader(settings, fan) {
        Some((fan, FanMode::PowerPreset)) => {
            let over = &held[fan.index()];
            let preset = settings.get(Setting::PowerPreset(fan));
            overridden(preset + i32::from(over.input_offset), over)
        }
        Some((fan, mode @ (FanMode::TargetTemperature | FanMode::Curve))) => {
            lowest_controlled(settings, fan, mode, &held[fan.index()])
        }
        _ => 0,
    }
}

fn overridden(asked: i32, over: &Override) -> i32 {
    if *over == Override::NONE {
        return asked;
    }
    let raised = (asked + i32::from(over.output_offset)).clamp(0, 10_000);
    (raised * i32::from(over.output_scale) / 1000).clamp(0, 10_000)
}

pub fn least_output(settings: &Settings, fan: Fan) -> i32 {
    least_under(settings, fan, &[Override::NONE; OVERRIDE_CHANNELS])
}

fn least_under(settings: &Settings, fan: Fan, held: &[Override; OVERRIDE_CHANNELS]) -> i32 {
    let lowest = lowest_under(settings, fan, held);
    match leader(settings, fan) {
        Some((fan, FanMode::Curve)) if settings.get(Setting::HoldMinimumPower(fan)) == 0 => 0,
        Some((fan, FanMode::Curve)) => lowest.min(settings.get(Setting::MinimumPower(fan))),
        _ => lowest,
    }
}

pub fn can_stop(settings: &Settings, fan: Fan) -> bool {
    matches!(leader(settings, fan), Some((_, mode)) if !matches!(mode, FanMode::Unknown(_)))
        && least_output(settings, fan) == 0
}

pub fn lowered(now: &Settings, kept: &Settings, fan: Fan) -> Option<(i32, i32)> {
    lowered_under(now, kept, fan, &[Override::NONE; OVERRIDE_CHANNELS])
}

fn lowered_under(
    now: &Settings,
    kept: &Settings,
    fan: Fan,
    held: &[Override; OVERRIDE_CHANNELS],
) -> Option<(i32, i32)> {
    [
        (least_under(now, fan, held), least_under(kept, fan, held)),
        (lowest_under(now, fan, held), lowest_under(kept, fan, held)),
    ]
    .into_iter()
    .find(|(now, kept)| now < kept)
}

pub fn import_floors(
    now: &Settings,
    backup: &Settings,
    held: &[Override; OVERRIDE_CHANNELS],
) -> Vec<PumpFloor> {
    Fan::all()
        .filter_map(|fan| {
            let (lowest, kept) = [
                lowered_under(backup, now, fan, held),
                lowered(backup, now, fan),
            ]
            .into_iter()
            .flatten()
            .min_by_key(|(lowest, _)| *lowest)?;
            Some(PumpFloor {
                fan: fan.number() as u8,
                lowest,
                kept,
            })
        })
        .collect()
}

pub fn highest_output(settings: &Settings, fan: Fan) -> i32 {
    highest_under(settings, fan, &[Override::NONE; OVERRIDE_CHANNELS])
}

fn highest_under(settings: &Settings, fan: Fan, held: &[Override; OVERRIDE_CHANNELS]) -> i32 {
    let Some((fan, mode)) = leader(settings, fan) else {
        return 10_000;
    };
    let over = &held[fan.index()];
    let get = |setting: Setting| settings.get(setting);
    let (minimum, maximum) = (
        get(Setting::MinimumPower(fan)),
        get(Setting::MaximumPower(fan)),
    );
    let fallback = get(Setting::FallbackPower(fan));
    match mode {
        FanMode::PowerPreset => overridden(
            get(Setting::PowerPreset(fan)) + i32::from(over.input_offset),
            over,
        ),
        FanMode::TargetTemperature => maximum.max(minimum).max(fallback),
        FanMode::Curve => {
            let peak = CurvePoint::all()
                .map(|point| get(Setting::CurvePower(fan, point)))
                .max()
                .unwrap_or(10_000);
            let peak = overridden(peak, over);
            (minimum + peak * (maximum - minimum) / 10_000)
                .max(minimum)
                .max(fallback)
        }
        FanMode::Follows(_) | FanMode::Unknown(_) => 10_000,
    }
}

pub fn top_lowered(
    now: &Settings,
    kept: &Settings,
    fan: Fan,
    held: &[[Override; OVERRIDE_CHANNELS]],
) -> Option<PumpFloor> {
    held.iter()
        .chain([&[Override::NONE; OVERRIDE_CHANNELS]])
        .map(|held| {
            (
                highest_under(now, fan, held),
                highest_under(kept, fan, held),
            )
        })
        .filter(|(lowest, kept)| lowest < kept)
        .min_by_key(|(lowest, _)| *lowest)
        .map(|(lowest, kept)| PumpFloor {
            fan: fan.number() as u8,
            lowest,
            kept,
        })
}

pub fn power_span(settings: &Settings, fan: Fan) -> String {
    let percent = |raw: i32| (f64::from(raw) / 100.0).round() as i32;
    let (low, high) = (
        percent(lowest_output(settings, fan)),
        percent(highest_output(settings, fan)),
    );
    if low == high {
        format!("{low} %")
    } else {
        // i18n: a range of powers in percent, such as "20 to 95 %"
        trf("{0} to {1} %", &[&low, &high])
    }
}

pub fn never_slower(
    now: &Settings,
    next: &Settings,
    fan: Fan,
    parts: &dyn Fn(Fan) -> Vec<Setting>,
    overrides: &dyn Fn(Fan) -> bool,
) -> bool {
    let (Some((before, _)), Some((after, _))) = (leader(now, fan), leader(next, fan)) else {
        return false;
    };
    if !overrides(before)
        && !overrides(after)
        && lowest_output(next, fan) >= highest_output(now, fan)
    {
        return true;
    }
    before == after
        && parts(before)
            .into_iter()
            .all(|setting| now.get(setting) == next.get(setting))
}

pub fn unseen_floor(shown: &[PumpFloor], floors: &[PumpFloor]) -> bool {
    floors.iter().any(|floor| {
        shown
            .iter()
            .find(|one| one.fan == floor.fan)
            .is_none_or(|one| floor.lowest + ONE_PERCENT < one.lowest)
    })
}

fn lowest_controlled(settings: &Settings, fan: Fan, mode: FanMode, over: &Override) -> i32 {
    let get = |setting: Setting| settings.get(setting);
    let (minimum, maximum) = (
        get(Setting::MinimumPower(fan)),
        get(Setting::MaximumPower(fan)),
    );
    let asked = if mode == FanMode::TargetTemperature {
        0
    } else {
        CurvePoint::all()
            .map(|point| get(Setting::CurvePower(fan, point)))
            .min()
            .unwrap_or(0)
    };
    let asked = overridden(asked, over);
    let fitted = |controller: i32| {
        let spread = i64::from(controller) * i64::from(maximum - minimum) / 10_000;
        minimum.saturating_add(i32::try_from(spread).unwrap_or(i32::MAX))
    };
    let least = if asked > 0 {
        fitted(asked)
    } else if get(Setting::HoldMinimumPower(fan)) != 0 {
        minimum
    } else {
        0
    };
    least
        .min(fitted(10_000))
        .min(get(Setting::FallbackPower(fan)))
}

pub fn pump_floors(
    now: &Settings,
    profile: &Settings,
    names: &Names,
    marks: &dyn Fn(u8) -> Option<bool>,
) -> Vec<PumpFloor> {
    Fan::all()
        .filter(|fan| {
            let number = fan.number() as u8;
            is_pump(marks(number), &names.get(NameSlot::Fan(*fan)))
        })
        .filter_map(|fan| {
            let (lowest, kept) = lowered(now, profile, fan)?;
            Some(PumpFloor {
                fan: fan.number() as u8,
                lowest,
                kept,
            })
        })
        .collect()
}

pub fn lowered_power(floors: &[PumpFloor], names: &Names) -> Vec<String> {
    let percent = |raw: i32| format!("{:.0} %", f64::from(raw) / 100.0);
    floors
        .iter()
        .filter_map(|floor| {
            let fan = Fan::from_number(usize::from(floor.fan))?;
            // i18n: {0} is the name of a fan or the pump; {1} and {2} are powers in percent: the least the backup lets it get, and the least it gets now
            Some(trf(
                "{0}: can go down to {1} (now at least {2})",
                &[
                    &names.get(NameSlot::Fan(fan)),
                    &percent(floor.lowest),
                    &percent(floor.kept),
                ],
            ))
        })
        .collect()
}

pub fn known_or_pump(marks: &[Option<bool>], names: Option<&Names>, fan: Fan) -> bool {
    match names {
        Some(names) if !marks.is_empty() => is_pump(
            marks.get(fan.index()).copied().flatten(),
            &names.get(NameSlot::Fan(fan)),
        ),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    };

    use super::*;

    fn blank() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        Settings::from_report(&report).unwrap()
    }

    fn pump() -> Fan {
        Fan::from_number(7).unwrap()
    }

    #[test]
    fn a_holding_temperature_has_to_start_the_controller_and_reach_its_peak() {
        let mut s = pump_on_old_curve();
        let f = pump();
        assert_eq!(holding(&s, f, 100), Some((4395, 9030)));
        s.set(Setting::StartupTemperature(f), 5000).unwrap();
        assert_eq!(holding(&s, f, 0), None);
        s.set_mode(f, FanMode::TargetTemperature).unwrap();
        assert_eq!(holding(&s, f, 0), None);
        s.set(Setting::FactorP(f), 30_000).unwrap();
        s.set(Setting::FactorI(f), 30_000).unwrap();
        s.set(Setting::TargetTemperature(f), 3_000).unwrap();
        assert_eq!(holding(&s, f, -100), Some((7573, 10_000)));
        s.set(Setting::FactorP(f), 0).unwrap();
        assert!(holding(&s, f, 0).is_some());
        s.set(Setting::MaximumPower(f), 200).unwrap();
        assert_eq!(holding(&s, f, 0), None);
        s.set_mode(f, FanMode::PowerPreset).unwrap();
        assert_eq!(holding(&s, f, 0), None);
    }

    fn pump_on_old_curve() -> Settings {
        let mut settings = blank();
        let fan = pump();
        settings.set_mode(fan, FanMode::Curve).unwrap();
        for (setting, value) in [
            (Setting::MinimumPower(fan), 300),
            (Setting::MaximumPower(fan), 10_000),
            (Setting::FallbackPower(fan), 10_000),
        ] {
            settings.set(setting, value).unwrap();
        }
        for point in CurvePoint::all() {
            let at = point.index() as i32;
            settings
                .set(Setting::CurveTemperature(fan, point), 1000 + 233 * at)
                .unwrap();
            settings
                .set(Setting::CurvePower(fan, point), 500 + 8500 * at / 15)
                .unwrap();
        }
        settings
    }

    #[test]
    fn a_preset_gives_itself_and_a_controller_its_least_between_the_limits() {
        let mut settings = pump_on_old_curve();
        let fan = pump();
        assert_eq!(lowest_output(&settings, fan), 300 + 500 * 9700 / 10_000);
        settings.set(Setting::FallbackPower(fan), 400).unwrap();
        assert_eq!(lowest_output(&settings, fan), 400);
        settings.set(Setting::FallbackPower(fan), 10_000).unwrap();
        settings
            .set(Setting::CurvePower(fan, CurvePoint::new(0).unwrap()), 0)
            .unwrap();
        assert_eq!(lowest_output(&settings, fan), 0);
        settings.set(Setting::HoldMinimumPower(fan), 1).unwrap();
        assert_eq!(lowest_output(&settings, fan), 300);
        settings.set_mode(fan, FanMode::TargetTemperature).unwrap();
        settings.set(Setting::MinimumPower(fan), 2000).unwrap();
        assert_eq!(lowest_output(&settings, fan), 2000);
        settings.set_mode(fan, FanMode::PowerPreset).unwrap();
        settings.set(Setting::PowerPreset(fan), 3000).unwrap();
        assert_eq!(lowest_output(&settings, fan), 3000);
        settings.set_mode(fan, FanMode::TargetTemperature).unwrap();
        settings.set(Setting::MaximumPower(fan), 1000).unwrap();
        assert_eq!(lowest_output(&settings, fan), 1000);
    }

    #[test]
    fn a_curve_waiting_for_its_startup_temperature_counts_as_0_or_its_held_minimum() {
        let mut settings = pump_on_old_curve();
        let fan3 = Fan::from_number(3).unwrap();
        settings.set_mode(fan3, FanMode::Follows(pump())).unwrap();
        assert_eq!(least_output(&settings, pump()), 0);
        assert_eq!(least_output(&settings, fan3), 0);
        assert!(can_stop(&settings, pump()) && can_stop(&settings, fan3));

        settings.set(Setting::HoldMinimumPower(pump()), 1).unwrap();
        assert_eq!(least_output(&settings, pump()), 300);
        assert!(!can_stop(&settings, fan3));
        settings.set(Setting::MinimumPower(pump()), 0).unwrap();
        assert!(can_stop(&settings, pump()));

        let mut preset = pump_on_old_curve();
        preset.set_mode(pump(), FanMode::PowerPreset).unwrap();
        preset.set(Setting::PowerPreset(pump()), 3000).unwrap();
        assert!(!can_stop(&preset, pump()));
        let waiting = pump_on_old_curve();
        let mut held = waiting.clone();
        held.set(Setting::HoldMinimumPower(pump()), 1).unwrap();
        assert_eq!(
            pump_floors(&waiting, &held, &names("Pump"), &|_| None),
            [PumpFloor {
                fan: 7,
                lowest: 0,
                kept: 300,
            }]
        );
        assert!(pump_floors(&held, &waiting, &names("Pump"), &|_| None).is_empty());
    }

    #[test]
    fn an_override_left_on_an_output_counts_in_what_a_backup_lowers() {
        let mut now = pump_on_old_curve();
        for (setting, value) in [
            (Setting::MinimumPower(pump()), 5000),
            (Setting::HoldMinimumPower(pump()), 1),
            (Setting::CurvePower(pump(), CurvePoint::new(0).unwrap()), 0),
        ] {
            now.set(setting, value).unwrap();
        }
        let mut preset = now.clone();
        preset.set_mode(pump(), FanMode::PowerPreset).unwrap();
        preset.set(Setting::PowerPreset(pump()), 5500).unwrap();
        let given = |now: &Settings, backup: &Settings, over: Override| {
            let mut held = [Override::NONE; OVERRIDE_CHANNELS];
            held[pump().index()] = over;
            lowered_power(&import_floors(now, backup, &held), &names("Pump"))
        };
        let colder = Override {
            input_offset: -1000,
            ..Override::NONE
        };
        let less = Override {
            output_scale: 500,
            ..Override::NONE
        };
        assert!(given(&now, &preset, Override::NONE).is_empty());
        assert_eq!(
            given(&now, &preset, colder),
            ["Pump: can go down to 45 % (now at least 50 %)"]
        );
        assert_eq!(
            given(&now, &preset, less),
            ["Pump: can go down to 28 % (now at least 50 %)"]
        );
        for over in [colder, less] {
            assert!(given(&preset, &preset, over).is_empty());
            assert!(given(&now, &now, over).is_empty());
        }
        let raised = Override {
            output_offset: 3000,
            ..Override::NONE
        };
        let mut stopped = preset.clone();
        stopped.set(Setting::PowerPreset(pump()), 0).unwrap();
        for (over, least) in [(Override::NONE, 55), (raised, 55), (colder, 45)] {
            assert_eq!(
                given(&preset, &stopped, over),
                [format!("Pump: can go down to 0 % (now at least {least} %)")]
            );
        }
        let mut waiting = now.clone();
        waiting.set(Setting::HoldMinimumPower(pump()), 0).unwrap();
        waiting
            .set(
                Setting::CurvePower(pump(), CurvePoint::new(0).unwrap()),
                100,
            )
            .unwrap();
        for (over, least) in [(Override::NONE, 55), (colder, 45)] {
            assert_eq!(
                given(&preset, &waiting, over),
                [format!("Pump: can go down to 0 % (now at least {least} %)")]
            );
        }
        let floor = |fan, lowest| PumpFloor {
            fan,
            lowest,
            kept: 9000,
        };
        let shown = [floor(1, 4000)];
        assert!(!unseen_floor(&shown, &[floor(1, 3950)]));
        assert!(!unseen_floor(&shown, &[]));
        assert!(unseen_floor(&shown, &[floor(1, 3000)]));
        assert!(unseen_floor(&shown, &[floor(1, 4000), floor(7, 4000)]));
        let mut follower = preset.clone();
        let leader = Fan::from_number(3).unwrap();
        follower.set_mode(pump(), FanMode::Follows(leader)).unwrap();
        follower.set_mode(leader, FanMode::PowerPreset).unwrap();
        follower.set(Setting::PowerPreset(leader), 5500).unwrap();
        assert!(given(&now, &follower, colder).is_empty());
    }

    #[test]
    fn a_mode_from_a_newer_firmware_gives_no_floor() {
        const PUMP_MODE_BYTE: usize = 0x258;
        let mut report = pump_on_old_curve().as_report().to_vec();
        assert_eq!(report[PUMP_MODE_BYTE], 2);
        report[PUMP_MODE_BYTE] = 11;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        assert_eq!(settings.mode(pump()), FanMode::Unknown(11));
        assert_eq!(lowest_output(&settings, pump()), 0);
        assert!(!can_stop(&settings, pump()));
    }

    #[test]
    fn powers_out_of_range_give_a_floor_without_overflow() {
        const PUMP_MODE_BYTE: usize = 0x258;
        let mut report = vec![0xFF; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&[0, 2]);
        report[PUMP_MODE_BYTE] = 2;
        seal_report(&mut report);
        let mut settings = Settings::from_report(&report).unwrap();
        settings.set(Setting::MinimumPower(pump()), 0).unwrap();
        assert_eq!(lowest_output(&settings, pump()), 0xFFFF);
    }

    fn names(pump_name: &str) -> Names {
        let mut report = vec![0u8; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        seal_report(&mut report);
        let mut names = Names::from_report(&report).unwrap();
        names.set(NameSlot::Fan(pump()), pump_name).unwrap();
        names
    }

    #[test]
    fn a_pump_that_could_run_lower_than_its_profile_lets_it_is_found() {
        let mut profile = pump_on_old_curve();
        profile.set(Setting::MinimumPower(pump()), 2000).unwrap();
        let now = pump_on_old_curve();
        let unmarked = |_: u8| None;
        let floors = pump_floors(&now, &profile, &names("Pump"), &unmarked);
        assert_eq!(
            floors,
            [PumpFloor {
                fan: 7,
                lowest: 785,
                kept: 2000 + 500 * 8000 / 10_000,
            }]
        );
        assert!(pump_floors(&now, &profile, &names("Fan 7"), &unmarked).is_empty());
        let marked = |fan: u8| (fan == 7).then_some(true);
        assert_eq!(
            pump_floors(&now, &profile, &names("Fan 7"), &marked).len(),
            1
        );
        let unmarked_pump = |fan: u8| (fan == 7).then_some(false);
        assert!(pump_floors(&now, &profile, &names("Pump"), &unmarked_pump).is_empty());
    }

    fn status(starts: u32, uptime: u32, checksum: u16) -> Status {
        Status {
            starts,
            uptime_deciseconds: uptime,
            settings_checksum: checksum,
            ..Status::default()
        }
    }

    fn looked(
        last: &mut Option<DeviceSeen>,
        pending: &mut Option<Held>,
        status: &Status,
        ours: &dyn Fn(u16) -> bool,
    ) -> (Seen, bool) {
        look(last, pending, status, ours)
            .or_else(|| look(last, pending, status, ours))
            .unwrap()
    }

    #[test]
    fn a_restart_or_other_settings_count_only_when_two_reports_in_a_row_show_them() {
        let ours = |_: u16| false;
        let (mut last, mut pending) = (None, None);
        let mut look_at = |status: &Status| look(&mut last, &mut pending, status, &ours);
        assert_eq!(
            look_at(&status(4188, 1586, 0x3FF8)),
            Some((Seen::default(), true))
        );
        assert_eq!(look_at(&status(4189, 1596, 0x3FF8)), None);
        assert_eq!(
            look_at(&status(4188, 1606, 0x3FF8)),
            Some((Seen::default(), false))
        );
        assert_eq!(look_at(&status(4188, 1616, 0x2222)), None);
        assert_eq!(
            look_at(&status(4188, 1626, 0x3FF8)),
            Some((Seen::default(), false))
        );
        assert_eq!(look_at(&status(4189, 10, 0x3FF8)), None);
        let (seen, keep) = look_at(&status(4189, 20, 0x3FF8)).unwrap();
        assert!(seen.restarted && !seen.other_settings && keep);

        assert_eq!(
            look_at(&status(4189, 999_999, 0x3FF8)),
            Some((Seen::default(), false))
        );
        assert_eq!(
            look_at(&status(4189, 30, 0x3FF8)),
            Some((Seen::default(), false))
        );
        assert_eq!(look_at(&status(4189, 60, 0x2222)), None);
        let (seen, keep) = look_at(&status(4189, 70, 0x3333)).unwrap();
        assert!(seen.other_settings && !seen.restarted && keep);
        assert_eq!(look_at(&status(4189, 80, 0x4444)), None);
        assert_eq!(
            look_at(&status(4189, 90, 0x3333)),
            Some((Seen::default(), false))
        );
        assert_eq!(look_at(&status(4190, 5, 0x3333)), None);
        assert_eq!(look_at(&status(4189, 110, 0x5555)), None);
        assert_eq!(look_at(&status(4191, 5, 0x3333)), None);
        assert_eq!(
            look_at(&status(4189, 120, 0x3333)),
            Some((Seen::default(), false))
        );

        assert_eq!(
            look_at(&status(4189, 36_120, 0x3333)),
            Some((Seen::default(), false))
        );
        assert_eq!(
            look_at(&status(4189, 36_130, 0x3333)),
            Some((Seen::default(), false))
        );
        assert_eq!(look_at(&status(4189, 36_000, 0x3333)), None);
        let (seen, _) = look_at(&status(4189, 36_010, 0x3333)).unwrap();
        assert!(seen.restarted);
        for uptime in [36_020, 36_070, 36_030, 36_040] {
            assert_eq!(
                look_at(&status(4189, uptime, 0x3333)),
                Some((Seen::default(), false))
            );
        }
    }

    #[test]
    fn a_restart_and_settings_from_elsewhere_are_told_apart_from_coldplates_own_writes() {
        let ours = |checksum: u16| checksum == 0x1111;
        let (mut last, mut pending) = (None, None);
        let (seen, keep) = looked(&mut last, &mut pending, &status(4188, 1586, 0x3FF8), &ours);
        assert_eq!((seen, keep), (Seen::default(), true));
        let (seen, keep) = looked(&mut last, &mut pending, &status(4188, 1606, 0x1111), &ours);
        assert_eq!((seen, keep), (Seen::default(), true));
        let (seen, _) = looked(&mut last, &mut pending, &status(4188, 1616, 0x2222), &ours);
        assert!(seen.other_settings && !seen.restarted);
        let (seen, _) = looked(&mut last, &mut pending, &status(4189, 21, 0x2222), &ours);
        assert!(seen.restarted && !seen.other_settings);
        let (seen, _) = looked(&mut last, &mut pending, &status(4194, 10, 0x1111), &ours);
        assert!(seen.restarted && seen.other_settings);
        let (seen, _) = looked(&mut last, &mut pending, &status(4194, 5, 0x1111), &ours);
        assert!(seen.restarted && !seen.other_settings);
    }

    #[test]
    fn a_follower_counts_as_a_pump_until_names_and_pump_marks_are_known() {
        let mut report = vec![0u8; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        seal_report(&mut report);
        let mut names = Names::from_report(&report).unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        names.set(NameSlot::Fan(fan(7)), "Pump").unwrap();
        let mut marks = vec![None; Fan::COUNT];
        marks[fan(5).index()] = Some(true);

        assert!(known_or_pump(&[], Some(&names), fan(6)));
        assert!(known_or_pump(&marks, None, fan(6)));
        assert!(!known_or_pump(&marks, Some(&names), fan(6)));
        assert!(known_or_pump(&marks, Some(&names), fan(5)));
        assert!(known_or_pump(&marks, Some(&names), fan(7)));
    }
}
