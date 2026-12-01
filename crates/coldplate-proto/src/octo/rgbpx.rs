use std::fmt;

use super::index::LedController;

pub const LED_RECORDS_OFFSET: usize = 0x307;
pub const LED_RECORD_LEN: usize = 70;
pub const STRIP_COUNT: usize = 2;
pub const CONTROLLERS_PER_STRIP: usize = 6;
pub const STRIP_LEDS: i32 = 90;
pub const PARAMETER_COUNT: usize = 12;

pub fn brightness_byte(percent: f64) -> i32 {
    (percent.clamp(0.0, 100.0) * 2.55).round_ties_even() as i32
}
pub const COLOUR_COUNT: usize = 6;
pub const SOURCE_NONE: i32 = 0xFFFF;
pub const SOURCE_SOUND: i32 = 0x25;
const SOURCE_LAST_FAN: i32 = 36;
pub const CURVE_LIMIT: i32 = 10_000;

pub const FLAG_SPEED_BY_SOURCE: i32 = 0x4000;
pub const FLAG_BRIGHTNESS_BY_SOURCE: i32 = 0x8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedField {
    Strip,
    FirstLed,
    LedCount,
    Effect,
    Flags,
    Source,
    Rising,
    Falling,
    SpeedFrom,
    SpeedTo,
    SpeedAtFrom,
    SpeedAtTo,
    BrightnessFrom,
    BrightnessTo,
    BrightnessAtFrom,
    BrightnessAtTo,
    Parameter(u8),
    Hue(u8),
    Saturation(u8),
    Value(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldLayout {
    U8(usize),
    U16(usize),
    I16(usize),
}

impl LedField {
    pub fn all() -> Vec<Self> {
        let mut all = vec![
            Self::Strip,
            Self::FirstLed,
            Self::LedCount,
            Self::Effect,
            Self::Flags,
            Self::Source,
            Self::Rising,
            Self::Falling,
            Self::SpeedFrom,
            Self::SpeedTo,
            Self::SpeedAtFrom,
            Self::SpeedAtTo,
            Self::BrightnessFrom,
            Self::BrightnessTo,
            Self::BrightnessAtFrom,
            Self::BrightnessAtTo,
        ];
        all.extend((0..PARAMETER_COUNT as u8).map(Self::Parameter));
        for colour in 0..COLOUR_COUNT as u8 {
            all.extend([
                Self::Hue(colour),
                Self::Saturation(colour),
                Self::Value(colour),
            ]);
        }
        all
    }

    pub(crate) fn layout(self) -> FieldLayout {
        match self {
            Self::Strip => FieldLayout::U8(0),
            Self::FirstLed => FieldLayout::U8(1),
            Self::LedCount => FieldLayout::U8(2),
            Self::Effect => FieldLayout::U8(3),
            Self::Flags => FieldLayout::U16(4),
            Self::Source => FieldLayout::U16(6),
            Self::Rising => FieldLayout::U8(8),
            Self::Falling => FieldLayout::U8(9),
            Self::SpeedFrom => FieldLayout::I16(10),
            Self::SpeedTo => FieldLayout::I16(12),
            Self::SpeedAtFrom => FieldLayout::U8(14),
            Self::SpeedAtTo => FieldLayout::U8(15),
            Self::BrightnessFrom => FieldLayout::I16(16),
            Self::BrightnessTo => FieldLayout::I16(18),
            Self::BrightnessAtFrom => FieldLayout::U8(20),
            Self::BrightnessAtTo => FieldLayout::U8(21),
            Self::Parameter(index) => FieldLayout::I16(22 + 2 * usize::from(index)),
            Self::Hue(colour) => FieldLayout::U16(46 + 4 * usize::from(colour)),
            Self::Saturation(colour) => FieldLayout::U8(48 + 4 * usize::from(colour)),
            Self::Value(colour) => FieldLayout::U8(49 + 4 * usize::from(colour)),
        }
    }

    pub fn range(self) -> (i32, i32) {
        match self {
            Self::Strip => (0, STRIP_COUNT as i32 - 1),
            Self::FirstLed => (0, STRIP_LEDS - 1),
            Self::LedCount => (1, STRIP_LEDS),
            Self::Effect | Self::Saturation(_) | Self::Value(_) => (0, 255),
            Self::Flags => (0, 0xFFFF),
            Self::Source => (0, SOURCE_NONE),
            Self::Rising | Self::Falling => (1, 100),
            Self::SpeedFrom | Self::SpeedTo | Self::BrightnessFrom | Self::BrightnessTo => {
                (-CURVE_LIMIT, CURVE_LIMIT)
            }
            Self::SpeedAtFrom | Self::SpeedAtTo | Self::BrightnessAtFrom | Self::BrightnessAtTo => {
                (0, 255)
            }
            Self::Parameter(_) => (i32::from(i16::MIN), i32::from(i16::MAX)),
            Self::Hue(_) => (0, HUE_STEPS - 1),
        }
    }

    pub fn accepts(self, raw: i32) -> bool {
        let (low, high) = self.range();
        match self {
            Self::Effect => {
                raw == 0 || u8::try_from(raw).ok().and_then(Effect::from_code).is_some()
            }
            Self::Source => {
                raw == SOURCE_NONE || (0..=SOURCE_LAST_FAN).contains(&raw) || raw == SOURCE_SOUND
            }
            _ => (low..=high).contains(&raw),
        }
    }

    pub(crate) fn write_name(self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Strip => f.write_str("strip"),
            Self::FirstLed => f.write_str("first-led"),
            Self::LedCount => f.write_str("led-count"),
            Self::Effect => f.write_str("effect"),
            Self::Flags => f.write_str("flags"),
            Self::Source => f.write_str("source"),
            Self::Rising => f.write_str("rising"),
            Self::Falling => f.write_str("falling"),
            Self::SpeedFrom => f.write_str("speed-from"),
            Self::SpeedTo => f.write_str("speed-to"),
            Self::SpeedAtFrom => f.write_str("speed-at-from"),
            Self::SpeedAtTo => f.write_str("speed-at-to"),
            Self::BrightnessFrom => f.write_str("brightness-from"),
            Self::BrightnessTo => f.write_str("brightness-to"),
            Self::BrightnessAtFrom => f.write_str("brightness-at-from"),
            Self::BrightnessAtTo => f.write_str("brightness-at-to"),
            Self::Parameter(index) => write!(f, "p{}", index + 1),
            Self::Hue(colour) => write!(f, "colour{}.hue", colour + 1),
            Self::Saturation(colour) => write!(f, "colour{}.saturation", colour + 1),
            Self::Value(colour) => write!(f, "colour{}.value", colour + 1),
        }
    }

    pub(crate) fn parse(parts: &[&str]) -> Option<Self> {
        let numbered = |text: &str, prefix: &str, count: usize| {
            let digits = text.strip_prefix(prefix)?;
            let number: usize = digits.parse().ok()?;
            (digits.bytes().all(|b| b.is_ascii_digit()) && (1..=count).contains(&number))
                .then(|| (number - 1) as u8)
        };
        Some(match parts {
            ["strip"] => Self::Strip,
            ["first-led"] => Self::FirstLed,
            ["led-count"] => Self::LedCount,
            ["effect"] => Self::Effect,
            ["flags"] => Self::Flags,
            ["source"] => Self::Source,
            ["rising"] => Self::Rising,
            ["falling"] => Self::Falling,
            ["speed-from"] => Self::SpeedFrom,
            ["speed-to"] => Self::SpeedTo,
            ["speed-at-from"] => Self::SpeedAtFrom,
            ["speed-at-to"] => Self::SpeedAtTo,
            ["brightness-from"] => Self::BrightnessFrom,
            ["brightness-to"] => Self::BrightnessTo,
            ["brightness-at-from"] => Self::BrightnessAtFrom,
            ["brightness-at-to"] => Self::BrightnessAtTo,
            [parameter] => Self::Parameter(numbered(parameter, "p", PARAMETER_COUNT)?),
            [colour, part] => {
                let colour = numbered(colour, "colour", COLOUR_COUNT)?;
                match *part {
                    "hue" => Self::Hue(colour),
                    "saturation" => Self::Saturation(colour),
                    "value" => Self::Value(colour),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
}

pub(crate) fn write_led_setting(
    f: &mut fmt::Formatter<'_>,
    controller: LedController,
    field: LedField,
) -> fmt::Result {
    write!(f, "rgbpx.led{}.", controller.number())?;
    field.write_name(f)
}

pub(crate) fn field_offset(controller: LedController, field: LedField) -> FieldLayout {
    let base = LED_RECORDS_OFFSET + LED_RECORD_LEN * controller.index();
    match field.layout() {
        FieldLayout::U8(at) => FieldLayout::U8(base + at),
        FieldLayout::U16(at) => FieldLayout::U16(base + at),
        FieldLayout::I16(at) => FieldLayout::I16(base + at),
    }
}

pub fn strip_of(controller: LedController) -> usize {
    controller.index() / CONTROLLERS_PER_STRIP
}

pub fn controllers_of(strip: usize) -> impl Iterator<Item = LedController> {
    LedController::all().filter(move |controller| strip_of(*controller) == strip)
}

pub const HUE_STEPS: i32 = 1536;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Hsv {
    pub hue: u16,
    pub saturation: u8,
    pub value: u8,
}

impl Hsv {
    pub const RED: Self = Self {
        hue: 0,
        saturation: 255,
        value: 255,
    };

    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self {
            hue: u16::from_be_bytes([bytes[0], bytes[1]]),
            saturation: bytes[2],
            value: bytes[3],
        }
    }

    pub const fn to_bytes(self) -> [u8; 4] {
        let hue = self.hue.to_be_bytes();
        [hue[0], hue[1], self.saturation, self.value]
    }

    pub fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        let (r, g, b) = (f64::from(red), f64::from(green), f64::from(blue));
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let degrees = if delta == 0.0 {
            0.0
        } else if max == r {
            (60.0 * ((g - b) / delta)).rem_euclid(360.0)
        } else if max == g {
            60.0 * ((b - r) / delta) + 120.0
        } else {
            60.0 * ((r - g) / delta) + 240.0
        };
        let hue = (degrees * f64::from(HUE_STEPS - 1) / 360.0).floor() as u16;
        let saturation = if max == 0.0 {
            0
        } else {
            (delta * 255.0 / max).floor() as u8
        };
        Self {
            hue: hue.min((HUE_STEPS - 1) as u16),
            saturation,
            value: max as u8,
        }
    }

    pub fn to_rgb(self) -> (u8, u8, u8) {
        let degrees = f64::from(self.hue) * 360.0 / f64::from(HUE_STEPS - 1);
        let value = f64::from(self.value);
        let chroma = value * f64::from(self.saturation) / 255.0;
        let sector = (degrees / 60.0).rem_euclid(6.0);
        let x = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match sector as u32 {
            0 => (chroma, x, 0.0),
            1 => (x, chroma, 0.0),
            2 => (0.0, chroma, x),
            3 => (0.0, x, chroma),
            4 => (x, 0.0, chroma),
            _ => (chroma, 0.0, x),
        };
        let low = value - chroma;
        let byte = |part: f64| (part + low).round().clamp(0.0, 255.0) as u8;
        (byte(r), byte(g), byte(b))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Curve {
    pub from: i16,
    pub to: i16,
    pub at_from: u8,
    pub at_to: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedRecord {
    pub strip: u8,
    pub first_led: u8,
    pub led_count: u8,
    pub effect: u8,
    pub flags: u16,
    pub source: u16,
    pub rising: u8,
    pub falling: u8,
    pub speed: Curve,
    pub brightness: Curve,
    pub parameters: [i16; PARAMETER_COUNT],
    pub colours: [Hsv; COLOUR_COUNT],
}

impl LedRecord {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; LED_RECORD_LEN] = bytes.try_into().ok()?;
        let u16_at = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        let i16_at = |at: usize| u16_at(at) as i16;
        let curve = |at: usize| Curve {
            from: i16_at(at),
            to: i16_at(at + 2),
            at_from: bytes[at + 4],
            at_to: bytes[at + 5],
        };
        let mut parameters = [0; PARAMETER_COUNT];
        for (index, parameter) in parameters.iter_mut().enumerate() {
            *parameter = i16_at(22 + 2 * index);
        }
        let mut colours = [Hsv::default(); COLOUR_COUNT];
        for (index, colour) in colours.iter_mut().enumerate() {
            let at = 46 + 4 * index;
            *colour = Hsv::from_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        }
        Some(Self {
            strip: bytes[0],
            first_led: bytes[1],
            led_count: bytes[2],
            effect: bytes[3],
            flags: u16_at(4),
            source: u16_at(6),
            rising: bytes[8],
            falling: bytes[9],
            speed: curve(10),
            brightness: curve(16),
            parameters,
            colours,
        })
    }

    pub fn to_bytes(&self) -> [u8; LED_RECORD_LEN] {
        let mut bytes = [0u8; LED_RECORD_LEN];
        bytes[0] = self.strip;
        bytes[1] = self.first_led;
        bytes[2] = self.led_count;
        bytes[3] = self.effect;
        bytes[4..6].copy_from_slice(&self.flags.to_be_bytes());
        bytes[6..8].copy_from_slice(&self.source.to_be_bytes());
        bytes[8] = self.rising;
        bytes[9] = self.falling;
        for (at, curve) in [(10, self.speed), (16, self.brightness)] {
            bytes[at..at + 2].copy_from_slice(&curve.from.to_be_bytes());
            bytes[at + 2..at + 4].copy_from_slice(&curve.to.to_be_bytes());
            bytes[at + 4] = curve.at_from;
            bytes[at + 5] = curve.at_to;
        }
        for (index, parameter) in self.parameters.iter().enumerate() {
            bytes[22 + 2 * index..24 + 2 * index].copy_from_slice(&parameter.to_be_bytes());
        }
        for (index, colour) in self.colours.iter().enumerate() {
            bytes[46 + 4 * index..50 + 4 * index].copy_from_slice(&colour.to_bytes());
        }
        bytes
    }

    pub fn get(&self, field: LedField) -> i32 {
        let bytes = self.to_bytes();
        match field.layout() {
            FieldLayout::U8(at) => i32::from(bytes[at]),
            FieldLayout::U16(at) => i32::from(u16::from_be_bytes([bytes[at], bytes[at + 1]])),
            FieldLayout::I16(at) => i32::from(i16::from_be_bytes([bytes[at], bytes[at + 1]])),
        }
    }

    pub fn fields(&self) -> Vec<(LedField, i32)> {
        LedField::all()
            .into_iter()
            .map(|field| (field, self.get(field)))
            .collect()
    }

    pub fn removed(strip: u8) -> Self {
        Self {
            strip,
            first_led: 0,
            led_count: 1,
            effect: 0,
            flags: 0,
            source: SOURCE_NONE as u16,
            rising: 10,
            falling: 15,
            speed: Curve {
                from: 0,
                to: 100,
                at_from: 1,
                at_to: 100,
            },
            brightness: Curve {
                from: 0,
                to: 100,
                at_from: 0,
                at_to: 255,
            },
            parameters: [0; PARAMETER_COUNT],
            colours: [Hsv::default(); COLOUR_COUNT],
        }
    }

    pub fn present(&self) -> bool {
        self.effect != 0
    }

    pub fn flag(&self, mask: i32) -> bool {
        i32::from(self.flags) & mask != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    RotatingRainbow,
    SwipingRainbow,
    SingleColour,
    Breathing,
    ColourShift,
    ColourChange,
    Blinking,
    ColourSequence,
    Sequence,
    Scanner,
    Laser,
    Wave,
    Flame,
    Rain,
    Snowfall,
    Stardust,
    ColourSwitch,
    BarGraph,
    SoundBars,
    SoundFlash,
    SoundSlider,
    SoundShift,
    Ambient,
    ColourGradient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColourList {
    pub count: usize,
    pub first: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub count: usize,
    pub minimum: usize,
    pub maximum: usize,
    pub first: usize,
    pub most: usize,
    pub first_colour: usize,
}

const fn colour(bytes: u32) -> Hsv {
    Hsv::from_bytes(bytes.to_be_bytes())
}

impl Effect {
    pub const ALL: [Self; 24] = [
        Self::RotatingRainbow,
        Self::SwipingRainbow,
        Self::SingleColour,
        Self::Breathing,
        Self::ColourShift,
        Self::ColourChange,
        Self::Blinking,
        Self::ColourSequence,
        Self::Sequence,
        Self::Scanner,
        Self::Laser,
        Self::Wave,
        Self::Flame,
        Self::Rain,
        Self::Snowfall,
        Self::Stardust,
        Self::ColourSwitch,
        Self::BarGraph,
        Self::SoundBars,
        Self::SoundFlash,
        Self::SoundSlider,
        Self::SoundShift,
        Self::Ambient,
        Self::ColourGradient,
    ];

    pub const fn code(self) -> u8 {
        match self {
            Self::SingleColour => 0x01,
            Self::Breathing => 0x02,
            Self::RotatingRainbow => 0x03,
            Self::Blinking => 0x04,
            Self::ColourChange => 0x05,
            Self::Sequence => 0x07,
            Self::Scanner => 0x08,
            Self::Laser => 0x09,
            Self::Wave => 0x0A,
            Self::ColourSequence => 0x0B,
            Self::ColourShift => 0x0C,
            Self::BarGraph => 0x0D,
            Self::Flame => 0x0E,
            Self::Rain => 0x0F,
            Self::Snowfall => 0x10,
            Self::Stardust => 0x11,
            Self::ColourSwitch => 0x12,
            Self::SwipingRainbow => 0x13,
            Self::SoundFlash => 0x14,
            Self::SoundBars => 0x15,
            Self::SoundSlider => 0x16,
            Self::SoundShift => 0x17,
            Self::Ambient => 0x18,
            Self::ColourGradient => 0x21,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.code() == code)
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::RotatingRainbow => "rotating-rainbow",
            Self::SwipingRainbow => "swiping-rainbow",
            Self::SingleColour => "single-colour",
            Self::Breathing => "breathing",
            Self::ColourShift => "colour-shift",
            Self::ColourChange => "colour-change",
            Self::Blinking => "blinking",
            Self::ColourSequence => "colour-sequence",
            Self::Sequence => "sequence",
            Self::Scanner => "scanner",
            Self::Laser => "laser",
            Self::Wave => "wave",
            Self::Flame => "flame",
            Self::Rain => "rain",
            Self::Snowfall => "snowfall",
            Self::Stardust => "stardust",
            Self::ColourSwitch => "colour-switch",
            Self::BarGraph => "bar-graph",
            Self::SoundBars => "sound-bars",
            Self::SoundFlash => "sound-flash",
            Self::SoundSlider => "sound-slider",
            Self::SoundShift => "sound-shift",
            Self::Ambient => "ambient",
            Self::ColourGradient => "colour-gradient",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.key() == key)
    }

    pub const fn follows_sound(self) -> bool {
        matches!(
            self,
            Self::SoundBars | Self::SoundFlash | Self::SoundSlider | Self::SoundShift
        )
    }

    pub const fn follows_screen(self) -> bool {
        matches!(self, Self::Ambient)
    }

    pub const fn colour_list(self) -> Option<ColourList> {
        Some(match self {
            Self::Blinking => ColourList { count: 1, first: 1 },
            Self::ColourChange => ColourList { count: 1, first: 0 },
            Self::Sequence => ColourList { count: 2, first: 1 },
            Self::Wave => ColourList { count: 3, first: 1 },
            Self::ColourSequence => ColourList { count: 3, first: 0 },
            _ => return None,
        })
    }

    pub const fn limits(self) -> Option<Limits> {
        Some(match self {
            Self::BarGraph | Self::SoundBars | Self::ColourGradient => Limits {
                count: 3,
                minimum: 0,
                maximum: 1,
                first: 4,
                most: 3,
                first_colour: 2,
            },
            Self::ColourSwitch => Limits {
                count: 0,
                minimum: 1,
                maximum: 7,
                first: 2,
                most: 5,
                first_colour: 0,
            },
            _ => return None,
        })
    }

    pub fn defaults(self, strip: u8, first_led: u8, led_count: u8) -> LedRecord {
        let (flags, speed, brightness, parameters, colours): (
            u16,
            [u8; 2],
            [u8; 2],
            &[i16],
            &[u32],
        ) = match self {
            Self::RotatingRainbow => (0, [1, 100], [0, 255], &[50, 100], &[0x0000_ffff]),
            Self::SwipingRainbow => (
                0,
                [1, 100],
                [0, 255],
                &[35, 10, 5, 90, 25],
                &[0x0000_00ff, 0x0100_ffff],
            ),
            Self::SingleColour => (0, [0, 255], [0, 255], &[], &[0x0000_ffff]),
            Self::Breathing => (0, [1, 100], [1, 100], &[60, 80, 5, 20], &[0x0080_ffff]),
            Self::ColourShift => (0, [1, 100], [0, 255], &[30, 50, 25], &[0x0100_ffff]),
            Self::ColourChange => (
                0x0004,
                [1, 100],
                [0, 255],
                &[40, 2],
                &[0x0000_ffff, 0x0100_ffff, 0x0200_ffff],
            ),
            Self::Blinking => (
                0x0006,
                [1, 100],
                [0, 255],
                &[40, 1],
                &[0x0000_000f, 0x0000_ffff],
            ),
            Self::ColourSequence => (
                0,
                [0, 100],
                [0, 255],
                &[30, 40, 1, 2, 80],
                &[0x0000_ffff, 0x0100_ffff],
            ),
            Self::Sequence => (
                0,
                [1, 100],
                [0, 255],
                &[25, 30, 2, 10, 5],
                &[0x0000_000f, 0x0000_ffff, 0x0400_ffff],
            ),
            Self::Scanner => (
                0,
                [0, 100],
                [0, 255],
                &[25, 40, 20],
                &[0x0000_000f, 0x0000_ffff, 0x0200_ffff],
            ),
            Self::Laser => (
                0,
                [0, 100],
                [0, 255],
                &[25, 40, 20],
                &[0x0000_000f, 0x0200_ffff, 0x0400_ffff],
            ),
            Self::Wave => (
                0,
                [0, 100],
                [0, 255],
                &[25, 40, 20, 1],
                &[0x0000_000f, 0x0000_ffff],
            ),
            Self::Flame => (
                0,
                [1, 100],
                [0, 255],
                &[50],
                &[0x00c8_c819, 0x00c8_ff96, 0x0078_ffff],
            ),
            Self::Rain => (
                0,
                [1, 100],
                [0, 255],
                &[40, 4, 25, 30],
                &[0x0000_0001, 0x0078_00ff],
            ),
            Self::Snowfall => (
                0x0010,
                [1, 100],
                [0, 255],
                &[50, 3, 10, 15],
                &[0x0000_0001, 0x0078_00ff],
            ),
            Self::Stardust => (
                0,
                [1, 100],
                [0, 255],
                &[25, 3, 60, 15],
                &[0x0000_0001, 0x0078_00ff],
            ),
            Self::ColourSwitch => (
                0,
                [0, 255],
                [0, 255],
                &[1, 0, 25, 50, 100, 100, 100, 100],
                &[
                    0x0000_ffff,
                    0x00ff_ffff,
                    0x0200_ffff,
                    0x0300_ffff,
                    0x0400_ffff,
                    0x0500_ffff,
                ],
            ),
            Self::BarGraph => (
                0x0006,
                [0, 100],
                [0, 255],
                &[0, 100, 0, 1, 50, 100, 200],
                &[
                    0x0000_0005,
                    0x0000_00ff,
                    0x0000_ffff,
                    0x00ff_ffff,
                    0x0200_ffff,
                    0x0500_ffff,
                ],
            ),
            Self::SoundBars => (
                0x0006,
                [0, 255],
                [0, 255],
                &[0, 100, 0, 1, 25, 50, 75, 5],
                &[
                    0x0000_0005,
                    0x0000_00ff,
                    0x0000_ffff,
                    0x00ff_ffff,
                    0x0200_ffff,
                    0x0500_ffff,
                ],
            ),
            Self::SoundFlash => (
                0,
                [0, 255],
                [0, 255],
                &[],
                &[
                    0x0080_ff14,
                    0x0400_ffff,
                    0x0000_ffff,
                    0x0200_ffff,
                    0x0500_ffff,
                ],
            ),
            Self::SoundSlider => (
                0,
                [0, 255],
                [0, 255],
                &[0, 0, 0, 0, 5, 5, 5, 5, 10],
                &[
                    0x0000_ff32,
                    0x0400_ffff,
                    0x0000_ffff,
                    0x0200_ffff,
                    0x0500_ffff,
                    0x0000_ffff,
                ],
            ),
            Self::SoundShift => (
                0x0006,
                [0, 255],
                [0, 255],
                &[10, 2, 2, 10, 50],
                &[0x0100_ff32, 0x0400_ffff, 0x0000_ffff],
            ),
            Self::Ambient => (0, [0, 255], [0, 255], &[], &[0x0100_ff1e]),
            Self::ColourGradient => (
                0x0007,
                [0, 100],
                [0, 255],
                &[0, 1000, 0, 3, 250, 500, 750],
                &[
                    0x0000_0000,
                    0x0000_0005,
                    0x0000_ffff,
                    0x0200_ffff,
                    0x0400_ffff,
                    0x0080_00ff,
                ],
            ),
        };
        let mut record = LedRecord {
            strip,
            first_led,
            led_count,
            effect: self.code(),
            flags,
            ..LedRecord::removed(strip)
        };
        record.speed.at_from = speed[0];
        record.speed.at_to = speed[1];
        record.brightness.at_from = brightness[0];
        record.brightness.at_to = brightness[1];
        record.parameters[..parameters.len()].copy_from_slice(parameters);
        for (slot, bytes) in record.colours.iter_mut().zip(colours) {
            *slot = colour(*bytes);
        }
        if self == Self::SoundBars {
            record.source = SOURCE_SOUND as u16;
            record.rising = 1;
            record.falling = 1;
        }
        record
    }
}

impl LedRecord {
    pub fn known_effect(&self) -> Option<Effect> {
        Effect::from_code(self.effect)
    }

    pub fn listed_colours(&self) -> Option<(ColourList, usize)> {
        let list = self.known_effect()?.colour_list()?;
        let count = (self.parameters[list.count].max(0) as usize).min(COLOUR_COUNT - list.first);
        Some((list, count))
    }

    pub fn add_colour(&mut self) -> bool {
        let Some((list, count)) = self.listed_colours() else {
            return false;
        };
        if list.first + count >= COLOUR_COUNT {
            return false;
        }
        self.colours[list.first + count] = Hsv::RED;
        self.parameters[list.count] = (count + 1) as i16;
        true
    }

    pub fn remove_colour(&mut self, index: usize) -> bool {
        let Some((list, count)) = self.listed_colours() else {
            return false;
        };
        if count <= 1 || index < list.first || index >= list.first + count {
            return false;
        }
        self.colours
            .copy_within(index + 1..list.first + count, index);
        self.parameters[list.count] = (count - 1) as i16;
        true
    }

    pub fn limit_count(&self) -> Option<(Limits, usize)> {
        let limits = self.known_effect()?.limits()?;
        let count = (self.parameters[limits.count].max(0) as usize).clamp(1, limits.most);
        Some((limits, count))
    }

    pub fn add_limit(&mut self) -> bool {
        let Some((limits, count)) = self.limit_count() else {
            return false;
        };
        if count >= limits.most {
            return false;
        }
        let gradient = self.known_effect() == Some(Effect::ColourGradient);
        let minimum = i32::from(self.parameters[limits.minimum]);
        let first = i32::from(self.parameters[limits.first]);
        self.parameters
            .copy_within(limits.first..limits.first + count, limits.first + 1);
        let halfway = if gradient {
            (minimum + first + 1).div_euclid(2)
        } else {
            (minimum + first).div_euclid(2)
        };
        self.parameters[limits.first] = halfway as i16;
        let first = limits.first_colour + 1;
        let end = (limits.first_colour + count + 1).min(COLOUR_COUNT - 1);
        self.colours.copy_within(first..end, first + 1);
        self.colours[first] = if gradient {
            self.colours[limits.first_colour]
        } else {
            Hsv::RED
        };
        self.parameters[limits.count] = (count + 1) as i16;
        if gradient {
            let last = limits.first + count;
            let kept = self.parameters[last];
            self.parameters[last + 1..limits.first + limits.most].fill(kept);
            let last = (limits.first_colour + count + 1).min(COLOUR_COUNT - 1);
            let kept = self.colours[last];
            self.colours[last + 1..].fill(kept);
        }
        true
    }

    pub fn remove_limit(&mut self) -> bool {
        let Some((limits, count)) = self.limit_count() else {
            return false;
        };
        if count <= 1 {
            return false;
        }
        self.parameters
            .copy_within(limits.first + 1..limits.first + count, limits.first);
        let first = limits.first_colour + 1;
        let end = (limits.first_colour + count + 1).min(COLOUR_COUNT);
        self.colours.copy_within(first + 1..end, first);
        self.parameters[limits.count] = (count - 1) as i16;
        true
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_strip_brightness_is_stored_as_recorded() {
        let recorded = [
            (0.0, 0),
            (0.2, 1),
            (1.0, 3),
            (10.0, 26),
            (30.0, 76),
            (33.0, 84),
            (50.0, 127),
            (70.0, 178),
            (90.0, 229),
            (99.0, 252),
            (99.5, 254),
            (100.0, 255),
        ];
        for (percent, byte) in recorded {
            assert_eq!(super::brightness_byte(percent), byte, "{percent} %");
        }
    }

    use super::*;

    fn record(hex: &str) -> LedRecord {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        LedRecord::parse(&bytes).unwrap()
    }

    fn hex(record: &LedRecord) -> String {
        record
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    const CHOSEN: [(Effect, &str); 24] = [
        (
            Effect::RotatingRainbow,
            "00000f030000ffff0a0f0000006401640000006400ff0032006400000000000000000000000000000000000000000000ffff0000000000000000000000000000000000000000",
        ),
        (
            Effect::SwipingRainbow,
            "00000f130000ffff0a0f0000006401640000006400ff0023000a0005005a00190000000000000000000000000000000000ff0100ffff00000000000000000000000000000000",
        ),
        (
            Effect::SingleColour,
            "00000f010000ffff0a0f0000006400ff0000006400ff0000000000000000000000000000000000000000000000000000ffff0000000000000000000000000000000000000000",
        ),
        (
            Effect::Breathing,
            "00000f020000ffff0a0f000000640164000000640164003c005000050014000000000000000000000000000000000080ffff0000000000000000000000000000000000000000",
        ),
        (
            Effect::ColourShift,
            "00000f0c0000ffff0a0f0000006401640000006400ff001e003200190000000000000000000000000000000000000100ffff0000000000000000000000000000000000000000",
        ),
        (
            Effect::ColourChange,
            "00000f050004ffff0a0f0000006401640000006400ff0028000200000000000000000000000000000000000000000000ffff0100ffff0200ffff000000000000000000000000",
        ),
        (
            Effect::Blinking,
            "00000f040006ffff0a0f0000006401640000006400ff0028000100000000000000000000000000000000000000000000000f0000ffff00000000000000000000000000000000",
        ),
        (
            Effect::ColourSequence,
            "00000f0b0000ffff0a0f0000006400640000006400ff001e002800010002005000000000000000000000000000000000ffff0100ffff00000000000000000000000000000000",
        ),
        (
            Effect::Sequence,
            "00000f070000ffff0a0f0000006401640000006400ff0019001e0002000a000500000000000000000000000000000000000f0000ffff0400ffff000000000000000000000000",
        ),
        (
            Effect::Scanner,
            "00000f080000ffff0a0f0000006400640000006400ff0019002800140000000000000000000000000000000000000000000f0000ffff0200ffff000000000000000000000000",
        ),
        (
            Effect::Laser,
            "00000f090000ffff0a0f0000006400640000006400ff0019002800140000000000000000000000000000000000000000000f0200ffff0400ffff000000000000000000000000",
        ),
        (
            Effect::Wave,
            "00000f0a0000ffff0a0f0000006400640000006400ff0019002800140001000000000000000000000000000000000000000f0000ffff00000000000000000000000000000000",
        ),
        (
            Effect::Flame,
            "00000f0e0000ffff0a0f0000006401640000006400ff00320000000000000000000000000000000000000000000000c8c81900c8ff960078ffff000000000000000000000000",
        ),
        (
            Effect::Rain,
            "00000f0f0000ffff0a0f0000006401640000006400ff002800040019001e0000000000000000000000000000000000000001007800ff00000000000000000000000000000000",
        ),
        (
            Effect::Snowfall,
            "00000f100010ffff0a0f0000006401640000006400ff00320003000a000f0000000000000000000000000000000000000001007800ff00000000000000000000000000000000",
        ),
        (
            Effect::Stardust,
            "00000f110000ffff0a0f0000006401640000006400ff00190003003c000f0000000000000000000000000000000000000001007800ff00000000000000000000000000000000",
        ),
        (
            Effect::ColourSwitch,
            "00000f120000ffff0a0f0000006400ff0000006400ff0001000000190032006400640064006400000000000000000000ffff00ffffff0200ffff0300ffff0400ffff0500ffff",
        ),
        (
            Effect::BarGraph,
            "00000f0d0006ffff0a0f0000006400640000006400ff00000064000000010032006400c80000000000000000000000000005000000ff0000ffff00ffffff0200ffff0500ffff",
        ),
        (
            Effect::SoundBars,
            "00000f150006002501010000006400ff0000006400ff000000640000000100190032004b0005000000000000000000000005000000ff0000ffff00ffffff0200ffff0500ffff",
        ),
        (
            Effect::SoundFlash,
            "00000f140000ffff0a0f0000006400ff0000006400ff0000000000000000000000000000000000000000000000000080ff140400ffff0000ffff0200ffff0500ffff00000000",
        ),
        (
            Effect::SoundSlider,
            "00000f160000ffff0a0f0000006400ff0000006400ff00000000000000000005000500050005000a0000000000000000ff320400ffff0000ffff0200ffff0500ffff0000ffff",
        ),
        (
            Effect::SoundShift,
            "00000f170006ffff0a0f0000006400ff0000006400ff000a00020002000a003200000000000000000000000000000100ff320400ffff0000ffff000000000000000000000000",
        ),
        (
            Effect::Ambient,
            "00000f180000ffff0a0f0000006400ff0000006400ff0000000000000000000000000000000000000000000000000100ff1e0000000000000000000000000000000000000000",
        ),
        (
            Effect::ColourGradient,
            "00000f210007ffff0a0f0000006400640000006400ff000003e80000000300fa01f402ee0000000000000000000000000000000000050000ffff0200ffff0400ffff008000ff",
        ),
    ];

    #[test]
    fn choosing_an_effect_writes_the_record_recorded_for_it() {
        for (effect, recorded) in CHOSEN {
            assert_eq!(hex(&effect.defaults(0, 0, 15)), recorded, "{effect:?}");
        }
    }

    #[test]
    fn a_record_reads_back_to_its_own_bytes() {
        for (_, recorded) in CHOSEN {
            assert_eq!(hex(&record(recorded)), recorded);
        }
        let factory = "001e0f0b0000ffff0f19000003e80164000003e801ff001e0028000100060050000000000000000000000000000002ff02ff01fbffff0525ffff00c5ffff03f5ffff05f3ffff";
        let third = record(factory);
        assert_eq!((third.first_led, third.led_count), (30, 15));
        assert_eq!(third.known_effect(), Some(Effect::ColourSequence));
        assert_eq!((third.rising, third.falling), (15, 25));
        assert_eq!((third.speed.from, third.speed.to), (0, 1000));
        assert_eq!(third.parameters[3], 6);
        assert_eq!(hex(&third), factory);
    }

    #[test]
    fn a_removed_controller_is_left_as_recorded() {
        assert_eq!(
            hex(&LedRecord::removed(0)),
            "000001000000ffff0a0f0000006401640000006400ff000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
        );
        assert_eq!(
            hex(&Effect::RotatingRainbow.defaults(0, 0, 15)),
            CHOSEN[0].1
        );
    }

    #[test]
    fn colours_are_kept_as_recorded() {
        for (red, green, blue, stored) in [
            (0xFF, 0x00, 0x00, 0x0000_ffff),
            (0x00, 0xFF, 0x00, 0x01ff_ffff),
            (0x00, 0x00, 0xFF, 0x03ff_ffff),
            (0xFF, 0xFF, 0xFF, 0x0000_00ff),
            (0x80, 0x00, 0x00, 0x0000_ff80),
            (0xFF, 0x80, 0x00, 0x0080_ffff),
            (0xFF, 0x80, 0x80, 0x0000_7fff),
            (0xFF, 0x00, 0xFF, 0x04ff_ffff),
        ] {
            let colour = Hsv::from_rgb(red, green, blue);
            assert_eq!(
                colour,
                Hsv::from_bytes(u32::to_be_bytes(stored)),
                "{red:02x}{green:02x}{blue:02x}"
            );
        }
        assert_eq!(colour(0x0000_ffff).to_rgb(), (255, 0, 0));
        assert_eq!(colour(0x03ff_ffff).to_rgb(), (0, 0, 255));
        assert_eq!(colour(0x0000_ff80).to_rgb(), (128, 0, 0));
        assert_eq!(colour(0x0000_00ff).to_rgb(), (255, 255, 255));
    }

    #[test]
    fn colours_are_added_and_taken_away_as_recorded() {
        let mut change = Effect::ColourChange.defaults(0, 0, 15);
        assert!(change.add_colour());
        assert_eq!(
            hex(&change),
            "00000f050004ffff0a0f0000006401640000006400ff0028000300000000000000000000000000000000000000000000ffff0100ffff0000ffff000000000000000000000000"
        );
        assert!(change.add_colour() && change.add_colour() && change.add_colour());
        assert!(!change.add_colour());
        assert_eq!(change.parameters[1], 6);
        assert!(change.remove_colour(5));
        assert_eq!(
            hex(&change),
            "00000f050004ffff0a0f0000006401640000006400ff0028000500000000000000000000000000000000000000000000ffff0100ffff0000ffff0000ffff0000ffff0000ffff"
        );
        let mut blinking = Effect::Blinking.defaults(0, 0, 15);
        assert!(blinking.add_colour());
        assert_eq!(blinking.parameters[1], 2);
        assert_eq!(blinking.colours[2], Hsv::RED);
        assert!(!blinking.remove_colour(0), "the background stays");
        let mut sequence = Effect::Sequence.defaults(0, 0, 15);
        assert!(sequence.add_colour());
        assert_eq!((sequence.parameters[2], sequence.colours[3]), (3, Hsv::RED));
        let mut wave = Effect::Wave.defaults(0, 0, 15);
        assert!(wave.add_colour());
        assert_eq!((wave.parameters[3], wave.colours[2]), (2, Hsv::RED));
    }

    #[test]
    fn a_limit_is_added_as_recorded() {
        let mut switch = record(
            "00000f12400300000a0f0014004600ff0014004600ff0001000000280032006400640064006400000000000000000000ffff00ffffff0200ffff0300ffff0400ffff0500ffff",
        );
        assert!(switch.add_limit());
        assert_eq!(
            hex(&switch),
            "00000f12400300000a0f0014004600ff0014004600ff0002000000140028006400640064006400000000000000000000ffff0000ffff00ffffff0300ffff0400ffff0500ffff"
        );
        let mut bars = record(
            "00000f0d40a700000a0f0000006400640000006400ff000a0050000000010028006400c80000000000000000000000000005000000ff0000ffff00ffffff0200ffff0500ffff",
        );
        assert!(bars.add_limit());
        assert_eq!(
            hex(&bars),
            "00000f0d40a700000a0f0000006400640000006400ff000a0050000000020019002800c80000000000000000000000000005000000ff0000ffff0000ffff00ffffff0500ffff"
        );
        let mut gradient = Effect::ColourGradient.defaults(0, 0, 15);
        assert!(!gradient.add_limit());
        assert!(gradient.remove_limit());
        assert_eq!(&gradient.parameters[3..6], &[2, 500, 750]);
    }

    #[test]
    fn a_gradient_limit_is_added_and_taken_away_as_aqdctl_recorded() {
        let mut gradient = Effect::ColourGradient.defaults(0, 0, 15);
        let b = gradient.colours[5];
        assert!(gradient.remove_limit() && gradient.remove_limit());
        assert_eq!(&gradient.parameters[3..7], &[1, 750, 750, 750]);
        assert_eq!(&gradient.colours[3..], &[b, b, b]);
        let a = Hsv {
            hue: 100,
            saturation: 200,
            value: 150,
        };
        gradient.parameters[4] = 775;
        gradient.colours[2] = a;
        gradient.colours[4] = Hsv::RED;
        assert!(gradient.add_limit());
        assert_eq!(&gradient.parameters[3..7], &[2, 388, 775, 775]);
        assert_eq!(&gradient.colours[2..], &[a, a, b, b]);
        assert!(gradient.add_limit());
        assert_eq!(&gradient.parameters[3..7], &[3, 194, 388, 775]);
        assert_eq!(&gradient.colours[2..], &[a, a, a, b]);
        assert!(gradient.remove_limit());
        assert_eq!(&gradient.parameters[3..7], &[2, 388, 775, 775]);
        assert_eq!(&gradient.colours[2..], &[a, a, b, b]);
    }

    #[test]
    fn effects_that_stay_dark_are_refused() {
        for code in std::iter::once(0x06).chain(0x19..=0x20) {
            assert!(!LedField::Effect.accepts(code), "{code:#04x}");
            assert_eq!(Effect::from_code(code as u8), None);
        }
    }
}
