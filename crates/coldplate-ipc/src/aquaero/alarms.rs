use coldplate_proto::aquaero::{NO_SOURCE, Setting, Settings};

use super::actions::setting;
use crate::i18n::tr;

const OFF: i32 = 2;
const FAN_OFF: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlarmKind {
    Flow,
    Pump,
    FillLevel,
    Temperature,
    Fan,
}

impl AlarmKind {
    pub const ALL: [Self; 5] = [
        Self::Temperature,
        Self::Flow,
        Self::Pump,
        Self::FillLevel,
        Self::Fan,
    ];

    /// How many an aquaero 6 holds.
    pub fn count(self) -> u8 {
        match self {
            Self::Temperature => 16,
            Self::Fan => 8,
            Self::Flow | Self::Pump | Self::FillLevel => 4,
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Flow => tr("Flow Alarm"),
            Self::Pump => tr("Pump Alarm"),
            Self::FillLevel => tr("Fill Level Alarm"),
            Self::Temperature => tr("Temperature Alarm"),
            Self::Fan => tr("Fan Alarm"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Flow => "flow-alarm",
            Self::Pump => "pump-alarm",
            Self::FillLevel => "fill-alarm",
            Self::Temperature => "temperature-alarm",
            Self::Fan => "fan-alarm",
        }
    }

    /// One field of an alarm of this kind, counted from 1.
    pub fn field(self, number: u8, field: &str) -> Setting {
        setting(&format!("{}{number}.{field}", self.name()))
    }

    /// What deleting an alarm writes. Its limits and levels stay stored.
    pub fn removal(self, number: u8) -> Vec<(Setting, i32)> {
        let none = i32::from(NO_SOURCE);
        let fields: &[(&str, i32)] = match self {
            Self::Flow | Self::Temperature => &[("source", none), ("type", OFF)],
            Self::Pump | Self::FillLevel => &[("source", none), ("enabled", 0)],
            Self::Fan => &[("warning", FAN_OFF), ("alarm", FAN_OFF)],
        };
        fields
            .iter()
            .map(|&(name, value)| (self.field(number, name), value))
            .collect()
    }

    /// Whether this place holds an alarm: any that can still trigger or that cannot be read for sure.
    fn stored(self, settings: &Settings, number: u8) -> bool {
        let get = |name| settings.get(self.field(number, name));
        let sourced = || get("source") != i32::from(NO_SOURCE);
        match self {
            Self::Flow | Self::Temperature => sourced(),
            Self::Pump | Self::FillLevel => {
                let enabled = self.field(number, "enabled");
                sourced() || settings.get(enabled) != 0 || !settings.is_known(enabled)
            }
            Self::Fan => get("warning") != FAN_OFF || get("alarm") != FAN_OFF,
        }
    }
}

pub fn stored_alarms(settings: &Settings) -> Vec<(AlarmKind, u8)> {
    AlarmKind::ALL
        .into_iter()
        .flat_map(|kind| (1..=kind.count()).map(move |number| (kind, number)))
        .filter(|&(kind, number)| kind.stored(settings, number))
        .collect()
}

/// Where a new alarm goes: the first place not on the page, whatever is stored in it.
pub fn next_alarm(shown: &[(AlarmKind, u8)], kind: AlarmKind) -> Option<u8> {
    (1..=kind.count()).find(|&number| !shown.contains(&(kind, number)))
}

#[cfg(test)]
mod tests {
    use coldplate_proto::aquaero::{Model, SETTINGS_REPORT_LEN};

    use super::super::actions::tests::{changed, recorded};
    use super::*;

    const SIX: Model = Model::Aquaero6;

    fn with(bytes: &[(usize, &[u8])]) -> Settings {
        let mut report = recorded().as_report().to_vec();
        for (at, bytes) in bytes {
            report[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        Settings::from_report(&report).unwrap()
    }

    #[test]
    fn only_alarms_that_can_trigger_or_are_unclear_are_shown() {
        assert!(stored_alarms(&recorded()).is_empty());
        for (at, bytes, alarm) in [
            (0x7CE, &[0, 0x0A][..], (AlarmKind::Temperature, 1)),
            (0x855, &[0, 0], (AlarmKind::Temperature, 16)),
            // A source Coldplate does not know.
            (0x7D7, &[1, 0x23], (AlarmKind::Temperature, 2)),
            (0x88E, &[0, 0x88], (AlarmKind::Flow, 1)),
            (0x8B4, &[0], (AlarmKind::Pump, 1)),
            (0x8C0, &[7], (AlarmKind::Pump, 4)),
            (0x8DF, &[0], (AlarmKind::FillLevel, 4)),
            (0x87C, &[2], (AlarmKind::Fan, 8)),
        ] {
            assert_eq!(stored_alarms(&with(&[(at, bytes)])), [alarm], "{at:#x}");
        }
    }

    #[test]
    fn deleting_writes_the_recorded_bytes_and_undo_restores_every_byte() {
        let before = with(&[
            (0x7CE, &[0, 0x0A, 0]),
            (0x88E, &[0, 0x88, 0]),
            (0x8B2, &[0, 0xDE, 0]),
            (0x8C4, &[0]),
            (0x86E, &[0]),
        ]);
        let gone = [(0, 0xFF), (1, 0xFF), (2, 2)];
        for (kind, number, start, bytes) in [
            (AlarmKind::Temperature, 1, 0x7CE, &gone[..]),
            (AlarmKind::Flow, 1, 0x88E, &gone),
            (AlarmKind::Pump, 1, 0x8B2, &[(0, 0xFF), (1, 0xFF), (2, 1)]),
            (AlarmKind::FillLevel, 1, 0x8C4, &[(0, 1)]),
            (AlarmKind::Fan, 5, 0x86E, &[(0, 3)]),
        ] {
            let after = before.with_changes(SIX, &kind.removal(number)).unwrap();
            let expected: Vec<_> = bytes.iter().map(|&(at, byte)| (start + at, byte)).collect();
            assert_eq!(changed(&before, &after), expected, "{kind:?}");
            assert!(!stored_alarms(&after).contains(&(kind, number)));
            let back = after
                .with_changes(SIX, &after.differences(&before))
                .unwrap();
            assert_eq!(back, before, "{kind:?}");
        }
    }

    #[test]
    fn a_deleted_alarm_leaves_what_a_place_never_used_holds() {
        let unused = recorded();
        for (kind, start, len, used, kept) in [
            (AlarmKind::Pump, 0x8B2, 4, &[0, 0xDE, 0][..], 3..4),
            (AlarmKind::FillLevel, 0x8C2, 9, &[0, 0x91, 0], 3..9),
            (AlarmKind::Fan, 0x85E, 4, &[0, 3, 1, 3], 1..2),
        ] {
            let before = with(&[(start, used), (start + kept.start, &[3])]);
            let after = before.with_changes(SIX, &kind.removal(1)).unwrap();
            for at in 0..SETTINGS_REPORT_LEN {
                let limit = (start..start + len).contains(&at)
                    && (kept.contains(&(at - start)) || (kind, at) == (AlarmKind::Fan, start + 3));
                let from = if limit { &before } else { &unused };
                assert_eq!(
                    after.as_report()[at],
                    from.as_report()[at],
                    "{kind:?} {at:#x}"
                );
            }
        }
    }

    #[test]
    fn a_new_alarm_takes_the_next_place_that_is_not_on_the_page() {
        let shown = [(AlarmKind::Flow, 1), (AlarmKind::Flow, 3)];
        assert_eq!(next_alarm(&shown, AlarmKind::Flow), Some(2));
        assert_eq!(next_alarm(&shown, AlarmKind::Fan), Some(1));
        let full: Vec<_> = (1..=4).map(|n| (AlarmKind::Pump, n)).collect();
        assert_eq!(next_alarm(&full, AlarmKind::Pump), None);
    }
}
