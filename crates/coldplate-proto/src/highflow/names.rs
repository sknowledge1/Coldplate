use std::fmt;
use std::str::FromStr;

use super::{LedController, NAMES_REPORT_ID, NAMES_REPORT_LEN, SoftwareSensor};
use crate::names::{self, Slot, UnknownSlot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameSlot {
    LedController(LedController),
    Internal,
    External,
    Flow,
    Conductivity,
    Power,
    Volume,
    WaterQuality,
    SoftwareSensor(SoftwareSensor),
}

const READINGS: [NameSlot; 7] = [
    NameSlot::Internal,
    NameSlot::External,
    NameSlot::Flow,
    NameSlot::Conductivity,
    NameSlot::Power,
    NameSlot::Volume,
    NameSlot::WaterQuality,
];

impl NameSlot {
    pub fn all() -> Vec<Self> {
        let mut all: Vec<Self> = LedController::all().map(Self::LedController).collect();
        all.extend(READINGS);
        all.extend(SoftwareSensor::all().map(Self::SoftwareSensor));
        all
    }
}

impl Slot for NameSlot {
    const REPORT_ID: u8 = NAMES_REPORT_ID;
    const REPORT_LEN: &'static [usize] = &[NAMES_REPORT_LEN];
    const STRUCTURE: Option<u16> = None;

    fn position(self) -> usize {
        match self {
            Self::LedController(controller) => 8 + controller.index(),
            Self::Internal => 16,
            Self::External => 17,
            Self::Flow => 18,
            Self::Conductivity => 19,
            Self::Power => 20,
            Self::Volume => 21,
            Self::WaterQuality => 22,
            Self::SoftwareSensor(sensor) => 24 + sensor.index(),
        }
    }
}

impl fmt::Display for NameSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LedController(controller) => write!(f, "led{}", controller.number()),
            Self::SoftwareSensor(sensor) => write!(f, "soft{}", sensor.number()),
            Self::Internal => f.write_str("internal"),
            Self::External => f.write_str("external"),
            Self::Flow => f.write_str("flow"),
            Self::Conductivity => f.write_str("conductivity"),
            Self::Power => f.write_str("power"),
            Self::Volume => f.write_str("volume"),
            Self::WaterQuality => f.write_str("water-quality"),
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
    use crate::checksum::{report_checksum_is_valid, seal_report};

    #[test]
    fn stores_a_name_zero_padded_in_the_slot_recorded_for_it() {
        let mut report = vec![0u8; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        seal_report(&mut report);
        let mut names = Names::from_report(&report).unwrap();

        let soft = |number| NameSlot::SoftwareSensor(SoftwareSensor::from_number(number).unwrap());
        let led = |number| NameSlot::LedController(LedController::from_number(number).unwrap());
        for (slot, offset) in [
            (led(1), 0x0C3),
            (NameSlot::Internal, 0x183),
            (soft(8), 0x2EB),
        ] {
            names.set(slot, "Loop").unwrap();
            assert_eq!(&names.as_report()[offset..offset + 4], b"Loop", "{slot}");
        }

        names.set(NameSlot::Internal, "Cold Point").unwrap();
        assert_eq!(
            &names.as_report()[0x183..0x183 + 24],
            b"Cold Point\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
        );
        assert!(report_checksum_is_valid(names.as_report()));
        assert!(names.set(soft(8), "x".repeat(24).as_str()).is_err());
    }
}
