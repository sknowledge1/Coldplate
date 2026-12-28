use std::fmt;
use std::str::FromStr;

use super::settings::STRUCTURE_VERSION;
use super::{
    Fan, LedController, NAMES_REPORT_ID, NAMES_REPORT_LEN, SoftwareSensor, TemperatureSensor,
};
use crate::names::{self, Slot, UnknownSlot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameSlot {
    Fan(Fan),
    LedController(LedController),
    Flow,
    TemperatureSensor(TemperatureSensor),
    Strip,
    SoftwareSensor(SoftwareSensor),
}

impl NameSlot {
    pub fn all() -> Vec<Self> {
        let mut all: Vec<Self> = Fan::all().map(Self::Fan).collect();
        all.extend(LedController::all().map(Self::LedController));
        all.push(Self::Flow);
        all.extend(TemperatureSensor::all().map(Self::TemperatureSensor));
        all.push(Self::Strip);
        all.extend(SoftwareSensor::all().map(Self::SoftwareSensor));
        all
    }
}

impl Slot for NameSlot {
    const REPORT_ID: u8 = NAMES_REPORT_ID;
    const REPORT_LEN: &'static [usize] = &[NAMES_REPORT_LEN];
    const STRUCTURE: Option<u16> = Some(STRUCTURE_VERSION);

    fn position(self) -> usize {
        match self {
            Self::Fan(fan) => fan.index(),
            Self::LedController(controller) => 8 + controller.index(),
            Self::Flow => 16,
            Self::TemperatureSensor(sensor) => 17 + sensor.index(),
            Self::Strip => 23,
            Self::SoftwareSensor(sensor) => 24 + sensor.index(),
        }
    }
}

impl fmt::Display for NameSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fan(fan) => write!(f, "fan{}", fan.number()),
            Self::LedController(controller) => write!(f, "led{}", controller.number()),
            Self::Flow => f.write_str("flow"),
            Self::TemperatureSensor(sensor) => write!(f, "sensor{}", sensor.number()),
            Self::Strip => f.write_str("strip"),
            Self::SoftwareSensor(sensor) => write!(f, "soft{}", sensor.number()),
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
    use crate::report::ReportError;

    fn blank() -> Vec<u8> {
        let mut report = vec![0u8; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        report[1..3].copy_from_slice(&[0x00, 0x03]);
        seal_report(&mut report);
        report
    }

    #[test]
    fn stores_a_name_zero_padded_in_the_slot_recorded_for_it() {
        let mut names = Names::from_report(&blank()).unwrap();
        let fan = |number| NameSlot::Fan(Fan::from_number(number).unwrap());
        let led = |number| NameSlot::LedController(LedController::from_number(number).unwrap());
        let sensor =
            |number| NameSlot::TemperatureSensor(TemperatureSensor::from_number(number).unwrap());
        let soft = |number| NameSlot::SoftwareSensor(SoftwareSensor::from_number(number).unwrap());
        for (slot, offset) in [
            (fan(1), 0x003),
            (led(1), 0x0C3),
            (NameSlot::Flow, 0x183),
            (sensor(1), 0x19B),
            (NameSlot::Strip, 0x22B),
            (soft(16), 0x3AB),
        ] {
            names.set(slot, "Loop").unwrap();
            assert_eq!(&names.as_report()[offset..offset + 4], b"Loop", "{slot}");
        }

        names.set(fan(2), "Radiator").unwrap();
        assert_eq!(
            &names.as_report()[0x01B..0x01B + 24],
            b"Radiator\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
        );
        assert!(report_checksum_is_valid(names.as_report()));
        assert!(names.set(fan(1), "x".repeat(24).as_str()).is_err());
        assert!(names.set(fan(1), "Lüfter").is_err());
    }

    #[test]
    fn refuses_a_names_report_of_another_structure() {
        let mut other = blank();
        other[2] = 0x02;
        seal_report(&mut other);
        assert!(matches!(
            Names::from_report(&other),
            Err(ReportError::UnknownStructure { found: 2, .. })
        ));
    }
}
