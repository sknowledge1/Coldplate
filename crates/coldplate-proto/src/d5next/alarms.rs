use super::*;

const FLOW_LIMIT_OFFSET: usize = 0x322;

pub const FLOW_LIMIT_HIGHEST: i32 = 3000;

pub const SWITCHABLE_ALARMS: u32 = 0x700;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlarmField {
    Buzzer,
    Blink,
    Flow,
    FlowLimit,
    FullPump,
    Coolant,
    CoolantLimit,
    Fan,
}

impl AlarmField {
    pub const ALL: [Self; 8] = [
        Self::Buzzer,
        Self::Blink,
        Self::Flow,
        Self::FlowLimit,
        Self::FullPump,
        Self::Coolant,
        Self::CoolantLimit,
        Self::Fan,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Buzzer => "buzzer",
            Self::Blink => "blink",
            Self::Flow => "flow",
            Self::FlowLimit => "flow-limit",
            Self::FullPump => "full-pump",
            Self::Coolant => "coolant",
            Self::CoolantLimit => "coolant-limit",
            Self::Fan => "fan",
        }
    }

    pub fn named(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|field| field.name() == name)
            .ok_or_else(|| trf("Unknown D5 NEXT alarm setting “{0}”.", &[&name]))
    }

    pub fn switch(self) -> Option<u16> {
        match self {
            Self::Flow => Some(0),
            Self::FullPump => Some(1),
            Self::Coolant => Some(2),
            Self::Fan => Some(3),
            Self::Blink => Some(14),
            Self::Buzzer => Some(15),
            Self::FlowLimit | Self::CoolantLimit => None,
        }
    }

    pub fn get(self, settings: &Settings) -> i32 {
        match self {
            Self::FlowLimit => settings.alarm_flow_limit_decilitres().into(),
            Self::CoolantLimit => settings.alarm_coolant_limit_centidegrees().into(),
            _ => i32::from(settings.alarm_on(self)),
        }
    }
}

impl Settings {
    pub fn alarm_on(&self, field: AlarmField) -> bool {
        field
            .switch()
            .is_some_and(|bit| self.alarm_enable() & (1 << bit) != 0)
    }

    pub fn alarm_flow_limit_decilitres(&self) -> u16 {
        u16_at(&self.report, FLOW_LIMIT_OFFSET)
    }

    pub fn with_alarm(&self, field: AlarmField, value: i32) -> Result<Self, String> {
        if field == AlarmField::CoolantLimit {
            new_alarm_limit(value)?;
        }
        if field == AlarmField::FlowLimit && !(0..=FLOW_LIMIT_HIGHEST).contains(&value) {
            return Err(tr("Choose a flow alarm limit from 0 to 300 l/h."));
        }
        self.restoring_alarm(field, value)
    }

    pub fn restoring_alarm(&self, field: AlarmField, value: i32) -> Result<Self, String> {
        let invalid = || {
            trf(
                "The D5 NEXT alarm setting “{0}” is outside the known range.",
                &[&field.name()],
            )
        };
        let mut next = self.clone();
        let (at, word) = match field {
            AlarmField::CoolantLimit => {
                return self.restoring_alarm_limit(i16::try_from(value).map_err(|_| invalid())?);
            }
            AlarmField::FlowLimit => (
                FLOW_LIMIT_OFFSET,
                u16::try_from(value).map_err(|_| invalid())?,
            ),
            _ => {
                let mask = 1 << field.switch().ok_or_else(invalid)?;
                let word = match value {
                    0 => self.alarm_enable() & !mask,
                    1 => self.alarm_enable() | mask,
                    _ => return Err(invalid()),
                };
                (ALARM_ENABLE_OFFSET, word)
            }
        };
        next.report[at..at + 2].copy_from_slice(&word.to_be_bytes());
        seal_report(&mut next.report);
        Ok(next)
    }
}

pub(super) const FLOW_LIMIT_SPAN: (usize, usize) = (FLOW_LIMIT_OFFSET, 2);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_alarm_edit_changes_only_its_own_bits_and_the_checksum() {
        use AlarmField::*;
        let mut report = [0xa5; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x320..0x322].copy_from_slice(&0x3ff0_u16.to_be_bytes());
        report[0x322..0x324].copy_from_slice(&450_u16.to_be_bytes());
        report[0x324..0x326].copy_from_slice(&4000_i16.to_be_bytes());
        seal_report(&mut report);
        let original = Settings::from_report(&report).unwrap();
        for (field, at, value, bytes) in [
            (Flow, 0x320, 1, [0x3f, 0xf1]),
            (FullPump, 0x320, 1, [0x3f, 0xf2]),
            (Coolant, 0x320, 1, [0x3f, 0xf4]),
            (Fan, 0x320, 1, [0x3f, 0xf8]),
            (Blink, 0x320, 1, [0x7f, 0xf0]),
            (Buzzer, 0x320, 1, [0xbf, 0xf0]),
            (FlowLimit, 0x322, 600, [0x02, 0x58]),
            (CoolantLimit, 0x324, 4500, [0x11, 0x94]),
            (CoolantLimit, 0x324, 500, [0x01, 0xf4]),
            (CoolantLimit, 0x324, 10_000, [0x27, 0x10]),
        ] {
            let changed = original.with_alarm(field, value).unwrap();
            let mut expected = report;
            expected[at..at + 2].copy_from_slice(&bytes);
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected, "{}", field.name());
            assert_eq!(field.get(&changed), value);
            assert_eq!(AlarmField::named(field.name()), Ok(field));
            assert_eq!(
                changed.with_alarm(field, field.get(&original)).unwrap(),
                original
            );
        }
        for (field, value) in [
            (Flow, 2),
            (Fan, -1),
            (FlowLimit, -1),
            (FlowLimit, 3001),
            (CoolantLimit, 499),
            (CoolantLimit, 10_001),
        ] {
            assert!(original.with_alarm(field, value).is_err());
        }
        let high = original.restoring_alarm(FlowLimit, 5000).unwrap();
        assert_eq!(high.restoring_alarm(FlowLimit, 450).unwrap(), original);
        assert!(original.restoring_alarm(FlowLimit, 70_000).is_err());
        assert!(AlarmField::named("alarm").is_err());
    }
}
