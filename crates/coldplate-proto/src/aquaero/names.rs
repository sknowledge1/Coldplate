use std::fmt;

use coldplate_i18n::{tr, trf};

use crate::checksum::{report_checksum_is_valid, seal_report};

pub const NAME_REPORT_LEN: usize = 28;
pub const NAME_BLOCKS: usize = 3;
pub const NAME_PAGES: usize = 4;
pub const LONGEST_STORED_NAME: usize = 23;
pub const NAMES_REPORT_ID: u8 = 0x0C;

const NAME_REPORT_ID: u8 = 0x0A;
const REQUEST_REPORT_ID: u8 = 0x09;
const PAGE_REPORT_LEN: usize = 1038;
const FIRST_ADDRESS: u32 = 0x0009_4000;
const BLOCK_LEN: u32 = 0x1000;
const PAGE_LEN: usize = 1024;
const SLOT_LEN: usize = LONGEST_STORED_NAME + 1;
const SLOT_COUNT: usize = 512;

/// The characters of Windows-1252 from 0x80 on where it differs from Latin-1.
const HIGH: [Option<char>; 32] = [
    Some('€'),
    None,
    Some('‚'),
    Some('ƒ'),
    Some('„'),
    Some('…'),
    Some('†'),
    Some('‡'),
    Some('ˆ'),
    Some('‰'),
    Some('Š'),
    Some('‹'),
    Some('Œ'),
    None,
    Some('Ž'),
    None,
    None,
    Some('‘'),
    Some('’'),
    Some('“'),
    Some('”'),
    Some('•'),
    Some('–'),
    Some('—'),
    Some('˜'),
    Some('™'),
    Some('š'),
    Some('›'),
    Some('œ'),
    None,
    Some('ž'),
    Some('Ÿ'),
];

fn character(byte: u8) -> Option<char> {
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        0..0x20 | 0x7F => None,
        _ => Some(char::from(byte)),
    }
}

fn byte(character: char) -> Option<u8> {
    match u8::try_from(character) {
        Ok(0x20..=0x7E | 0xA0..) => u8::try_from(character).ok(),
        _ => HIGH
            .iter()
            .position(|&high| high == Some(character))
            .and_then(|at| u8::try_from(0x80 + at).ok()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    Character(char),
    Length,
    Empty,
    Page,
    Slot,
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            Self::Character(character) => {
                trf("The aquaero cannot store the character {0}.", &[character])
            }
            Self::Length => trf(
                "A name on the aquaero can have up to {0} characters.",
                &[&LONGEST_STORED_NAME],
            ),
            Self::Empty => tr("A name on the aquaero cannot be empty."),
            Self::Page | Self::Slot => {
                tr("The aquaero's answer about its names was not as expected.")
            }
        })
    }
}

impl std::error::Error for NameError {}

/// One name as the aquaero keeps it: text, then zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredName([u8; SLOT_LEN]);

impl StoredName {
    pub fn new(text: &str) -> Result<Self, NameError> {
        let mut slot = [0; SLOT_LEN];
        if text.is_empty() {
            return Err(NameError::Empty);
        }
        if text.chars().count() > LONGEST_STORED_NAME {
            return Err(NameError::Length);
        }
        for (place, character) in slot.iter_mut().zip(text.chars()) {
            *place = byte(character).ok_or(NameError::Character(character))?;
        }
        Ok(Self(slot))
    }

    fn text_len(&self) -> usize {
        self.0.iter().position(|&b| b == 0).unwrap_or(SLOT_LEN)
    }

    /// Whether the report for one name can store exactly these bytes.
    pub fn can_be_sent(&self) -> bool {
        self.0[self.text_len()..].iter().all(|&b| b == 0) && self.0[SLOT_LEN - 1] == 0
    }

    pub fn text(&self) -> String {
        self.0[..self.text_len()]
            .iter()
            .map(|&byte| character(byte).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }
}

/// `block` counts from 0 and is below `NAME_BLOCKS`.
pub fn names_request(block: usize, number: u16) -> Vec<u8> {
    let mut report = vec![0; PAGE_REPORT_LEN];
    report[..2].copy_from_slice(&[REQUEST_REPORT_ID, 1]);
    report[2..6].copy_from_slice(&address(block * NAME_PAGES).to_be_bytes());
    report[6..10].copy_from_slice(&BLOCK_LEN.to_be_bytes());
    report[1034..1036].copy_from_slice(&number.to_be_bytes());
    report
}

fn address(page: usize) -> u32 {
    FIRST_ADDRESS + (page * PAGE_LEN) as u32
}

/// All names of an aquaero 6, read together.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredNames(Vec<u8>);

impl fmt::Debug for StoredNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StoredNames")
    }
}

/// The pages of an answer as they come in, each one checked.
#[derive(Default)]
pub struct NamePages(Vec<u8>);

impl NamePages {
    /// `number` is the one of the request this page answers.
    pub fn take(&mut self, report: &[u8], number: u16) -> Result<(), NameError> {
        let page = self.0.len() / PAGE_LEN;
        let turn = (page % NAME_PAGES) as u16 + 1;
        let fits = report.len() == PAGE_REPORT_LEN
            && page < NAME_BLOCKS * NAME_PAGES
            && report[..2] == [NAMES_REPORT_ID, 1]
            && report[2..6] == address(page).to_be_bytes()
            && report[6..10] == (PAGE_LEN as u32).to_be_bytes()
            && report[1034..1036] == number.wrapping_add(turn).to_be_bytes()
            && report_checksum_is_valid(report);
        if !fits {
            return Err(NameError::Page);
        }
        self.0.extend_from_slice(&report[10..10 + PAGE_LEN]);
        Ok(())
    }

    pub fn names(self) -> Result<StoredNames, NameError> {
        if self.0.len() != NAME_BLOCKS * NAME_PAGES * PAGE_LEN {
            return Err(NameError::Page);
        }
        let names = StoredNames(self.0);
        if (0..SLOT_COUNT).any(|slot| names.slot(slot).0[SLOT_LEN - 1] != 0) {
            return Err(NameError::Slot);
        }
        Ok(names)
    }
}

impl StoredNames {
    fn slot(&self, slot: usize) -> StoredName {
        let mut bytes = [0; SLOT_LEN];
        bytes.copy_from_slice(&self.0[SLOT_LEN * slot..SLOT_LEN * (slot + 1)]);
        StoredName(bytes)
    }

    pub fn name(&self, place: NamePlace) -> StoredName {
        self.slot(usize::from(place.0))
    }

    /// Whether these are the names of `before`, of which only the changed ones may differ, each
    /// with its old or its new name.
    pub fn follows(&self, before: &Self, changes: &[(NamePlace, StoredName)]) -> bool {
        (0..SLOT_COUNT).all(|slot| {
            let now = self.slot(slot);
            now == before.slot(slot)
                || changes
                    .iter()
                    .any(|(place, name)| usize::from(place.0) == slot && *name == now)
        }) && self.0[SLOT_LEN * SLOT_COUNT..] == before.0[SLOT_LEN * SLOT_COUNT..]
    }

    /// Made-up names for a simulated aquaero.
    pub fn sample(text: &str) -> Self {
        let mut bytes = vec![0; NAME_BLOCKS * NAME_PAGES * PAGE_LEN];
        for (slot, bytes) in bytes
            .as_chunks_mut::<SLOT_LEN>()
            .0
            .iter_mut()
            .enumerate()
            .take(0x11B)
        {
            let name = NamePlace(slot as u16)
                .default_text()
                .unwrap_or_else(|| format!("{text} {slot}"));
            for (byte, text) in bytes.iter_mut().zip(name.bytes()) {
                *byte = text;
            }
        }
        Self(bytes)
    }

    /// Stores the name of this report, as an aquaero 6 does.
    pub fn take_report(&mut self, report: &[u8]) {
        let slot = usize::from(u16::from_be_bytes([report[1], report[2]]));
        self.0[SLOT_LEN * slot..SLOT_LEN * (slot + 1)].copy_from_slice(&report[4..]);
    }

    /// The answer an aquaero 6 gives to this request, for the simulated one.
    pub fn pages(&self, block: usize, number: u16) -> impl Iterator<Item = Vec<u8>> + '_ {
        (0..NAME_PAGES).map(move |turn| {
            let page = block * NAME_PAGES + turn;
            let mut report = vec![0; PAGE_REPORT_LEN];
            report[..2].copy_from_slice(&[NAMES_REPORT_ID, 1]);
            report[2..6].copy_from_slice(&address(page).to_be_bytes());
            report[6..10].copy_from_slice(&(PAGE_LEN as u32).to_be_bytes());
            report[10..10 + PAGE_LEN]
                .copy_from_slice(&self.0[PAGE_LEN * page..PAGE_LEN * (page + 1)]);
            report[1034..1036].copy_from_slice(&number.wrapping_add(turn as u16 + 1).to_be_bytes());
            seal_report(&mut report);
            report
        })
    }
}

/// Where the aquaero keeps the name of one sensor, output or controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NamePlace(u16);

/// The kinds of names, each with its first place and how many there are.
const KINDS: [(&str, u16, u16); 10] = [
    ("temp", 0x10, 16),
    ("soft", 0x20, 8),
    ("virtual", 0x28, 4),
    ("aquabus", 0x2C, 16),
    ("fan", 0x50, 12),
    ("flow", 0x5C, 14),
    ("pid", 0x6E, 8),
    ("curve", 0x76, 4),
    ("two-point", 0x7A, 16),
    ("preset", 0x8A, 32),
];

impl NamePlace {
    pub fn all() -> impl Iterator<Item = Self> {
        KINDS
            .into_iter()
            .flat_map(|(_, first, count)| (first..first + count).map(Self))
    }

    /// From a key such as `fan3`, counted from 1.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::all().find(|place| place.key() == key)
    }

    pub fn key(self) -> String {
        let (kind, number) = self.kind();
        format!("{kind}{number}")
    }

    fn kind(self) -> (&'static str, u16) {
        KINDS
            .into_iter()
            .find(|(_, first, count)| (*first..first + count).contains(&self.0))
            .map_or(("", 0), |(kind, first, _)| (kind, self.0 - first + 1))
    }

    /// The text an aquaero 6 keeps here before anyone names it. Known from one aquaero with
    /// English texts, and unknown for curves.
    fn default_text(self) -> Option<String> {
        let (kind, n) = self.kind();
        Some(match (kind, n) {
            ("temp", 1..=8) => format!("Sensor {n}"),
            ("temp", _) => format!("poweradjust {}", n - 8),
            ("soft", _) => format!("Software sensor {n}"),
            ("virtual", _) => format!("Virtual temperature {n}"),
            ("aquabus", 1..=8) => {
                let side = if n % 2 == 1 { "external" } else { "internal" };
                format!("mps {} {side}", n.div_ceil(2))
            }
            ("aquabus", 9..=12) => {
                let side = if n % 2 == 1 { "a" } else { "b" };
                format!("Pump {}{side}", (n - 8).div_ceil(2))
            }
            ("aquabus", _) => format!("calitemp {}", n - 12),
            ("fan", _) => format!("Fan {n}"),
            ("flow", _) => format!("Flow {n}"),
            ("pid", _) => format!("Set point contr. {n}"),
            ("two-point", _) => format!("Two point contr. {n}"),
            ("preset", _) => format!("Preset value {n}"),
            _ => return None,
        })
    }

    /// Whether someone gave this name. A text typed exactly like the default counts as none.
    pub fn is_own(self, name: &StoredName) -> bool {
        let text = name.text();
        !text.is_empty() && self.default_text().as_ref() != Some(&text)
    }

    /// The report that stores this name, for a name that `can_be_sent`.
    pub fn report(self, name: &StoredName) -> [u8; NAME_REPORT_LEN] {
        let mut report = [0; NAME_REPORT_LEN];
        report[0] = NAME_REPORT_ID;
        report[1..3].copy_from_slice(&self.0.to_be_bytes());
        report[4..].copy_from_slice(&name.0);
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored() -> StoredNames {
        StoredNames::sample("Name")
    }

    fn read(names: &StoredNames, number: u16) -> Result<StoredNames, NameError> {
        let mut pages = NamePages::default();
        for block in 0..NAME_BLOCKS {
            for page in names.pages(block, number) {
                pages.take(&page, number)?;
            }
        }
        pages.names()
    }

    #[test]
    fn the_three_requests_are_the_recorded_ones() {
        for (block, address) in [[0, 9, 0x40, 0], [0, 9, 0x50, 0], [0, 9, 0x60, 0]]
            .into_iter()
            .enumerate()
        {
            let request = names_request(block, 0xABCD);
            assert_eq!(request.len(), 1038);
            assert_eq!(request[..2], [9, 1]);
            assert_eq!(request[2..6], address);
            assert_eq!(request[6..10], [0, 0, 0x10, 0]);
            assert!(request[10..1034].iter().all(|&b| b == 0));
            assert_eq!(request[1034..], [0xAB, 0xCD, 0, 0]);
        }
    }

    #[test]
    fn an_answer_is_read_whole_also_across_pages_and_a_number_that_starts_again() {
        let names = stored();
        for number in [0, 0x1234, u16::MAX - 1, u16::MAX] {
            assert_eq!(read(&names, number), Ok(names.clone()));
        }
        // Slot 0x2A is split between the first and the second page.
        assert_eq!(names.slot(0x2A).text(), "Virtual temperature 3");
        assert_eq!(names.name(NamePlace(0x77)).text(), "Name 119");
    }

    #[test]
    fn anything_unexpected_in_an_answer_takes_no_names() {
        let names = stored();
        let good: Vec<_> = (0..NAME_BLOCKS)
            .flat_map(|block| names.pages(block, 9))
            .collect();
        let take = |reports: &[Vec<u8>]| {
            let mut pages = NamePages::default();
            for report in reports {
                pages.take(report, 9)?;
            }
            pages.names()
        };
        assert!(take(&good).is_ok());
        assert_eq!(take(&good[..11]), Err(NameError::Page));
        let mut twice = good.clone();
        twice.push(good[11].clone());
        assert_eq!(take(&twice), Err(NameError::Page));
        let mut order = good.clone();
        order.swap(4, 5);
        assert_eq!(take(&order), Err(NameError::Page));
        for at in [0, 1, 4, 5, 8, 10, 1033, 1035, 1037] {
            let mut reports = good.clone();
            reports[6][at] ^= 1;
            assert_eq!(take(&reports), Err(NameError::Page), "{at}");
            if at > 0 && at < 1036 && at != 10 && at != 1033 {
                seal_report(&mut reports[6]);
                assert_eq!(take(&reports), Err(NameError::Page), "{at} sealed");
            }
        }
        let mut short = good;
        short[3].pop();
        assert_eq!(take(&short), Err(NameError::Page));
        let mut full = names;
        full.0[SLOT_LEN * 0x50..SLOT_LEN * 0x51].fill(b'A');
        assert_eq!(read(&full, 9), Err(NameError::Slot));
    }

    #[test]
    fn a_name_is_sent_as_recorded_and_only_if_the_aquaero_can_store_it() {
        let place = NamePlace::from_key("fan1").unwrap();
        let mut expected = [0; 28];
        expected[..13].copy_from_slice(b"\x0A\x00\x50\x00F\xFCr 40\xB0 \x80");
        assert_eq!(
            place.report(&StoredName::new("Für 40° €").unwrap()),
            expected
        );
        let longest = "ä".repeat(LONGEST_STORED_NAME);
        let name = StoredName::new(&longest).unwrap();
        assert_eq!(name.text(), longest);
        assert!(name.can_be_sent());
        assert_eq!(place.report(&name)[26..], [0xE4, 0]);
        for (text, error) in [
            ("ΔT", NameError::Character('Δ')),
            ("Water ↑", NameError::Character('↑')),
            ("A\nB", NameError::Character('\n')),
            ("A\u{81}", NameError::Character('\u{81}')),
            ("", NameError::Empty),
        ] {
            assert_eq!(StoredName::new(text), Err(error));
        }
        let long = StoredName::new(&"A".repeat(LONGEST_STORED_NAME + 1));
        assert_eq!(long, Err(NameError::Length));
    }

    #[test]
    fn every_byte_of_the_character_set_comes_back_as_it_was() {
        let known = (0..=u8::MAX).filter(|&b| character(b).is_some());
        assert_eq!(known.clone().count(), 95 + 27 + 96);
        for known in known {
            assert_eq!(character(known).and_then(byte), Some(known), "{known:#04x}");
        }
    }

    #[test]
    fn each_key_has_its_recorded_place() {
        for (key, place) in [
            ("temp1", 0x10),
            ("temp11", 0x1A),
            ("soft8", 0x27),
            ("virtual4", 0x2B),
            ("aquabus16", 0x3B),
            ("fan5", 0x54),
            ("fan12", 0x5B),
            ("flow3", 0x5E),
            ("pid1", 0x6E),
            ("curve2", 0x77),
            ("two-point1", 0x7A),
            ("preset32", 0xA9),
        ] {
            assert_eq!(NamePlace::from_key(key), Some(NamePlace(place)), "{key}");
        }
        for key in ["pump1", "fan0", "fan13", "temp17", "", "fan01"] {
            assert_eq!(NamePlace::from_key(key), None, "{key}");
        }
        let places: Vec<_> = NamePlace::all().collect();
        assert!(places.is_sorted());
        assert!(places.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn a_default_text_is_not_an_own_name() {
        let own = |key: &str, text: &str| {
            let name = StoredName::new(text).unwrap();
            NamePlace::from_key(key).unwrap().is_own(&name)
        };
        for (key, text) in [
            ("fan9", "Fan 9"),
            ("temp2", "Sensor 2"),
            ("temp10", "poweradjust 2"),
            ("aquabus3", "mps 2 external"),
            ("aquabus12", "Pump 2b"),
            ("aquabus13", "calitemp 1"),
            ("pid5", "Set point contr. 5"),
            ("preset4", "Preset value 4"),
        ] {
            assert!(!own(key, text), "{key}");
            assert!(own(key, "Radiator"), "{key}");
        }
        assert!(own("fan9", "Fan 8"));
        assert!(own("curve1", "Curve 1"));
        assert!(!NamePlace(0x50).is_own(&StoredName([0; SLOT_LEN])));
    }

    #[test]
    fn a_new_name_is_told_from_any_other_change() {
        let (before, place) = (stored(), NamePlace(0x54));
        let name = StoredName::new("Radiator").unwrap();
        let changes = [(place, name)];
        let mut after = before.clone();
        assert!(after.follows(&before, &changes));
        after.take_report(&place.report(&name));
        assert_eq!(after.name(place), name);
        assert!(after.follows(&before, &changes));
        assert!(!after.follows(&before, &[]));
        for other in [
            SLOT_LEN * 0x54,
            SLOT_LEN * 0x54 - 2,
            SLOT_LEN * 0x55,
            SLOT_LEN * SLOT_COUNT - 2,
        ] {
            let mut more = after.clone();
            more.0[other] ^= 1;
            assert!(!more.follows(&before, &changes), "{other}");
        }
    }

    #[test]
    fn a_slot_with_more_after_its_end_cannot_be_sent_back() {
        let mut slot = [0; SLOT_LEN];
        slot[..3].copy_from_slice(b"A\0B");
        let name = StoredName(slot);
        assert_eq!(name.text(), "A");
        assert!(!name.can_be_sent());
    }
}
