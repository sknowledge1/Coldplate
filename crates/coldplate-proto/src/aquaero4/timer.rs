use coldplate_i18n::{tr, trf};

use super::{Clock, DAY, LONGEST_SWITCHING, PERMANENT, SwitchTime, WEEK};

impl Clock {
    pub fn minutes_from(self, computer: Self) -> i64 {
        let seconds = |c: Self| {
            i64::from(c.weekday) * DAY
                + i64::from(c.hour) * 3600
                + i64::from(c.minute) * 60
                + i64::from(c.second)
        };
        let difference = seconds(self) - seconds(computer);
        ((difference + WEEK / 2).rem_euclid(WEEK) - WEEK / 2) / 60
    }

    pub fn same_minute(self, other: Self) -> bool {
        self.weekday == other.weekday && self.hour == other.hour && self.minute == other.minute
    }
}

fn day_name(day: u8) -> String {
    match day {
        0 => tr("Sunday"),
        1 => tr("Monday"),
        2 => tr("Tuesday"),
        3 => tr("Wednesday"),
        4 => tr("Thursday"),
        5 => tr("Friday"),
        6 => tr("Saturday"),
        7 => tr("Every day"),
        8 => tr("Monday to Friday"),
        9 => tr("Saturday and Sunday"),
        _ => trf("Unknown ({0})", &[&day]),
    }
}

pub fn clock(weekday: u8, hour: u8, minute: u8) -> String {
    trf(
        "{0} {1}",
        &[&day_name(weekday), &format!("{hour:02}:{minute:02}")],
    )
}

pub fn comparison(minutes: i64) -> String {
    if minutes == 0 {
        return tr("Same as this computer");
    }
    let total = minutes.unsigned_abs();
    let days = total / 1440;
    let hours = total / 60 % 24;
    let mins = total % 60;
    let elapsed = match (days, hours) {
        (0, 0) => trf("{0} min", &[&mins]),
        (0, _) => trf("{0} h {1} min", &[&hours, &mins]),
        _ => trf("{0} d {1} h {2} min", &[&days, &hours, &mins]),
    };
    if minutes < 0 {
        trf("{0} behind this computer", &[&elapsed])
    } else {
        trf("{0} ahead of this computer", &[&elapsed])
    }
}

pub fn keys(control: u8) -> String {
    match control {
        0 => tr("Not locked"),
        1 => tr("Locked"),
        _ => trf("Unknown ({0})", &[&control]),
    }
}

impl SwitchTime {
    pub fn fields(self) -> [u8; 5] {
        [self.hour, self.minute, self.second, self.day, self.duration]
    }
}

pub struct Row {
    pub name: String,
    pub when: String,
    pub duration: String,
}

pub fn rows(times: [[u8; 5]; 4]) -> Vec<Row> {
    if times.iter().all(|time| time[3] == 10) {
        return Vec::new();
    }
    [2, 3, 0, 1]
        .into_iter()
        .map(|index| {
            let [hour, minute, second, day, duration] = times[index];
            let number = index % 2 + 1;
            let name = if index >= 2 {
                trf("Switch on {0}", &[&number])
            } else {
                trf("Switch off {0}", &[&number])
            };
            if day == 10 {
                return Row {
                    name,
                    when: tr("Not used"),
                    duration: String::new(),
                };
            }
            let time = format!("{hour:02}:{minute:02}:{second:02}");
            let when = if day > 10 || hour > 23 || minute > 59 || second > 59 {
                // i18n: {0} is the day number, {1} the time as stored on the aquaero
                trf("Unknown (day {0}, {1})", &[&day, &time])
            } else {
                trf("{0} {1}", &[&day_name(day), &time])
            };
            let duration = match duration {
                0 => trf("Unknown ({0})", &[&duration]),
                1..=LONGEST_SWITCHING => trf("{0} s", &[&duration]),
                PERMANENT => tr("Permanently"),
                _ => trf("Permanently ({0})", &[&duration]),
            };
            Row {
                name,
                when,
                duration,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aquaero4::{Status, made_up};

    fn reported(bytes: [u8; 4]) -> Clock {
        let mut report = made_up(12345 << 16 | 1);
        report[0x171..0x175].copy_from_slice(&bytes);
        Status::parse(&report).unwrap().clock
    }

    #[test]
    fn compare_with_local_time_by_the_shorter_route_across_midnight_and_sunday() {
        let computer = reported([0, 1, 12, 0]);
        for (device, expected) in [
            ([0, 1, 12, 0], "Same as this computer"),
            ([0, 0, 13, 0], "Same as this computer"),
            ([0, 2, 11, 0], "Same as this computer"),
            ([0, 0, 12, 0], "1 min behind this computer"),
            ([0, 2, 12, 0], "1 min ahead of this computer"),
            ([23, 58, 12, 6], "3 min behind this computer"),
            ([22, 58, 12, 6], "1 h 3 min behind this computer"),
            ([1, 4, 12, 2], "2 d 1 h 3 min ahead of this computer"),
            ([23, 59, 12, 5], "1 d 0 h 2 min behind this computer"),
        ] {
            assert_eq!(
                comparison(reported(device).minutes_from(computer)),
                expected
            );
        }
        let late = reported([23, 59, 30, 6]);
        assert_eq!(
            clock(late.weekday, late.hour, late.minute),
            "Saturday 23:59"
        );
        assert_eq!(
            comparison(computer.minutes_from(late)),
            "1 min ahead of this computer"
        );
        assert_eq!(
            reported([0, 1, 0, 4]).minutes_from(reported([23, 59, 0, 3])),
            2
        );
    }

    #[test]
    fn days_and_durations_keep_unrecognised_values_visible() {
        let show = |time: [u8; 5]| {
            let mut report = made_up(12345 << 16 | 1);
            report[0x121..0x126].copy_from_slice(&time);
            let status = Status::parse(&report).unwrap();
            rows(status.switch_times.map(SwitchTime::fields)).remove(0)
        };
        for (day, expected) in [
            "Sunday 08:05:09",
            "Monday 08:05:09",
            "Tuesday 08:05:09",
            "Wednesday 08:05:09",
            "Thursday 08:05:09",
            "Friday 08:05:09",
            "Saturday 08:05:09",
            "Every day 08:05:09",
            "Monday to Friday 08:05:09",
            "Saturday and Sunday 08:05:09",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(show([8, 5, 9, day as u8, 10]).when, expected);
        }
        for (time, expected) in [
            ([8, 5, 9, 11, 1], "Unknown (day 11, 08:05:09)"),
            ([24, 5, 9, 0, 1], "Unknown (day 0, 24:05:09)"),
            ([8, 60, 9, 7, 1], "Unknown (day 7, 08:60:09)"),
            ([8, 5, 60, 8, 1], "Unknown (day 8, 08:05:60)"),
        ] {
            assert_eq!(show(time).when, expected);
        }
        for (seconds, expected) in [
            (0, "Unknown (0)"),
            (1, "1 s"),
            (240, "240 s"),
            (241, "Permanently (241)"),
            (254, "Permanently (254)"),
            (255, "Permanently"),
        ] {
            assert_eq!(show([8, 5, 9, 7, seconds]).duration, expected);
        }
    }

    #[test]
    fn only_the_two_known_key_states_get_names() {
        for (control, text) in ["Not locked", "Locked", "Unknown (2)", "Unknown (3)"]
            .into_iter()
            .enumerate()
        {
            let mut report = made_up(12345 << 16 | 1);
            report[0x175] = control as u8;
            assert_eq!(keys(Status::parse(&report).unwrap().device_control), text);
        }
    }
}
