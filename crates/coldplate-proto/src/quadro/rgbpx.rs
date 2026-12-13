use std::fmt;

use super::setting::Layout;
use super::{Kind, LedColour, LedController, LedThreshold, Setting, Settings};
use crate::octo::{HUE_STEPS, Hsv, LED_RECORD_LEN, LedRecord, STRIP_LEDS, numbered};

pub(super) fn base(led: LedController) -> usize {
    0x18d + LED_RECORD_LEN * led.index()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LedField {
    FirstLed,
    LedCount,
    Fade,
    Blink,
    BySource,
    Source,
    Threshold(LedThreshold),
    Hue(LedColour),
    Saturation(LedColour),
    Value(LedColour),
}

impl LedField {
    pub(super) fn fields() -> impl Iterator<Item = Self> {
        [
            Self::FirstLed,
            Self::LedCount,
            Self::Fade,
            Self::Blink,
            Self::BySource,
            Self::Source,
        ]
        .into_iter()
        .chain(LedThreshold::all().map(Self::Threshold))
        .chain(LedColour::all().flat_map(|c| [Self::Hue(c), Self::Saturation(c), Self::Value(c)]))
    }

    pub(super) fn layout(self, led: LedController) -> Layout {
        let at = base(led);
        match self {
            Self::FirstLed => Layout::U8(at + 1),
            Self::LedCount => Layout::U8(at + 2),
            Self::Fade => Layout::Bit8 {
                offset: at + 5,
                mask: 1,
            },
            Self::Blink => Layout::Bit8 {
                offset: at + 5,
                mask: 2,
            },
            Self::BySource => Layout::Bit8 {
                offset: at + 4,
                mask: 0x40,
            },
            Self::Source => Layout::U16(at + 6),
            Self::Threshold(t) => Layout::I16(at + 26 + 2 * t.index()),
            Self::Hue(c) => Layout::U16(at + 46 + 4 * c.index()),
            Self::Saturation(c) => Layout::U8(at + 48 + 4 * c.index()),
            Self::Value(c) => Layout::U8(at + 49 + 4 * c.index()),
        }
    }

    pub(super) fn kind(self) -> Kind {
        let number = |min, max| Kind::Number {
            decimals: 0,
            unit: "",
            min,
            max,
        };
        match self {
            Self::FirstLed => number(0, STRIP_LEDS - 1),
            Self::LedCount => number(1, STRIP_LEDS),
            Self::Fade | Self::Blink | Self::BySource => Kind::Switch,
            Self::Source => Kind::Source,
            Self::Threshold(_) => number(i16::MIN.into(), i16::MAX.into()),
            Self::Hue(_) => number(0, HUE_STEPS - 1),
            Self::Saturation(_) | Self::Value(_) => number(0, 255),
        }
    }

    pub(super) fn parse(parts: &[&str]) -> Option<Self> {
        let colour = |s: &str| numbered(s, "colour").and_then(LedColour::from_number);
        Some(match parts {
            ["first-led"] => Self::FirstLed,
            ["led-count"] => Self::LedCount,
            ["fade"] => Self::Fade,
            ["blink"] => Self::Blink,
            ["brightness-by-source"] => Self::BySource,
            ["source"] => Self::Source,
            [name] => Self::Threshold(LedThreshold::from_number(numbered(name, "threshold")?)?),
            [name, "hue"] => Self::Hue(colour(name)?),
            [name, "saturation"] => Self::Saturation(colour(name)?),
            [name, "value"] => Self::Value(colour(name)?),
            _ => return None,
        })
    }
}

impl fmt::Display for LedField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FirstLed => f.write_str("first-led"),
            Self::LedCount => f.write_str("led-count"),
            Self::Fade => f.write_str("fade"),
            Self::Blink => f.write_str("blink"),
            Self::BySource => f.write_str("brightness-by-source"),
            Self::Source => f.write_str("source"),
            Self::Threshold(t) => write!(f, "threshold{}", t.number()),
            Self::Hue(c) => write!(f, "colour{}.hue", c.number()),
            Self::Saturation(c) => write!(f, "colour{}.saturation", c.number()),
            Self::Value(c) => write!(f, "colour{}.value", c.number()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lighting {
    Single,
    Switch {
        thresholds: usize,
        flow: bool,
        low: i16,
        high: i16,
    },
}

impl Lighting {
    pub fn of(record: &LedRecord) -> Option<Self> {
        if record.strip != 0 {
            return None;
        }
        match record.effect {
            1 => Some(Self::Single),
            0x12 if record.source <= 4 && record.speed.from < record.speed.to => {
                let thresholds = LedThreshold::from_number(record.parameters[0] as usize)?.number();
                Some(Self::Switch {
                    thresholds,
                    flow: record.source == 4,
                    low: record.speed.from,
                    high: record.speed.to,
                })
            }
            _ => None,
        }
    }

    pub fn thresholds(self) -> usize {
        match self {
            Self::Single => 0,
            Self::Switch { thresholds, .. } => thresholds,
        }
    }

    fn supports(self, field: LedField) -> bool {
        match field {
            LedField::FirstLed | LedField::LedCount => true,
            LedField::Source => matches!(self, Self::Switch { flow: false, .. }),
            LedField::BySource | LedField::Fade | LedField::Blink => self != Self::Single,
            LedField::Threshold(t) => t.number() <= self.thresholds(),
            LedField::Hue(c) | LedField::Saturation(c) | LedField::Value(c) => {
                c.index() <= self.thresholds()
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SingleColour {
    pub first_led: u8,
    pub led_count: u8,
    pub colour: Hsv,
}

impl SingleColour {
    pub fn from_record(record: &LedRecord) -> Option<Self> {
        let single = Self {
            first_led: record.first_led,
            led_count: record.led_count,
            colour: record.colours[0],
        };
        (single.record()? == *record).then_some(single)
    }

    pub fn record(self) -> Option<LedRecord> {
        if self.led_count == 0
            || i32::from(self.first_led) + i32::from(self.led_count) > STRIP_LEDS
            || i32::from(self.colour.hue) >= HUE_STEPS
        {
            return None;
        }
        let mut record = Self::empty_slot();
        record.effect = 1;
        record.first_led = self.first_led;
        record.led_count = self.led_count;
        record.speed.at_from = 0;
        record.speed.at_to = 255;
        record.brightness.at_to = 255;
        record.colours[0] = self.colour;
        Some(record)
    }

    pub fn empty_slot() -> LedRecord {
        let mut record = LedRecord::removed(0);
        record.brightness.at_to = 100;
        record
    }
}

impl Settings {
    pub fn led(&self, led: LedController) -> LedRecord {
        let start = base(led);
        LedRecord::parse(&self.as_report()[start..start + LED_RECORD_LEN])
            .unwrap_or_else(|| LedRecord::removed(0))
    }

    pub fn supports(&self, setting: Setting) -> bool {
        match setting {
            Setting::Led(led, field) => {
                Lighting::of(&self.led(led)).is_some_and(|l| l.supports(field))
            }
            _ => true,
        }
    }

    pub(super) fn shared_settings(&self, other: &Self) -> impl Iterator<Item = Setting> {
        let mut shared = [None; LedController::COUNT];
        for led in LedController::all() {
            let first = Lighting::of(&self.led(led));
            if first == Lighting::of(&other.led(led)) {
                shared[led.index()] = first;
            }
        }
        Setting::all()
            .into_iter()
            .filter(move |setting| match *setting {
                Setting::Led(led, field) => shared[led.index()].is_some_and(|l| l.supports(field)),
                _ => true,
            })
    }
}
