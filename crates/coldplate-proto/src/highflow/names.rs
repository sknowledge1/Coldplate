// Parts of this file are derived from aqdctl (https://github.com/detrophy/aqdctl,
// commit 7283d18), Copyright (C) 2026 detrophy, licensed GPL-3.0-or-later.

use std::fmt;
use std::str::FromStr;

use super::{LedController, NAMES_REPORT_ID, NAMES_REPORT_LEN, SoftwareSensor};
use crate::checksum::{report_checksum_is_valid, seal_report};
use crate::octo::{MAX_NAME_LEN, NameError, NamesError};

const FIRST_SLOT: usize = 0x003;
const SLOT_LEN: usize = 24;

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

    fn offset(self) -> usize {
        FIRST_SLOT + SLOT_LEN * self.position()
    }

    pub fn all() -> Vec<Self> {
        let mut all: Vec<Self> = LedController::all().map(Self::LedController).collect();
        all.extend(READINGS);
        all.extend(SoftwareSensor::all().map(Self::SoftwareSensor));
        all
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseNameSlotError(String);

impl fmt::Display for ParseNameSlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "there is nothing called {:?} to name", self.0)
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
        let slot = if let Some(slot) = READINGS.into_iter().find(|slot| slot.to_string() == text) {
            Some(slot)
        } else if let Some(number) = numbered("led") {
            LedController::from_number(number).map(Self::LedController)
        } else if let Some(number) = numbered("soft") {
            SoftwareSensor::from_number(number).map(Self::SoftwareSensor)
        } else {
            None
        };
        slot.ok_or_else(|| ParseNameSlotError(text.to_string()))
    }
}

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
            (led(8), 0x16B),
            (NameSlot::Internal, 0x183),
            (NameSlot::WaterQuality, 0x213),
            (soft(1), 0x243),
            (soft(8), 0x2EB),
        ] {
            assert_eq!(slot.offset(), offset, "{slot}");
            assert_eq!(slot.to_string().parse(), Ok(slot));
        }

        names.set(NameSlot::Internal, "Cold Point").unwrap();
        assert_eq!(
            &names.as_report()[0x183..0x183 + 24],
            b"Cold Point\0\0\0\0\0\0\0\0\0\0\0\0\0\0"
        );
        assert!(report_checksum_is_valid(names.as_report()));
        assert!(names.set(soft(8), "x".repeat(24).as_str()).is_err());
        assert_eq!(soft(8).offset() + SLOT_LEN, NAMES_REPORT_LEN - 2);
    }
}
