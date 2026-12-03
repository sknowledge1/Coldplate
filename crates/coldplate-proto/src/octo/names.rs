use std::fmt;
use std::str::FromStr;

use coldplate_i18n::{tr, trf, trn};

use super::index::{Fan, LedController, SoftwareSensor, TemperatureSensor};
use super::{NAMES_REPORT_ID, NAMES_REPORT_LEN};
use crate::checksum::{report_checksum_is_valid, seal_report};

const FIRST_SLOT: usize = 0x003;
const SLOT_LEN: usize = 24;

pub const MAX_NAME_LEN: usize = SLOT_LEN - 1;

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

    fn offset(self) -> usize {
        FIRST_SLOT + SLOT_LEN * self.position()
    }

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseNameSlotError(String);

impl fmt::Display for ParseNameSlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // i18n: {0} is what was asked for, in quotes
        f.write_str(&trf(
            "there is nothing called {0} to name",
            &[&format!("{:?}", self.0)],
        ))
    }
}

impl std::error::Error for ParseNameSlotError {}

impl FromStr for NameSlot {
    type Err = ParseNameSlotError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let numbered = |prefix: &str| -> Option<usize> {
            let digits = text.strip_prefix(prefix)?;
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok()
        };
        let slot = if text == "flow" {
            Some(Self::Flow)
        } else if text == "flow2" {
            Some(Self::SecondFlow)
        } else if let Some(number) = numbered("fan") {
            Fan::from_number(number).map(Self::Fan)
        } else if let Some(number) = numbered("led") {
            LedController::from_number(number).map(Self::LedController)
        } else if let Some(number) = numbered("sensor") {
            TemperatureSensor::from_number(number).map(Self::TemperatureSensor)
        } else if let Some(number) = numbered("soft") {
            SoftwareSensor::from_number(number).map(Self::SoftwareSensor)
        } else {
            None
        };
        slot.ok_or_else(|| ParseNameSlotError(text.to_string()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamesError {
    WrongLength { expected: usize, found: usize },
    WrongReportId { expected: u8, found: u8 },
    WrongChecksum,
}

impl fmt::Display for NamesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, found } => f.write_str(&trn(
                "expected a names report of {n} byte, found {0}",
                "expected a names report of {n} bytes, found {0}",
                *expected,
                &[found],
            )),
            Self::WrongReportId { expected, found } => f.write_str(&trf(
                "expected report ID {0}, found {1}",
                &[&format!("{expected:#04x}"), &format!("{found:#04x}")],
            )),
            Self::WrongChecksum => f.write_str(&tr("the names report has a wrong checksum")),
        }
    }
}

impl std::error::Error for NamesError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    TooLong { length: usize },
    UnsupportedCharacter(char),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { length } => f.write_str(&trn(
                "the name has {n} character, but at most {0} fit",
                "the name has {n} characters, but at most {0} fit",
                *length,
                &[&MAX_NAME_LEN],
            )),
            // i18n: {0} is a character, in quotes
            Self::UnsupportedCharacter(character) => f.write_str(&trf(
                "the character {0} cannot be stored yet",
                &[&format!("{character:?}")],
            )),
        }
    }
}

impl std::error::Error for NameError {}

#[derive(Clone, PartialEq, Eq)]
pub struct Names {
    report: Vec<u8>,
}

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Names").finish_non_exhaustive()
    }
}

impl Names {
    pub fn from_report(report: &[u8]) -> Result<Self, NamesError> {
        if report.len() != NAMES_REPORT_LEN {
            return Err(NamesError::WrongLength {
                expected: NAMES_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != NAMES_REPORT_ID {
            return Err(NamesError::WrongReportId {
                expected: NAMES_REPORT_ID,
                found: report[0],
            });
        }
        if !report_checksum_is_valid(report) {
            return Err(NamesError::WrongChecksum);
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn get(&self, slot: NameSlot) -> String {
        let bytes = &self.report[slot.offset()..slot.offset() + SLOT_LEN];
        bytes
            .iter()
            .take_while(|&&byte| byte != 0)
            .map(|&byte| char::from(byte))
            .collect()
    }

    pub fn set(&mut self, slot: NameSlot, name: &str) -> Result<(), NameError> {
        if let Some(character) = name.chars().find(|c| !(' '..='~').contains(c)) {
            return Err(NameError::UnsupportedCharacter(character));
        }
        if name.len() > MAX_NAME_LEN {
            return Err(NameError::TooLong { length: name.len() });
        }
        let field = &mut self.report[slot.offset()..slot.offset() + SLOT_LEN];
        field.fill(0);
        field[..name.len()].copy_from_slice(name.as_bytes());
        seal_report(&mut self.report);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> Names {
        let mut report = vec![0u8; NAMES_REPORT_LEN];
        report[0] = NAMES_REPORT_ID;
        seal_report(&mut report);
        Names::from_report(&report).unwrap()
    }

    #[test]
    fn slots_sit_where_the_device_was_recorded_to_keep_them() {
        assert_eq!(NameSlot::Fan(Fan::from_number(1).unwrap()).offset(), 0x003);
        assert_eq!(NameSlot::Fan(Fan::from_number(8).unwrap()).offset(), 0x0AB);
        assert_eq!(
            NameSlot::LedController(LedController::from_number(1).unwrap()).offset(),
            0x0C3
        );
        assert_eq!(
            NameSlot::TemperatureSensor(TemperatureSensor::from_number(1).unwrap()).offset(),
            0x1E3
        );
        assert_eq!(NameSlot::Flow.offset(), 0x243);
        assert_eq!(NameSlot::SecondFlow.offset(), 0x25B);
        assert_eq!(
            NameSlot::SoftwareSensor(SoftwareSensor::from_number(1).unwrap()).offset(),
            0x273
        );
        assert_eq!(
            NameSlot::SoftwareSensor(SoftwareSensor::from_number(2).unwrap()).offset(),
            0x28B
        );
        assert_eq!(
            NameSlot::SoftwareSensor(SoftwareSensor::from_number(3).unwrap()).offset(),
            0x2A3
        );
        assert_eq!(
            NameSlot::SoftwareSensor(SoftwareSensor::from_number(16).unwrap()).offset(),
            0x3DB
        );
    }

    #[test]
    fn stores_a_name_zero_padded_as_recorded() {
        let mut names = blank();
        let slot = NameSlot::Fan(Fan::from_number(8).unwrap());
        names.set(slot, "Header 8 xy").unwrap();
        assert_eq!(&names.as_report()[0x0AB..0x0AB + 11], b"Header 8 xy");
        assert!(
            names.as_report()[0x0AB + 11..0x0AB + 24]
                .iter()
                .all(|&b| b == 0)
        );
        assert_eq!(names.get(slot), "Header 8 xy");
        assert!(report_checksum_is_valid(names.as_report()));
    }
}
