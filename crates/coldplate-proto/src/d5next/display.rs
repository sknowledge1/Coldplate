use super::*;

pub const DISPLAY_PAGES: u8 = 17;
pub const DISPLAY_CHARTS: u8 = 4;
pub const PAGE_TIME_OFF: i32 = 30;
pub const PAGE_TIMES: std::ops::RangeInclusive<i32> = 3..=29;
pub const CHART_SOURCES: i32 = 16;
pub const CHART_INTERVALS: [i32; 8] = [1, 10, 50, 100, 300, 600, 3000, 6000];
pub const FLOW_UNITS: [i32; 3] = [0, 4, 2];

const TEMPERATURE_UNIT: usize = 0x06;
const FLOW_UNIT: usize = 0x07;
const PAGE_TIME: usize = 0x09;
const PAGES: usize = 0x0A;
const BRIGHTNESS: usize = 0x12;
const IDLE_BRIGHTNESS: usize = 0x13;
const FLAGS: usize = 0x18;
const CHARTS: usize = 0x19;
const SUMMARY_BITS: [u32; 2] = [30, 31];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DisplayField {
    TemperatureUnit,
    FlowUnit,
    Brightness,
    IdleBrightness,
    PageTime,
    Rotate,
    Invert,
    AutoInvert,
    Keys,
    Touch,
    Page(u8),
    ChartSource(u8),
    ChartInterval(u8),
}

enum Place {
    Byte(usize),
    Word(usize),
    Flag { mask: u8, inverted: bool },
    Page(u32),
}

impl DisplayField {
    pub fn all() -> impl Iterator<Item = Self> {
        [
            Self::TemperatureUnit,
            Self::FlowUnit,
            Self::Brightness,
            Self::IdleBrightness,
            Self::PageTime,
            Self::Rotate,
            Self::Invert,
            Self::AutoInvert,
            Self::Keys,
            Self::Touch,
        ]
        .into_iter()
        .chain((1..=DISPLAY_PAGES).map(Self::Page))
        .chain((1..=DISPLAY_CHARTS).flat_map(|n| [Self::ChartSource(n), Self::ChartInterval(n)]))
    }

    pub fn name(self) -> String {
        match self {
            Self::TemperatureUnit => "temperature-unit",
            Self::FlowUnit => "flow-unit",
            Self::Brightness => "brightness",
            Self::IdleBrightness => "idle-brightness",
            Self::PageTime => "page-time",
            Self::Rotate => "rotate",
            Self::Invert => "invert",
            Self::AutoInvert => "auto-invert",
            Self::Keys => "keys",
            Self::Touch => "touch",
            Self::Page(n) => return format!("page{n}"),
            Self::ChartSource(n) => return format!("chart{n}.source"),
            Self::ChartInterval(n) => return format!("chart{n}.interval"),
        }
        .to_owned()
    }

    pub fn named(name: &str) -> Result<Self, String> {
        Self::all()
            .find(|field| field.name() == name)
            .ok_or_else(|| trf("Unknown D5 NEXT display setting “{0}”.", &[&name]))
    }

    pub fn accepts(self, value: i32) -> bool {
        match self {
            Self::FlowUnit => FLOW_UNITS.contains(&value),
            Self::Brightness => (0..=2).contains(&value),
            Self::IdleBrightness => (0..=3).contains(&value),
            Self::PageTime => value == PAGE_TIME_OFF || PAGE_TIMES.contains(&value),
            Self::ChartSource(_) => (0..CHART_SOURCES).contains(&value),
            Self::ChartInterval(_) => CHART_INTERVALS.contains(&value),
            _ => (0..=1).contains(&value),
        }
    }

    pub fn switch(self) -> bool {
        matches!(self.place(), Place::Flag { .. } | Place::Page(_))
    }

    fn place(self) -> Place {
        let flag = |mask, inverted| Place::Flag { mask, inverted };
        let chart = |n: u8| CHARTS + 4 * (usize::from(n) - 1);
        match self {
            Self::TemperatureUnit => Place::Byte(TEMPERATURE_UNIT),
            Self::FlowUnit => Place::Byte(FLOW_UNIT),
            Self::Brightness => Place::Byte(BRIGHTNESS),
            Self::IdleBrightness => Place::Byte(IDLE_BRIGHTNESS),
            Self::PageTime => Place::Byte(PAGE_TIME),
            Self::Rotate => flag(0x01, false),
            Self::Touch => flag(0x02, false),
            Self::Invert => flag(0x04, false),
            Self::AutoInvert => flag(0x08, true),
            Self::Keys => flag(0x10, true),
            Self::Page(n) => {
                let index = usize::from(n) - 1;
                Place::Page(match index.checked_sub(15) {
                    Some(summary) => SUMMARY_BITS[summary],
                    None => index as u32,
                })
            }
            Self::ChartSource(n) => Place::Word(chart(n)),
            Self::ChartInterval(n) => Place::Word(chart(n) + 2),
        }
    }

    pub fn get(self, settings: &Settings) -> i32 {
        let report = &settings.report;
        match self.place() {
            Place::Byte(at) => report[at].into(),
            Place::Word(at) => u16_at(report, at).into(),
            Place::Flag { mask, inverted } => ((report[FLAGS] & mask != 0) != inverted).into(),
            Place::Page(bit) => (settings.shown_pages() & (1 << bit) != 0).into(),
        }
    }
}

impl Settings {
    fn shown_pages(&self) -> u32 {
        (u32::from(u16_at(&self.report, PAGES)) << 16) | u32::from(u16_at(&self.report, PAGES + 2))
    }

    pub fn shows_a_page(&self) -> bool {
        (1..=DISPLAY_PAGES).any(|n| DisplayField::Page(n).get(self) != 0)
    }

    pub fn with_display(&self, field: DisplayField, value: i32) -> Result<Self, String> {
        if !field.accepts(value) {
            return Err(trf(
                "The D5 NEXT display setting “{0}” is outside the known range.",
                &[&field.name()],
            ));
        }
        if !field.accepts(field.get(self)) {
            return Err(trf(
                "The D5 NEXT display setting “{0}” has an unknown value. Coldplate will leave it unchanged.",
                &[&field.name()],
            ));
        }
        let mut next = self.clone();
        let report = &mut next.report;
        match field.place() {
            Place::Byte(at) => report[at] = value as u8,
            Place::Word(at) => report[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes()),
            Place::Flag { mask, inverted } => {
                if (value != 0) != inverted {
                    report[FLAGS] |= mask;
                } else {
                    report[FLAGS] &= !mask;
                }
            }
            Place::Page(bit) => {
                let mut pages = self.shown_pages() & !(1 << bit);
                pages |= (value as u32) << bit;
                report[PAGES..PAGES + 4].copy_from_slice(&pages.to_be_bytes());
            }
        }
        seal_report(report);
        Ok(next)
    }
}

pub(super) fn known_bits(known: &mut [u8]) {
    for field in DisplayField::all() {
        match field.place() {
            Place::Byte(at) => known[at] = 0xFF,
            Place::Word(at) => known[at..at + 2].fill(0xFF),
            Place::Flag { mask, .. } => known[FLAGS] |= mask,
            Place::Page(bit) => {
                for (at, byte) in (PAGES..).zip((1_u32 << bit).to_be_bytes()) {
                    known[at] |= byte;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DisplayField::*;

    fn stored() -> [u8; SETTINGS_REPORT_LEN] {
        let mut report = [0xa5; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x06..0x0e].copy_from_slice(&[0, 0, 0xa5, 10, 0xc0, 0, 0x7f, 0xff]);
        report[0x12..0x14].copy_from_slice(&[2, 2]);
        report[0x18..0x29]
            .copy_from_slice(&[0xe0, 0, 0, 0, 10, 0, 1, 0, 10, 0, 6, 0, 10, 0, 12, 0, 10]);
        seal_report(&mut report);
        report
    }

    #[test]
    fn each_display_edit_changes_only_its_own_bits_and_the_checksum() {
        let report = stored();
        let original = Settings::from_report(&report).unwrap();
        for (field, value, at, bytes) in [
            (TemperatureUnit, 1, 0x06, vec![1]),
            (FlowUnit, 4, 0x07, vec![4]),
            (FlowUnit, 2, 0x07, vec![2]),
            (PageTime, 3, 0x09, vec![3]),
            (PageTime, PAGE_TIME_OFF, 0x09, vec![0x1e]),
            (Brightness, 0, 0x12, vec![0]),
            (IdleBrightness, 3, 0x13, vec![3]),
            (Rotate, 1, 0x18, vec![0xe1]),
            (Touch, 1, 0x18, vec![0xe2]),
            (Invert, 1, 0x18, vec![0xe4]),
            (AutoInvert, 0, 0x18, vec![0xe8]),
            (Keys, 0, 0x18, vec![0xf0]),
            (Page(1), 0, 0x0d, vec![0xfe]),
            (Page(8), 0, 0x0d, vec![0x7f]),
            (Page(9), 0, 0x0c, vec![0x7e]),
            (Page(15), 0, 0x0c, vec![0x3f]),
            (Page(16), 0, 0x0a, vec![0x80]),
            (Page(17), 0, 0x0a, vec![0x40]),
            (ChartSource(1), 15, 0x19, vec![0, 15]),
            (ChartInterval(1), 1, 0x1b, vec![0, 1]),
            (ChartSource(4), 1, 0x25, vec![0, 1]),
            (ChartInterval(4), 6000, 0x27, vec![0x17, 0x70]),
        ] {
            let changed = original.with_display(field, value).unwrap();
            let mut expected = report;
            expected[at..at + bytes.len()].copy_from_slice(&bytes);
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected, "{}", field.name());
            assert_eq!(field.get(&changed), value);
            assert_eq!(DisplayField::named(&field.name()), Ok(field));
            assert_eq!(
                changed.with_display(field, field.get(&original)).unwrap(),
                original
            );
            assert!(original.unexplained_differences(&changed).is_empty());
        }
    }

    #[test]
    fn unknown_display_values_are_refused_and_kept() {
        let mut report = stored();
        let original = Settings::from_report(&report).unwrap();
        for (field, value) in [
            (TemperatureUnit, 2),
            (FlowUnit, 1),
            (Brightness, 3),
            (IdleBrightness, 4),
            (PageTime, 2),
            (PageTime, 31),
            (Rotate, 2),
            (Page(3), -1),
            (ChartSource(2), 16),
            (ChartInterval(2), 5),
        ] {
            assert!(original.with_display(field, value).is_err());
        }
        for name in ["page0", "page18", "chart5.source", "menu-lock"] {
            assert!(DisplayField::named(name).is_err());
        }
        report[0x09] = 61;
        report[0x0a..0x0e].fill(0);
        seal_report(&mut report);
        let unknown = Settings::from_report(&report).unwrap();
        assert!(unknown.with_display(PageTime, 10).is_err());
        assert!(unknown.with_display(Rotate, 1).is_ok());
        assert!(!unknown.shows_a_page());
        assert!(unknown.with_display(Page(17), 1).unwrap().shows_a_page());
    }
}
