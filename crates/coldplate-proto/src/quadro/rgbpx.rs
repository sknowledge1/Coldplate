use std::fmt;

use super::setting::Layout;
use super::{Kind, LedColour, LedController, LedThreshold, Setting, Settings};
use crate::octo::{Curve, Effect, HUE_STEPS, Hsv, LED_RECORD_LEN, LedRecord, STRIP_LEDS, numbered};

pub(super) fn base(led: LedController) -> usize {
    0x18d + LED_RECORD_LEN * led.index()
}

fn led_record(led: LedController) -> std::ops::Range<usize> {
    base(led)..base(led) + LED_RECORD_LEN
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LedField {
    FirstLed,
    LedCount,
    Speed,
    Smoothing,
    ChangeSpeed,
    Width,
    Range,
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
            Self::Speed,
            Self::Smoothing,
            Self::ChangeSpeed,
            Self::Width,
            Self::Range,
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
            Self::Speed => Layout::I16(at + 22),
            Self::Smoothing | Self::Range => Layout::I16(at + 24),
            Self::Width => Layout::I16(at + 26),
            Self::ChangeSpeed => Layout::I16(at + 30),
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
            Self::Speed | Self::Smoothing | Self::Range => number(0, 100),
            Self::Width | Self::ChangeSpeed => number(1, 100),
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
            ["speed"] => Self::Speed,
            ["smoothing"] => Self::Smoothing,
            ["change-speed"] => Self::ChangeSpeed,
            ["width"] => Self::Width,
            ["rainbow-range"] => Self::Range,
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
            Self::Speed => f.write_str("speed"),
            Self::Smoothing => f.write_str("smoothing"),
            Self::ChangeSpeed => f.write_str("change-speed"),
            Self::Width => f.write_str("width"),
            Self::Range => f.write_str("rainbow-range"),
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
    RotatingRainbow,
    Blinking {
        colours: usize,
    },
    Scanner,
    ColourSequence,
    Switch {
        thresholds: usize,
        flow: bool,
        low: i16,
        high: i16,
    },
}

impl Lighting {
    pub fn of(record: &LedRecord) -> Option<Self> {
        let lighting = Self::layout(record)?;
        if lighting.animated() && !Self::on_strip(record) {
            return None;
        }
        Some(lighting)
    }

    pub fn foreign(code: u8) -> Option<Effect> {
        Effect::from_code(code).filter(|_| !matches!(code, 1 | 3 | 4 | 8 | 0x0B | 0x12))
    }

    fn on_strip(record: &LedRecord) -> bool {
        record.led_count != 0
            && i32::from(record.first_led) + i32::from(record.led_count) <= STRIP_LEDS
    }

    pub(super) fn for_copy(record: &LedRecord) -> Option<Self> {
        Self::layout(record).filter(|effect| *effect != Self::Single && Self::on_strip(record))
    }

    fn layout(record: &LedRecord) -> Option<Self> {
        if record.strip != 0 {
            return None;
        }
        match record.effect {
            1 => Some(Self::Single),
            3 | 4 | 8 | 0x0B => Self::animation(record),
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

    fn animation(record: &LedRecord) -> Option<Self> {
        let curve = Curve {
            from: 0,
            to: 1000,
            at_from: 1,
            at_to: 255,
        };
        let speed = record.speed.at_to;
        if record.source != 0xffff
            || (record.rising, record.falling) != (15, 25)
            || record.brightness != curve
            || !matches!(speed, 100 | 255)
            || record.speed
                != (Curve {
                    at_to: speed,
                    ..curve
                })
        {
            return None;
        }
        let params = &record.parameters;
        let (effect, used) = match (record.effect, record.flags, speed) {
            (3, 0, 255) => (Self::RotatingRainbow, 2),
            (4, 6, _) if matches!(params[1], 2 | 5) => (
                Self::Blinking {
                    colours: params[1] as usize,
                },
                2,
            ),
            (8, 0, _) => (Self::Scanner, 3),
            (0x0B, 0, 255) | (0x0B, 8, 100) if params[2..4] == [1, 6] => (Self::ColourSequence, 5),
            _ => return None,
        };
        let (editable, hidden) = record.colours.split_at(effect.colours());
        if params[used..].iter().any(|&v| v != 0)
            || effect
                .parameters()
                .iter()
                .any(|&(_, index, min, max)| !(min..=max).contains(&i32::from(params[index])))
            || editable.iter().any(|c| i32::from(c.hue) >= HUE_STEPS)
            || hidden.iter().any(|&c| c != Hsv::RED)
        {
            return None;
        }
        Some(effect)
    }

    pub fn animated(self) -> bool {
        !matches!(self, Self::Single | Self::Switch { .. })
    }

    pub fn colours(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Switch { thresholds, .. } => thresholds + 1,
            Self::RotatingRainbow => 0,
            Self::Blinking { colours } => colours + 1,
            Self::Scanner => 3,
            Self::ColourSequence => 6,
        }
    }

    pub fn parameters(self) -> &'static [(LedField, usize, i32, i32)] {
        match self {
            Self::RotatingRainbow => &[(LedField::Speed, 0, 0, 100), (LedField::Range, 1, 0, 100)],
            Self::Blinking { .. } => &[(LedField::Speed, 0, 1, 100)],
            Self::Scanner => &[
                (LedField::Speed, 0, 0, 100),
                (LedField::Smoothing, 1, 0, 100),
                (LedField::Width, 2, 1, 100),
            ],
            Self::ColourSequence => &[
                (LedField::Speed, 0, 1, 100),
                (LedField::Smoothing, 1, 0, 100),
                (LedField::ChangeSpeed, 4, 1, 100),
            ],
            Self::Single | Self::Switch { .. } => &[],
        }
    }

    pub fn thresholds(self) -> usize {
        match self {
            Self::Switch { thresholds, .. } => thresholds,
            _ => 0,
        }
    }

    fn supports(self, field: LedField) -> bool {
        match field {
            LedField::FirstLed | LedField::LedCount => true,
            LedField::Source => matches!(self, Self::Switch { flow: false, .. }),
            LedField::BySource | LedField::Fade | LedField::Blink => {
                matches!(self, Self::Switch { .. })
            }
            LedField::Speed
            | LedField::Smoothing
            | LedField::ChangeSpeed
            | LedField::Width
            | LedField::Range => self.parameters().iter().any(|&(key, ..)| key == field),
            LedField::Threshold(t) => t.number() <= self.thresholds(),
            LedField::Hue(c) | LedField::Saturation(c) | LedField::Value(c) => {
                c.index() < self.colours()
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
        LedRecord::parse(&self.as_report()[led_record(led)])
            .unwrap_or_else(|| LedRecord::removed(0))
    }

    pub fn twin(&self, led: LedController) -> Option<LedController> {
        let record = self.led(led);
        let effect = Lighting::for_copy(&record)?;
        LedController::all().find(|&other| {
            let copy = self.led(other);
            other != led
                && Lighting::for_copy(&copy) == Some(effect)
                && LedRecord {
                    first_led: record.first_led,
                    led_count: record.led_count,
                    ..copy
                } == record
        })
    }

    pub fn supports(&self, setting: Setting) -> bool {
        match setting {
            Setting::Led(led, field) => {
                Lighting::of(&self.led(led)).is_some_and(|l| l.supports(field))
            }
            _ => true,
        }
    }

    pub(super) fn can_set(&self, setting: Setting, value: i32) -> bool {
        let Setting::Led(led, field) = setting else {
            return true;
        };
        Lighting::layout(&self.led(led)).is_some_and(|effect| {
            effect.supports(field)
                && effect
                    .parameters()
                    .iter()
                    .all(|&(key, _, min, max)| key != field || (min..=max).contains(&value))
        })
    }

    fn shared_lighting(&self, other: &Self, led: LedController) -> Option<Lighting> {
        let a = self.led(led);
        let b = other.led(led);
        let first = Lighting::of(&a)?;
        (Some(first) == Lighting::of(&b)
            && (!first.animated() || (a.flags == b.flags && a.speed == b.speed)))
            .then_some(first)
    }

    pub fn kept_lighting(&self, other: &Self) -> impl Iterator<Item = LedController> {
        LedController::all().filter(move |&led| {
            self.as_report()[led_record(led)] != other.as_report()[led_record(led)]
                && self.shared_lighting(other, led).is_none()
        })
    }

    pub fn unexplained_outside_lighting(&self, other: &Self) -> usize {
        let kept: Vec<_> = self.kept_lighting(other).collect();
        self.unexplained_differences(other)
            .into_iter()
            .filter(|&offset| !kept.iter().any(|&led| led_record(led).contains(&offset)))
            .count()
    }

    pub(super) fn shared_settings(&self, other: &Self) -> impl Iterator<Item = Setting> {
        let mut shared = [None; LedController::COUNT];
        for led in LedController::all() {
            shared[led.index()] = self.shared_lighting(other, led);
        }
        Setting::all()
            .into_iter()
            .filter(move |setting| match *setting {
                Setting::Led(led, field) => shared[led.index()].is_some_and(|l| l.supports(field)),
                _ => true,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Template};
    use super::*;
    use crate::checksum::seal_report;

    fn led(number: usize) -> LedController {
        LedController::from_number(number).unwrap()
    }

    fn lit() -> Settings {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&[0x00, 0x03]);
        seal_report(&mut report);
        Settings::from_report(&report)
            .unwrap()
            .with_led(led(1), &Template::Scanner.record())
            .with_led(led(2), &Template::Single.record())
            .with_led(led(3), &Template::ColourSequence.record())
            .with_led(led(4), &SingleColour::empty_slot())
    }

    #[test]
    fn a_backup_from_before_an_effect_change_names_each_controller_the_device_keeps() {
        let device = lit();
        assert_eq!(device.kept_lighting(&device).count(), 0);
        let mut faster = Template::Scanner.record();
        faster.speed.at_to = 255;
        assert_eq!(Lighting::of(&faster), Some(Lighting::Scanner));
        let mut steady = Template::ColourSequence.record();
        (steady.flags, steady.speed.at_to) = (0, 255);
        assert_eq!(Lighting::of(&steady), Some(Lighting::ColourSequence));
        let mut unknown = Template::Single.record();
        unknown.effect = 0x30;
        let backup = device
            .with_led(led(1), &faster)
            .with_led(led(2), &unknown)
            .with_led(led(3), &steady)
            .with_led(led(4), &Template::Blinking.record());
        assert!(device.kept_lighting(&backup).eq([1, 2, 3, 4].map(led)));
        assert!(device.unexplained_differences(&backup).len() > 4);
        assert_eq!(device.unexplained_outside_lighting(&backup), 0);
        let mut recoloured = Template::Single.record();
        recoloured.colours[0].hue = 7;
        let restorable = device.with_led(led(2), &recoloured);
        assert_eq!(device.kept_lighting(&restorable).count(), 0);
        assert_eq!(device.unexplained_outside_lighting(&restorable), 0);
        let mut hidden = recoloured;
        hidden.colours[1].hue = 7;
        let stray = device.with_led(led(2), &hidden);
        assert_eq!(device.kept_lighting(&stray).count(), 0);
        let stray_bytes = device.unexplained_differences(&stray).len();
        assert!(stray_bytes > 0);
        assert_eq!(device.unexplained_outside_lighting(&stray), stray_bytes);
    }
}
