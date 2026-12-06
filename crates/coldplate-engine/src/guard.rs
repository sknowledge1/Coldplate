use coldplate_ipc::i18n::trf;
use coldplate_ipc::{PumpFloor, is_pump};
use coldplate_proto::octo::{CurvePoint, Fan, FanMode, NameSlot, Names, Setting, Settings, Status};

use crate::state::DeviceSeen;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seen {
    pub restarted: bool,
    pub other_settings: bool,
    pub firmware_changed: Option<(u16, u16)>,
}

const LEAP: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    starts: u32,
    uptime: u32,
    restarted: bool,
    other_settings: bool,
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

pub fn lowest_output(settings: &Settings, fan: Fan) -> i32 {
    match leader(settings, fan) {
        Some((fan, FanMode::PowerPreset)) => settings.get(Setting::PowerPreset(fan)),
        Some((fan, mode @ (FanMode::TargetTemperature | FanMode::Curve))) => {
            lowest_controlled(settings, fan, mode)
        }
        _ => 0,
    }
}

pub fn least_output(settings: &Settings, fan: Fan) -> i32 {
    let lowest = lowest_output(settings, fan);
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
    [
        (least_output(now, fan), least_output(kept, fan)),
        (lowest_output(now, fan), lowest_output(kept, fan)),
    ]
    .into_iter()
    .find(|(now, kept)| now < kept)
}

fn lowest_controlled(settings: &Settings, fan: Fan, mode: FanMode) -> i32 {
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

pub fn lowered_power(now: &Settings, backup: &Settings, names: &Names) -> Vec<String> {
    let percent = |raw: i32| format!("{:.0} %", f64::from(raw) / 100.0);
    Fan::all()
        .filter_map(|fan| {
            let (after, before) = lowered(backup, now, fan)?;
            // i18n: {0} is the name of a fan or the pump; {1} and {2} are powers in percent: the least the backup lets it get, and the least it gets now
            Some(trf(
                "{0}: can go down to {1} (now at least {2})",
                &[
                    &names.get(NameSlot::Fan(fan)),
                    &percent(after),
                    &percent(before),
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
    fn a_follower_gets_what_its_leader_can_give() {
        let mut settings = pump_on_old_curve();
        let fan3 = Fan::from_number(3).unwrap();
        settings.set_mode(fan3, FanMode::Follows(pump())).unwrap();
        assert_eq!(
            lowest_output(&settings, fan3),
            lowest_output(&settings, pump())
        );
        settings.set_mode(pump(), FanMode::Follows(fan3)).unwrap();
        assert_eq!(lowest_output(&settings, fan3), 0);
    }

    #[test]
    fn a_curve_waiting_for_its_startup_temperature_counts_as_0_or_its_held_minimum() {
        let mut settings = pump_on_old_curve();
        let fan3 = Fan::from_number(3).unwrap();
        settings.set_mode(fan3, FanMode::Follows(pump())).unwrap();
        assert_eq!(lowest_output(&settings, pump()), 785);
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
        let floors = pump_floors(&waiting, &preset, &names("Pump"), &|_| None);
        assert_eq!(
            floors,
            [PumpFloor {
                fan: 7,
                lowest: 0,
                kept: 3000,
            }]
        );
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
        assert!(pump_floors(&profile, &profile, &names("Pump"), &unmarked).is_empty());
    }

    fn status(starts: u32, uptime: u32, checksum: u16) -> Status {
        Status {
            starts,
            uptime_deciseconds: uptime,
            settings_checksum: checksum,
            ..Status::default()
        }
    }

    fn on_firmware(firmware: u16, starts: u32, uptime: u32) -> Status {
        Status {
            firmware,
            ..status(starts, uptime, 0x1111)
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
        for uptime in [30, 40, 50] {
            assert_eq!(
                look_at(&status(4189, uptime, 0x3FF8)),
                Some((Seen::default(), false))
            );
        }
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
        assert_eq!(last.unwrap().starts, 4189);
    }

    #[test]
    fn a_changed_firmware_number_is_reported_and_kept_but_is_no_restart_by_itself() {
        let ours = |_: u16| false;
        let (mut last, mut pending) = (None, None);
        looked(&mut last, &mut pending, &on_firmware(0, 4188, 10), &ours);
        let (seen, keep) = looked(&mut last, &mut pending, &on_firmware(1020, 4188, 20), &ours);
        assert_eq!((seen, keep), (Seen::default(), true));
        assert_eq!(last.as_ref().unwrap().firmware, 1020);
        let (seen, keep) = looked(&mut last, &mut pending, &on_firmware(1020, 4188, 30), &ours);
        assert_eq!((seen, keep), (Seen::default(), false));
        let (seen, keep) = looked(&mut last, &mut pending, &on_firmware(1021, 4188, 40), &ours);
        assert_eq!(
            (seen, keep),
            (
                Seen {
                    firmware_changed: Some((1020, 1021)),
                    ..Seen::default()
                },
                true
            )
        );
        let (seen, _) = looked(&mut last, &mut pending, &on_firmware(1021, 4189, 5), &ours);
        assert!(seen.restarted && seen.firmware_changed.is_none());
    }

    #[test]
    fn a_restart_and_settings_from_elsewhere_are_told_apart_from_coldplates_own_writes() {
        let ours = |checksum: u16| checksum == 0x1111;
        let (mut last, mut pending) = (None, None);
        let (seen, keep) = looked(&mut last, &mut pending, &status(4188, 1586, 0x3FF8), &ours);
        assert_eq!((seen, keep), (Seen::default(), true));
        let (seen, keep) = looked(&mut last, &mut pending, &status(4188, 1596, 0x3FF8), &ours);
        assert_eq!((seen, keep), (Seen::default(), false));
        let (seen, keep) = looked(&mut last, &mut pending, &status(4188, 1596, 0x3FF8), &ours);
        assert_eq!((seen, keep), (Seen::default(), false));
        let (seen, keep) = looked(&mut last, &mut pending, &status(4188, 1606, 0x1111), &ours);
        assert_eq!((seen, keep), (Seen::default(), true));
        let (seen, _) = looked(&mut last, &mut pending, &status(4188, 1616, 0x2222), &ours);
        assert!(seen.other_settings && !seen.restarted);
        let (seen, _) = looked(&mut last, &mut pending, &status(4189, 21, 0x2222), &ours);
        assert!(seen.restarted && !seen.other_settings);
        let (seen, _) = looked(&mut last, &mut pending, &status(4192, 2990, 0x32E3), &ours);
        assert!(seen.restarted && seen.other_settings);
        looked(&mut last, &mut pending, &status(4192, 3000, 0x1111), &ours);
        let (seen, _) = looked(&mut last, &mut pending, &status(4193, 10, 0x2222), &ours);
        assert!(seen.restarted && seen.other_settings);
        let (seen, _) = looked(&mut last, &mut pending, &status(4194, 10, 0x1111), &ours);
        assert!(seen.restarted && seen.other_settings);
        let (seen, _) = looked(&mut last, &mut pending, &status(4194, 5, 0x1111), &ours);
        assert!(seen.restarted && !seen.other_settings);
        last.as_mut().unwrap().notice = Some(coldplate_ipc::ChangedNotice {
            restarted: true,
            profile: 1,
            differences: 3,
            pumps: Vec::new(),
            firmware: None,
        });
        looked(&mut last, &mut pending, &status(4194, 15, 0x1111), &ours);
        assert!(last.unwrap().notice.is_some());
    }

    #[test]
    fn a_backup_that_puts_a_preset_pump_on_a_low_curve_is_named() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[2] = 2;
        seal_report(&mut report);
        let mut now = Settings::from_report(&report).unwrap();
        let pump = Fan::from_number(7).unwrap();
        for settings in [&mut now] {
            settings.set(Setting::MinimumPower(pump), 300).unwrap();
            settings.set(Setting::MaximumPower(pump), 10_000).unwrap();
            settings.set(Setting::FallbackPower(pump), 10_000).unwrap();
            settings.set(Setting::PowerPreset(pump), 3000).unwrap();
            for point in CurvePoint::all() {
                settings.set(Setting::CurvePower(pump, point), 500).unwrap();
            }
        }
        let mut backup = now.clone();
        backup.set_mode(pump, FanMode::Curve).unwrap();
        let mut names = vec![0u8; NAMES_REPORT_LEN];
        names[0] = NAMES_REPORT_ID;
        seal_report(&mut names);
        let names = Names::from_report(&names).unwrap();

        assert!(lowered_power(&now, &now, &names).is_empty());
        let lines = lowered_power(&now, &backup, &names);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].ends_with("can go down to 0 % (now at least 30 %)"),
            "{lines:?}"
        );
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
