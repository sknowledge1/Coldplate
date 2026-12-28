use std::fmt;
use std::marker::PhantomData;
use std::ops::Range;

use coldplate_i18n::{trf, trn};

use crate::checksum::seal_report;
use crate::report::{ReportError, check_sealed};

const FIRST_SLOT: usize = 0x003;
const SLOT_LEN: usize = 24;

pub const MAX_NAME_LEN: usize = SLOT_LEN - 1;

pub trait Slot: Copy + fmt::Display {
    const REPORT_ID: u8;
    const REPORT_LEN: &'static [usize];
    const STRUCTURE: Option<u16>;

    fn position(self) -> usize;
}

fn range(slot: impl Slot) -> Range<usize> {
    let start = FIRST_SLOT + SLOT_LEN * slot.position();
    start..start + SLOT_LEN
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownSlot(String);

impl fmt::Display for UnknownSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // i18n: {0} is what was asked for, in quotes
        f.write_str(&trf(
            "there is nothing called {0} to name",
            &[&format!("{:?}", self.0)],
        ))
    }
}

impl std::error::Error for UnknownSlot {}

pub(crate) fn find<S: Slot>(
    slots: impl IntoIterator<Item = S>,
    text: &str,
) -> Result<S, UnknownSlot> {
    slots
        .into_iter()
        .find(|slot| slot.to_string() == text)
        .ok_or_else(|| UnknownSlot(text.to_owned()))
}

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
pub struct Names<S> {
    report: Vec<u8>,
    slots: PhantomData<S>,
}

impl<S> fmt::Debug for Names<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Names").finish_non_exhaustive()
    }
}

impl<S: Slot> Names<S> {
    pub fn from_report(report: &[u8]) -> Result<Self, ReportError> {
        check_sealed(report, S::REPORT_ID, S::REPORT_LEN, S::STRUCTURE)?;
        Ok(Self {
            report: report.to_vec(),
            slots: PhantomData,
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn stored(&self, slot: S) -> &[u8] {
        &self.report[range(slot)]
    }

    pub fn get(&self, slot: S) -> String {
        self.stored(slot)
            .iter()
            .take_while(|&&byte| byte != 0)
            .map(|&byte| char::from(byte))
            .collect()
    }

    pub fn set(&mut self, slot: S, name: &str) -> Result<(), NameError> {
        if let Some(character) = name.chars().find(|c| !(' '..='~').contains(c)) {
            return Err(NameError::UnsupportedCharacter(character));
        }
        if name.len() > MAX_NAME_LEN {
            return Err(NameError::TooLong { length: name.len() });
        }
        let field = &mut self.report[range(slot)];
        field.fill(0);
        field[..name.len()].copy_from_slice(name.as_bytes());
        seal_report(&mut self.report);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::str::FromStr;

    use super::*;
    use crate::{d5next, highflow, octo, quadro};

    fn every_slot<S: Slot + FromStr>(count: usize, slots: impl IntoIterator<Item = S>) {
        let mut places = HashSet::new();
        for slot in slots {
            let text = slot.to_string();
            let read = S::from_str(&text).ok().unwrap();
            assert_eq!((read.to_string(), range(read)), (text, range(slot)));
            assert!(range(slot).end <= S::REPORT_LEN[0] - 2);
            places.insert(slot.position());
        }
        assert_eq!(places.len(), count);
        for other in [
            "fan0", "fan08", "fan9", "soft01", "soft17", "Flow", "", " flow",
        ] {
            assert!(S::from_str(other).is_err(), "{other}");
        }
    }

    #[test]
    fn every_name_is_found_by_its_printed_word_and_has_its_own_place() {
        every_slot(42, octo::NameSlot::all());
        every_slot(34, quadro::NameSlot::all());
        every_slot(23, highflow::NameSlot::all());
        every_slot(14, d5next::NameSlot::all());
    }
}
