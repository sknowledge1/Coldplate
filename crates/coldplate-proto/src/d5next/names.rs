use std::fmt;
use std::str::FromStr;

use super::{NAMES_REPORT_ID, NAMES_REPORT_LEN, SOFTWARE_SENSOR_COUNT};
use crate::names::{self, Slot, UnknownSlot};

const FIRST_SOFTWARE_SENSOR: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameSlot {
    Fan,
    Pump,
    LedController,
    Coolant,
    Flow,
    Strip,
    SoftwareSensor(usize),
}

impl NameSlot {
    const SINGLE: [(Self, &'static str); 6] = [
        (Self::Fan, "fan"),
        (Self::Pump, "pump"),
        (Self::LedController, "led1"),
        (Self::Coolant, "coolant"),
        (Self::Flow, "flow"),
        (Self::Strip, "strip"),
    ];

    pub fn software_sensor(index: usize) -> Option<Self> {
        (index < SOFTWARE_SENSOR_COUNT).then_some(Self::SoftwareSensor(index))
    }

    pub fn all() -> impl Iterator<Item = Self> {
        Self::SINGLE
            .into_iter()
            .map(|(slot, _)| slot)
            .chain((0..SOFTWARE_SENSOR_COUNT).map(Self::SoftwareSensor))
    }
}

impl Slot for NameSlot {
    const REPORT_ID: u8 = NAMES_REPORT_ID;
    const REPORT_LEN: &'static [usize] = &[NAMES_REPORT_LEN];
    const STRUCTURE: Option<u16> = None;

    fn position(self) -> usize {
        match self {
            Self::Fan => 0,
            Self::Pump => 1,
            Self::LedController => 8,
            Self::Coolant => 16,
            Self::Flow => 17,
            Self::Strip => 22,
            Self::SoftwareSensor(index) => FIRST_SOFTWARE_SENSOR + index,
        }
    }
}

impl fmt::Display for NameSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SoftwareSensor(index) => write!(f, "soft{}", index + 1),
            single => f.write_str(
                Self::SINGLE
                    .iter()
                    .find(|(slot, _)| slot == single)
                    .map_or("", |(_, key)| key),
            ),
        }
    }
}

impl FromStr for NameSlot {
    type Err = UnknownSlot;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        names::find(Self::all(), text)
    }
}

pub type Names = names::Names<NameSlot>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::seal_report;

    const RECORDED: [(&str, usize); 14] = [
        ("fan", 3),
        ("pump", 27),
        ("led1", 195),
        ("coolant", 387),
        ("flow", 411),
        ("strip", 531),
        ("soft1", 579),
        ("soft2", 603),
        ("soft3", 627),
        ("soft4", 651),
        ("soft5", 675),
        ("soft6", 699),
        ("soft7", 723),
        ("soft8", 747),
    ];

    #[test]
    fn a_name_changes_only_its_recorded_24_bytes_and_the_checksum() {
        let mut bytes: Vec<u8> = (0..NAMES_REPORT_LEN).map(|n| (n % 251) as u8).collect();
        bytes[..3].copy_from_slice(&[NAMES_REPORT_ID, 0, 3]);
        seal_report(&mut bytes);
        let names = Names::from_report(&bytes).unwrap();
        assert_eq!(NameSlot::all().count(), RECORDED.len());
        for (key, offset) in RECORDED {
            for name in ["", "A", "Front ~ radiator #1", "12345678901234567890123"] {
                let mut after = names.clone();
                after.set(key.parse().unwrap(), name).unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 24].fill(0);
                expected[offset..offset + name.len()].copy_from_slice(name.as_bytes());
                seal_report(&mut expected);
                assert_eq!(after.as_report(), expected, "{key} {name}");
                assert_eq!(after.get(key.parse().unwrap()), name);
            }
            let mut after = names.clone();
            for refused in ["123456789012345678901234", "Kühler", "a\tb", "a\0b"] {
                assert!(after.set(key.parse().unwrap(), refused).is_err());
            }
            assert_eq!(after, names);
        }
        for other in ["soft0", "soft9", "soft01", "led2", "device", ""] {
            assert!(other.parse::<NameSlot>().is_err(), "{other}");
        }
    }
}
