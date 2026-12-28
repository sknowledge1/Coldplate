use std::fmt;
use std::str::FromStr;

use super::index::{Fan, LedController, SoftwareSensor, TemperatureSensor};
use super::{NAMES_REPORT_ID, NAMES_REPORT_LEN};
use crate::names::{self, Slot, UnknownSlot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameSlot {
    Fan(Fan),
    LedController(LedController),
    TemperatureSensor(TemperatureSensor),
    Flow,
    SecondFlow,
    SoftwareSensor(SoftwareSensor),
}

impl NameSlot {
    pub fn all() -> Vec<Self> {
        let mut all: Vec<Self> = Fan::all().map(Self::Fan).collect();
        all.extend(LedController::all().map(Self::LedController));
        all.extend(TemperatureSensor::all().map(Self::TemperatureSensor));
        all.push(Self::Flow);
        all.push(Self::SecondFlow);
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
            Self::Fan(fan) => fan.index(),
            Self::LedController(controller) => 8 + controller.index(),
            Self::TemperatureSensor(sensor) => 20 + sensor.index(),
            Self::Flow => 24,
            Self::SecondFlow => 25,
            Self::SoftwareSensor(sensor) => 26 + sensor.index(),
        }
    }
}

impl fmt::Display for NameSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fan(fan) => write!(f, "fan{}", fan.number()),
            Self::LedController(controller) => write!(f, "led{}", controller.number()),
            Self::TemperatureSensor(sensor) => write!(f, "sensor{}", sensor.number()),
            Self::Flow => f.write_str("flow"),
            Self::SecondFlow => f.write_str("flow2"),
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
    use crate::checksum::seal_report;

    fn blank() -> Names {
        let mut report = vec![0u8; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        seal_report(&mut report);
        Names::from_report(&report).unwrap()
    }

    #[test]
    fn each_name_is_zero_padded_in_its_recorded_slot() {
        let mut names = blank();
        let mut expected = names.as_report().to_vec();
        for (slot, offset, text) in [
            (NameSlot::Fan(Fan::from_number(1).unwrap()), 0x003, "Intake"),
            (
                NameSlot::Fan(Fan::from_number(8).unwrap()),
                0x0AB,
                "Header 8 xy",
            ),
            (
                NameSlot::LedController(LedController::from_number(1).unwrap()),
                0x0C3,
                "Strip",
            ),
            (
                NameSlot::TemperatureSensor(TemperatureSensor::from_number(1).unwrap()),
                0x1E3,
                "Water",
            ),
            (NameSlot::Flow, 0x243, "Flow"),
            (NameSlot::SecondFlow, 0x25B, "Return"),
            (
                NameSlot::SoftwareSensor(SoftwareSensor::from_number(1).unwrap()),
                0x273,
                "CPU",
            ),
        ] {
            names.set(slot, text).unwrap();
            expected[offset..offset + text.len()].copy_from_slice(text.as_bytes());
            assert_eq!(names.get(slot), text);
        }
        seal_report(&mut expected);
        assert_eq!(names.as_report(), expected);
        assert!(names.set(NameSlot::Flow, "Lüfter").is_err());
        assert_eq!(names.as_report(), expected);
    }
}
