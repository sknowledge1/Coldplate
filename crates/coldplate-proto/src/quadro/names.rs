use std::fmt;
use std::str::FromStr;

use coldplate_i18n::{tr, trf, trn};

use super::settings::{STRUCTURE_VERSION, STRUCTURE_VERSION_OFFSET};
use super::{
    Fan, LedController, MAX_NAME_LEN, NAMES_REPORT_ID, NAMES_REPORT_LEN, NameError, SoftwareSensor,
    TemperatureSensor,
};
use crate::checksum::{report_checksum_is_valid, seal_report};

const FIRST_SLOT: usize = 0x003;
const SLOT_LEN: usize = 24;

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

    fn offset(self) -> usize {
        FIRST_SLOT + SLOT_LEN * self.position()
    }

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
        } else if text == "strip" {
            Some(Self::Strip)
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
    UnknownStructure { found: u16 },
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
            // i18n: {0} and {1} are numbers
            Self::UnknownStructure { found } => f.write_str(&trf(
                "the names use structure version {0}, but only version {1} is understood",
                &[found, &STRUCTURE_VERSION],
            )),
        }
    }
}

impl std::error::Error for NamesError {}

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
        let structure = u16::from_be_bytes([
            report[STRUCTURE_VERSION_OFFSET],
            report[STRUCTURE_VERSION_OFFSET + 1],
        ]);
        if structure != STRUCTURE_VERSION {
            return Err(NamesError::UnknownStructure { found: structure });
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn get(&self, slot: NameSlot) -> String {
        self.report[slot.offset()..slot.offset() + SLOT_LEN]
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
            (fan(4), 0x04B),
            (led(1), 0x0C3),
            (led(8), 0x16B),
            (NameSlot::Flow, 0x183),
            (sensor(1), 0x19B),
            (sensor(4), 0x1E3),
            (NameSlot::Strip, 0x22B),
            (soft(1), 0x243),
            (soft(16), 0x3AB),
        ] {
            assert_eq!(slot.offset(), offset, "{slot}");
            assert_eq!(slot.to_string().parse(), Ok(slot));
        }

        names.set(fan(2), "Radiator").unwrap();
        assert_eq!(
            &names.as_report()[0x01B..0x01B + SLOT_LEN],
            b"Radiator\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
        );
        assert_eq!(names.get(fan(2)), "Radiator");
        assert!(report_checksum_is_valid(names.as_report()));
        assert_eq!(&names.as_report()[..3], &[0x08, 0x00, 0x03]);
        assert!(names.set(fan(1), "x".repeat(24).as_str()).is_err());
        assert!(names.set(fan(1), "Lüfter").is_err());
    }

    #[test]
    fn refuses_a_names_report_of_another_structure() {
        let mut other = blank();
        other[2] = 0x02;
        seal_report(&mut other);
        assert_eq!(
            Names::from_report(&other),
            Err(NamesError::UnknownStructure { found: 2 })
        );
    }
}
