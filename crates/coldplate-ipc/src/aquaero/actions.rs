use coldplate_proto::aquaero::{Setting, Settings};

use crate::i18n::{tr, trf};

/// How many actions an aquaero knows. Alarm levels and timers store the same codes, from 0.
pub const ACTION_COUNT: i32 = 0x15;
pub const NO_ACTION: i32 = 0xFFFF;
pub const ALARM_LEVEL_COUNT: u8 = 4;
const PLACES: u8 = 3;

/// An action's name and what it does.
pub fn action_text(code: i32) -> (String, String) {
    let relay = || {
        tr(
            "What this switches depends on the relay’s wiring. It can turn a pump or this computer off.",
        )
    };
    match code {
        0x00 => (
            tr("Speed signal: On"),
            tr("Sends the speed signal, which tells a connected mainboard that a fan is turning."),
        ),
        0x01 => (
            tr("Speed signal: Off"),
            tr("Stops the speed signal. A connected mainboard may then shut this computer down."),
        ),
        0x02 => (tr("Buzzer: On"), tr("The aquaero sounds without a pause.")),
        0x03 => (tr("Buzzer: Off"), tr("The aquaero stops sounding.")),
        0x04 => (
            tr("Buzzer: On and off in turn"),
            tr("The aquaero sounds again and again."),
        ),
        0x05 => (tr("Buzzer: Single beep"), tr("The aquaero sounds once.")),
        0x06 => (tr("Relay: On"), relay()),
        0x07 => (tr("Relay: Off"), relay()),
        0x08 => (tr("Relay: Switch for 2 s"), relay()),
        0x09 => (tr("Relay: Switch for 10 s"), relay()),
        0x0A..=0x0D => (
            trf("Load profile {0}", &[&(code - 0x09)]),
            tr(
                "Replaces the aquaero’s settings with this profile. Fans and pumps may run at other speeds.",
            ),
        ),
        0x0E => (
            tr("Keyboard: Power key"),
            tr("Presses the power key. This computer may shut down."),
        ),
        0x0F => (
            tr("Keyboard: Sleep key"),
            tr("Presses the sleep key. This computer may go to sleep."),
        ),
        0x10 => (
            tr("Keyboard: Wake-up key"),
            tr("Presses the wake-up key. This computer may wake up."),
        ),
        0x11 => (tr("Keyboard: Play"), tr("Presses the play key.")),
        0x12 => (
            tr("Keyboard: Volume up"),
            tr("Presses the key for more volume."),
        ),
        0x13 => (
            tr("Keyboard: Volume down"),
            tr("Presses the key for less volume."),
        ),
        0x14 => (tr("Keyboard: Mute"), tr("Presses the mute key.")),
        _ => (trf("Unknown ({0})", &[&code]), String::new()),
    }
}

#[expect(clippy::expect_used, reason = "every name is one of the list")]
pub(super) fn setting(name: &str) -> Setting {
    name.parse().expect("a name from the list of settings")
}

/// The setting that suppresses alarms after power on, in seconds.
pub fn alarm_delay() -> Setting {
    setting("alarms.delay")
}

pub fn level_led(level: u8) -> Setting {
    setting(&format!("alarm-level{level}.led"))
}

fn level_actions(level: u8) -> impl Iterator<Item = Setting> {
    (1..=PLACES).map(move |place| setting(&format!("alarm-level{level}.action{place}")))
}

/// What an alarm level does, each with the place it is stored in. Empty places are left out.
pub fn stored_actions(settings: &Settings, level: u8) -> Vec<(Setting, i32)> {
    level_actions(level)
        .map(|place| (place, settings.get(place)))
        .filter(|&(_, code)| code != NO_ACTION)
        .collect()
}

/// Where another action of this level goes: the first empty place, as the Windows software does.
pub fn free_place(settings: &Settings, level: u8) -> Option<Setting> {
    level_actions(level).find(|&place| settings.get(place) == NO_ACTION)
}

#[cfg(test)]
pub(super) mod tests {
    use coldplate_proto::aquaero::{Model, SETTINGS_REPORT_LEN};

    use super::*;

    const SIX: Model = Model::Aquaero6;

    /// Level 0 with "Speed signal: On" and "Buzzer: Off", and nothing else set up.
    pub(in crate::aquaero) fn recorded() -> Settings {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[0] = 0x0B;
        report[1..3].copy_from_slice(&1200u16.to_be_bytes());
        for level in 0..4 {
            report[0x7B0 + 7 * level] = u8::from(level > 0);
            report[0x7B1 + 7 * level..0x7B7 + 7 * level].fill(0xFF);
        }
        report[0x7B1..0x7B5].copy_from_slice(&[0, 0, 0, 3]);
        report[0x7CC..0x7CE].copy_from_slice(&[0, 20]);
        for (start, step, count, off) in [
            (0x7CE, 9, 16, 0),
            (0x88E, 9, 4, 0),
            (0x8B2, 4, 4, 1),
            (0x8C2, 9, 4, 1),
        ] {
            for at in (0..count).map(|n| start + n * step) {
                report[at..at + 3].copy_from_slice(&[0xFF, 0xFF, off]);
            }
        }
        for fan in 0..8 {
            report[0x85E + 4 * fan..0x862 + 4 * fan].copy_from_slice(&[3, 1, 3, 2]);
        }
        for timer in 0..16 {
            report[0x90F + 7 * timer..0x911 + 7 * timer].fill(0xFF);
        }
        Settings::from_report(&report).unwrap()
    }

    pub(in crate::aquaero) fn changed(before: &Settings, after: &Settings) -> Vec<(usize, u8)> {
        let bytes = before.as_report().iter().zip(after.as_report());
        bytes
            .enumerate()
            .filter(|(_, (old, new))| old != new)
            .map(|(at, (_, &new))| (at, new))
            .collect()
    }

    #[test]
    fn every_action_the_aquaero_takes_has_its_own_name_and_says_what_it_does() {
        let place = level_actions(1).next().unwrap();
        let mut names = std::collections::HashSet::new();
        for code in 0..ACTION_COUNT {
            let (name, effect) = action_text(code);
            assert!(place.accepts(SIX, code) && !effect.is_empty(), "{code}");
            assert!(names.insert(name), "{code}");
        }
        assert!(!place.accepts(SIX, ACTION_COUNT));
        assert!(place.accepts(SIX, NO_ACTION));
        assert_eq!(action_text(0x0D).0, "Load profile 4");
        assert_eq!(action_text(0x30).1, "");
    }

    #[test]
    fn an_action_goes_to_the_first_empty_place_and_removing_it_restores_every_byte() {
        let before = recorded();
        let codes = |settings: &Settings, level| -> Vec<i32> {
            let actions = stored_actions(settings, level);
            actions.into_iter().map(|(_, code)| code).collect()
        };
        assert_eq!(codes(&before, 0), [0, 3]);
        assert!(codes(&before, 1).is_empty());

        let place = free_place(&before, 0).unwrap();
        let full = before.with_changes(SIX, &[(place, 1)]).unwrap();
        assert_eq!(changed(&before, &full), [(0x7B5, 0), (0x7B6, 1)]);
        assert_eq!(codes(&full, 0), [0, 3, 1]);
        assert_eq!(free_place(&full, 0), None);
        let back = full.with_changes(SIX, &[(place, NO_ACTION)]).unwrap();
        assert_eq!(back, before);

        let place = free_place(&before, 1).unwrap();
        let after = before.with_changes(SIX, &[(place, 0x14)]).unwrap();
        assert_eq!(changed(&before, &after), [(0x7B8, 0), (0x7B9, 0x14)]);
        let first = stored_actions(&before, 0)[0].0;
        let gap = before.with_changes(SIX, &[(first, NO_ACTION)]).unwrap();
        assert_eq!(codes(&gap, 0), [3]);
        assert_eq!(free_place(&gap, 0), Some(first));
    }

    #[test]
    fn the_delay_and_the_led_write_the_recorded_bytes() {
        let before = recorded();
        let write = |setting, value| before.with_changes(SIX, &[(setting, value)]).unwrap();
        assert_eq!(
            changed(&before, &write(alarm_delay(), 3600)),
            [(0x7CC, 0x0E), (0x7CD, 0x10)]
        );
        for (level, at) in [(0, 0x7B0), (1, 0x7B7), (2, 0x7BE), (3, 0x7C5)] {
            let on = i32::from(level == 0);
            assert_eq!(
                changed(&before, &write(level_led(level), on)),
                [(at, on as u8)]
            );
        }
    }
}
