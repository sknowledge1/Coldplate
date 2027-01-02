use coldplate_proto::aquaero::{Setting, Settings};

use super::actions::{NO_ACTION, setting};

pub const TIMER_COUNT: u8 = 16;

/// One field of a timer, counted from 1: "days", "time" or "action".
pub fn timer_field(number: u8, field: &str) -> Setting {
    setting(&format!("timer{number}.{field}"))
}

/// What deleting a timer writes. Its time stays stored.
pub fn timer_removal(number: u8) -> [(Setting, i32); 2] {
    [
        (timer_field(number, "days"), 0),
        (timer_field(number, "action"), NO_ACTION),
    ]
}

/// The timers with a day or an action, and any whose days cannot be read for sure.
pub fn stored_timers(settings: &Settings) -> Vec<u8> {
    (1..=TIMER_COUNT)
        .filter(|&number| {
            let days = timer_field(number, "days");
            settings.get(days) != 0
                || !settings.is_known(days)
                || settings.get(timer_field(number, "action")) != NO_ACTION
        })
        .collect()
}

/// Where a new timer goes: the first place not on the page, whatever is stored in it.
pub fn next_timer(shown: &[u8]) -> Option<u8> {
    (1..=TIMER_COUNT).find(|number| !shown.contains(number))
}

#[cfg(test)]
mod tests {
    use coldplate_proto::aquaero::Model;

    use super::super::actions::tests::{changed, recorded};
    use super::*;

    const SIX: Model = Model::Aquaero6;

    #[test]
    fn a_timer_writes_the_recorded_bytes_and_deleting_keeps_its_time() {
        let empty = recorded();
        assert!(stored_timers(&empty).is_empty());
        let write = |before: &Settings, changes: &[(Setting, i32)]| {
            before.with_changes(SIX, changes).unwrap()
        };
        let timed = write(&empty, &[(timer_field(1, "time"), 49530)]);
        assert_eq!(changed(&empty, &timed), [(0x90D, 0xC1), (0x90E, 0x7A)]);
        assert!(stored_timers(&timed).is_empty());
        let set = write(
            &timed,
            &[(timer_field(1, "days"), 2), (timer_field(1, "action"), 5)],
        );
        assert_eq!(changed(&timed, &set), [(0x90A, 2), (0x90F, 0), (0x910, 5)]);
        assert_eq!(stored_timers(&set), [1]);
        assert_eq!(write(&set, &timer_removal(1)), timed);
        let last = write(&empty, &[(timer_field(16, "days"), 1)]);
        assert_eq!(changed(&empty, &last), [(0x973, 1)]);
        assert_eq!(stored_timers(&last), [16]);
    }

    #[test]
    fn a_new_timer_takes_the_next_place_that_is_not_on_the_page() {
        assert_eq!(next_timer(&[1, 3]), Some(2));
        let full: Vec<_> = (1..=TIMER_COUNT).collect();
        assert_eq!(next_timer(&full), None);
    }

    #[test]
    fn a_timer_with_an_unknown_day_bit_is_shown() {
        let mut report = recorded().as_report().to_vec();
        report[0x911] = 0x80;
        let settings = Settings::from_report(&report).unwrap();
        assert_eq!(stored_timers(&settings), [2]);
    }
}
