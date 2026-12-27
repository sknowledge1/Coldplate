use coldplate_i18n::{tr, trf};

use super::Alarms;

pub const MASTER: u16 = 1 << 15;
pub const TEMPERATURE: usize = 4;
pub const FLOW: usize = 5;
pub const WAVE: usize = 8;
const KNOWN: usize = 11;

impl Alarms {
    pub fn word(&self) -> u16 {
        self.now & !MASTER
    }
}

pub fn visible_sources(switches: u16, word: u16) -> impl Iterator<Item = usize> {
    (0..15).filter(move |&bit| bit < KNOWN || (switches | word) & (1 << bit) != 0)
}

pub fn source(bit: usize) -> String {
    match bit {
        0..=3 => trf("Fan {0}", &[&(bit + 1)]),
        TEMPERATURE => tr("Temperatures"),
        FLOW..=6 => trf("Flow {0}", &[&(bit - FLOW + 1)]),
        7 => tr("Fill level"),
        WAVE => tr("Wave"),
        9..=10 => trf("Pump {0}", &[&(bit - 8)]),
        // i18n: {0} is the bit number in an aquaero 4 alarm
        _ => trf("Unknown alarm (bit {0})", &[&bit]),
    }
}

fn sources(word: u16) -> String {
    (0..15)
        .filter(|bit| word & (1 << bit) != 0)
        .map(source)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn summary(switches: u16, word: u16) -> String {
    let off = switches & MASTER == 0;
    if word & !MASTER != 0 {
        let names = sources(word);
        return if off {
            trf(
                "Alarm reported for {0}. Alarms are switched off on the aquaero.",
                &[&names],
            )
        } else {
            trf("Alarm reported for {0}.", &[&names])
        };
    }
    if off {
        tr("Alarms are switched off on the aquaero")
    } else if switches == MASTER {
        tr("No alarm is chosen on the aquaero")
    } else {
        tr("No alarm reported")
    }
}

pub fn stored([high, low, _, hour, minute, day]: [u8; 6]) -> Option<(String, String)> {
    let word = u16::from_be_bytes([high, low]) & !MASTER;
    if word == 0 {
        return None;
    }
    let weekday = match day {
        0 => tr("Sunday"),
        1 => tr("Monday"),
        2 => tr("Tuesday"),
        3 => tr("Wednesday"),
        4 => tr("Thursday"),
        5 => tr("Friday"),
        6 => tr("Saturday"),
        _ => String::new(),
    };
    let time = if weekday.is_empty() || hour > 23 || minute > 59 {
        tr("time unknown")
    } else {
        // i18n: {0} is a weekday, {1} is the time on the aquaero
        trf("{0} {1}", &[&weekday, &format!("{hour:02}:{minute:02}")])
    };
    Some((sources(word), time))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aquaero4::{Status, made_up};

    fn alarms(switches: u16, now: u16) -> Alarms {
        let mut report = made_up(12345 << 16 | 1);
        report[0x114..0x116].copy_from_slice(&switches.to_be_bytes());
        report[0x1D8..0x1DA].copy_from_slice(&now.to_be_bytes());
        Status::parse(&report).unwrap().alarms
    }

    #[test]
    fn the_report_names_every_raised_source_even_if_it_is_no_longer_selected() {
        for (bit, name) in [
            "Fan 1",
            "Fan 2",
            "Fan 3",
            "Fan 4",
            "Temperatures",
            "Flow 1",
            "Flow 2",
            "Fill level",
            "Wave",
            "Pump 1",
            "Pump 2",
            "Unknown alarm (bit 11)",
            "Unknown alarm (bit 12)",
            "Unknown alarm (bit 13)",
            "Unknown alarm (bit 14)",
        ]
        .iter()
        .enumerate()
        {
            let alarm = alarms(MASTER, MASTER | (1 << bit));
            assert_eq!(alarm.word(), 1 << bit);
            assert!(visible_sources(alarm.switches, alarm.word()).any(|n| n == bit));
            assert_eq!(
                summary(alarm.switches, alarm.word()),
                format!("Alarm reported for {name}.")
            );
        }
    }

    #[test]
    fn the_master_switch_and_the_reported_alarm_are_independent() {
        let shown = |switches, now| {
            let alarm = alarms(switches, now);
            summary(alarm.switches, alarm.word())
        };
        assert_eq!(shown(1, 0), "Alarms are switched off on the aquaero");
        assert_eq!(
            shown(1, 0x8011),
            "Alarm reported for Fan 1, Temperatures. Alarms are switched off on the aquaero."
        );
        assert_eq!(shown(MASTER, 0), "No alarm is chosen on the aquaero");
        assert_eq!(shown(MASTER | 1, MASTER), "No alarm reported");
    }

    #[test]
    fn history_keeps_all_five_sources_even_when_the_clock_was_unset() {
        assert!(
            alarms(0, 0)
                .stored
                .into_iter()
                .all(|slot| stored(slot).is_none())
        );
        assert!(stored([0x80, 0, 0, 1, 2, 3]).is_none());
        let mut report = made_up(12345 << 16 | 1);
        for (n, slot) in [
            [0x80, 1, 0, 0, 5, 0],
            [0, 0x10, 5, 24, 0, 2],
            [0, 0x20, 0, 12, 60, 4],
            [4, 0, 0, 12, 30, 7],
            [0x40, 2, 0, 23, 59, 6],
        ]
        .iter()
        .enumerate()
        {
            let start = 0x1DB + n * 6;
            report[start..start + 6].copy_from_slice(slot);
        }
        let history = Status::parse(&report)
            .unwrap()
            .alarms
            .stored
            .map(|slot| stored(slot).unwrap());
        assert_eq!(
            history
                .each_ref()
                .map(|(name, time)| (name.as_str(), time.as_str())),
            [
                ("Fan 1", "Sunday 00:05"),
                ("Temperatures", "time unknown"),
                ("Flow 1", "time unknown"),
                ("Pump 2", "time unknown"),
                ("Fan 2, Unknown alarm (bit 14)", "Saturday 23:59"),
            ]
        );
    }
}
