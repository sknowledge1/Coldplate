use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use super::{
    AQUABUS_FAN_COUNT, CONTROLLER_CURVE, CONTROLLER_END, CONTROLLER_LED_1, CONTROLLER_NONE,
    CONTROLLER_PID, CONTROLLER_PRESET, CONTROLLER_TWO_POINT, CURVE_LEN, CURVE_POWER_OFFSET,
    CURVE_START, CURVE_TEMPERATURE_OFFSET, FAN_BLOCK_LEN, FAN_BLOCK_START, LED_MODE_OFFSET,
    LED_SETTINGS_START, Model, NO_SOURCE, OUTPUT_COUNT, PID_LEN, PID_START, PRESET_START,
    SETTINGS_STRUCTURE_OFFSET, SOFTWARE_SETTINGS_LEN, SOFTWARE_SETTINGS_START, STRUCTURE_VERSION,
    Settings, SettingsError, Software, TWO_POINT_LEN, TWO_POINT_START, TemperatureSource,
    VIRTUAL_SETTINGS_LEN, VIRTUAL_SETTINGS_START,
};
use crate::octo::UnknownSetting;

const CURVE_POINTS: u8 = 16;
const LAST_ACTION: i32 = 0x14;
const NO_ACTION: i32 = 0xFFFF;

/// The source codes of flow sensors 1 to 3 and pump 1. None of a fill level sensor is known.
const FLOW_SENSORS: &[u16] = &[0x88, 0x89, 0x8A];
const PUMPS: &[u16] = &[0xDE];
/// What a data log takes besides temperatures and controllers: flow sensors, then speed, power,
/// voltage and current of fans 1 to 8, and power measurements 1 to 4.
const LOGGED: &[RangeInclusive<u16>] = &[
    0x88..=0x8A,
    0x96..=0x9D,
    0xA2..=0xA9,
    0xAE..=0xB5,
    0xBA..=0xC1,
    0xEA..=0xED,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Word(u16, u16),
    Signed(i16, i16),
    Byte(u8),
    Seconds(u32),
    Bit(u8),
    /// The switches in a byte whose highest bit was never seen in use.
    LowBits,
    Switch {
        on: u8,
        off: u8,
    },
    FanControl,
    Source,
    Controller,
    Action,
    /// One of these codes or none.
    Code(&'static [u16]),
    LogSource,
    Fallback,
    Timeout,
}

struct Field {
    name: &'static str,
    offset: usize,
    form: Form,
    on_a_5: bool,
    points: bool,
}

struct Group {
    name: &'static str,
    numbers: Option<(u8, u8)>,
    start: usize,
    step: usize,
    fields: &'static [Field],
    /// The items whose bytes a recording shows changing, if not all may be written.
    recorded: Option<&'static [u8]>,
}

const fn on_both(name: &'static str, offset: usize, form: Form) -> Field {
    Field {
        name,
        offset,
        form,
        on_a_5: true,
        points: false,
    }
}

const fn on_a_6(name: &'static str, offset: usize, form: Form) -> Field {
    Field {
        on_a_5: false,
        ..on_both(name, offset, form)
    }
}

const fn at_points(name: &'static str, offset: usize, form: Form) -> Field {
    Field {
        points: true,
        ..on_both(name, offset, form)
    }
}

const fn many(
    name: &'static str,
    count: u8,
    start: usize,
    step: usize,
    fields: &'static [Field],
) -> Group {
    Group {
        name,
        numbers: Some((1, count)),
        start,
        step,
        fields,
        recorded: None,
    }
}

const fn only(recorded: &'static [u8], group: Group) -> Group {
    Group {
        recorded: Some(recorded),
        ..group
    }
}

const fn one(name: &'static str, fields: &'static [Field]) -> Group {
    one_at(name, 0, fields)
}

const fn one_at(name: &'static str, start: usize, fields: &'static [Field]) -> Group {
    Group {
        name,
        numbers: None,
        start,
        step: 0,
        fields,
        recorded: None,
    }
}

const POWER: Form = Form::Word(0, 10_000);
const LOWER_POWER: Form = Form::Word(0, 9_900);
const UPPER_POWER: Form = Form::Word(100, 10_000);
const SPEED: Form = Form::Word(0, 15_000);
const FACTOR: Form = Form::Word(0, 30_000);
const TEMPERATURE: Form = Form::Signed(-4_000, 12_000);
const CURVE_TEMPERATURE: Form = Form::Signed(-2_000, 11_000);
const OFFSET: Form = Form::Signed(-1_000, 1_000);
const DISPLAYED_FLOW: Form = Form::Word(0, 30_000);
const COLOUR: Form = Form::Word(0, 4_095);
const ALARM_LEVEL: Form = Form::Byte(3);
const SWITCH: Form = Form::Switch { on: 1, off: 0 };
const REVERSED_SWITCH: Form = Form::Switch { on: 0, off: 1 };

const FAN: &[Field] = &[
    on_both("minimum-speed", 0, SPEED),
    on_both("maximum-speed", 2, SPEED),
    on_both("minimum-power", 4, LOWER_POWER),
    on_both("maximum-power", 6, UPPER_POWER),
    on_a_6("boost-power", 8, POWER),
    on_a_6("boost-time", 0x0A, Form::Word(1, 600)),
    on_both("hold-minimum-power", 0x0E, Form::Bit(1)),
    on_a_6("fuse", 0x0E, Form::Bit(2)),
    on_a_6("start-boost", 0x0E, Form::Bit(4)),
    on_both("control", 0x0F, Form::FanControl),
    on_both("source", 0x10, Form::Controller),
    on_a_6("fuse-current", 0x12, Form::Word(200, 3_000)),
];

const TWO_POINT: &[Field] = &[
    on_both("source", 0, Form::Source),
    on_both("on", 2, TEMPERATURE),
    on_both("off", 4, TEMPERATURE),
];

const TARGET: &[Field] = &[
    on_both("source", 0, Form::Source),
    on_both("temperature", 2, TEMPERATURE),
    on_both("factor-p", 4, FACTOR),
    on_both("factor-i", 6, FACTOR),
    on_both("factor-d", 8, FACTOR),
    on_both("reset-time", 0x0A, Form::Word(1, 600)),
    on_both("hysteresis", 0x0C, Form::Word(0, 1_000)),
];

const CURVE: &[Field] = &[
    on_both("source", 0, Form::Source),
    on_both("startup-temperature", 2, CURVE_TEMPERATURE),
    at_points("temperature", CURVE_TEMPERATURE_OFFSET, CURVE_TEMPERATURE),
    at_points("power", CURVE_POWER_OFFSET, POWER),
];

const LED: &[Field] = &[
    on_a_6("source", 0, Form::Source),
    on_a_6("from", 2, TEMPERATURE),
    on_a_6("to", 4, TEMPERATURE),
    on_a_6("mode", 6, Form::Byte(3)),
    on_a_6("effect-speed", 7, Form::Byte(9)),
    on_a_6("colour1-hue", 9, COLOUR),
    on_a_6("colour1-saturation", 0x0B, COLOUR),
    on_a_6("colour1-brightness", 0x0D, COLOUR),
    on_a_6("colour2-hue", 0x0F, COLOUR),
    on_a_6("colour2-saturation", 0x11, COLOUR),
    on_a_6("colour2-brightness", 0x13, COLOUR),
];

const OUTPUT: &[Field] = &[
    on_a_6("source", 0, Form::Controller),
    on_a_6("minimum-power", 2, LOWER_POWER),
    on_a_6("maximum-power", 4, UPPER_POWER),
    on_a_6("hold-minimum-power", 6, Form::Bit(1)),
    on_a_6("switched", 6, Form::Bit(2)),
];

const RELAY: &[Field] = &[
    on_a_6("source", 0, Form::Controller),
    on_a_6("off-below", 2, LOWER_POWER),
    on_a_6("on-above", 4, UPPER_POWER),
];

const SOFTWARE_OFFSET: usize = 0xFB;
const VIRTUAL_OFFSET: usize = 0x10B;

const SOFTWARE: &[Field] = &[
    on_a_6("enabled", 0, SWITCH),
    on_both("fallback", 1, Form::Fallback),
    on_both("timeout", 3, Form::Timeout),
];

const VIRTUAL: &[Field] = &[
    on_a_6("source1", 0, Form::Source),
    on_a_6("source2", 2, Form::Source),
    on_a_6("source3", 4, Form::Source),
    on_a_6("mode", 6, Form::Byte(4)),
];

const FLOW: &[Field] = &[
    on_a_6("pulses-per-litre", 0, Form::Word(100, 1_000)),
    on_a_6("display-minimum", 2, DISPLAYED_FLOW),
    on_a_6("display-maximum", 4, DISPLAYED_FLOW),
];

const TEMPERATURE_ALARM: &[Field] = &[
    on_a_6("source", 0, Form::Source),
    on_a_6("type", 2, Form::Byte(2)),
    on_a_6("warning", 3, TEMPERATURE),
    on_a_6("warning-level", 5, ALARM_LEVEL),
    on_a_6("alarm", 6, TEMPERATURE),
    on_a_6("alarm-level", 8, ALARM_LEVEL),
];

const FAN_ALARM: &[Field] = &[
    on_a_6("warning", 0, Form::Byte(3)),
    on_a_6("warning-level", 1, ALARM_LEVEL),
    on_a_6("alarm", 2, Form::Byte(3)),
    on_a_6("alarm-level", 3, ALARM_LEVEL),
];

const FLOW_ALARM: &[Field] = &[
    on_a_6("source", 0, Form::Code(FLOW_SENSORS)),
    on_a_6("type", 2, Form::Byte(2)),
    on_a_6("warning", 3, Form::Word(0, 32_767)),
    on_a_6("warning-level", 5, ALARM_LEVEL),
    on_a_6("alarm", 6, Form::Word(0, 32_767)),
    on_a_6("alarm-level", 8, ALARM_LEVEL),
];

const POWER_MEASUREMENT: &[Field] = &[
    on_a_6("flow", 0, Form::Code(FLOW_SENSORS)),
    on_a_6("source1", 2, Form::Source),
    on_a_6("source2", 4, Form::Source),
];

const PUMP_ALARM: &[Field] = &[
    on_a_6("source", 0, Form::Code(PUMPS)),
    on_a_6("enabled", 2, REVERSED_SWITCH),
    on_a_6("level", 3, ALARM_LEVEL),
];

const FILL_ALARM: &[Field] = &[
    on_a_6("source", 0, Form::Code(&[])),
    on_a_6("enabled", 2, REVERSED_SWITCH),
    on_a_6("warning", 3, POWER),
    on_a_6("warning-level", 5, ALARM_LEVEL),
    on_a_6("alarm", 6, POWER),
    on_a_6("alarm-level", 8, ALARM_LEVEL),
];

const LEVEL: &[Field] = &[
    on_a_6("led", 0, SWITCH),
    on_a_6("action1", 1, Form::Action),
    on_a_6("action2", 3, Form::Action),
    on_a_6("action3", 5, Form::Action),
];

const TIMER: &[Field] = &[
    on_a_6("days", 0, Form::LowBits),
    on_a_6("time", 1, Form::Seconds(86_399)),
    on_a_6("action", 5, Form::Action),
];

const DISPLAY: &[Field] = &[
    on_a_6("language", 0x1A, Form::Byte(1)),
    on_a_6("inverted", 0x26, SWITCH),
    on_a_6("temperature-unit", 0xC5, Form::Byte(2)),
    on_a_6("flow-unit", 0xC6, Form::Byte(5)),
    on_a_6("menu-time", 0x2C, Form::Word(5, 600)),
    on_a_6("page-time", 0xD3, Form::Word(5, 600)),
    on_a_6("backlight", 0x1F, POWER),
    on_a_6("backlight-standby", 0xC9, POWER),
    on_a_6("backlight-dimmed", 0x21, POWER),
    on_a_6("contrast", 0x1B, POWER),
    on_a_6("contrast-standby", 0x1D, POWER),
    on_a_6("dim", 0x25, REVERSED_SWITCH),
    on_a_6("dim-after", 0x23, Form::Word(5, 600)),
];

const KEYS: &[Field] = &[
    on_a_6("volume", 0xC8, Form::Byte(3)),
    on_a_6("brightness", 0x27, POWER),
    on_a_6("brightness-inactive", 0x29, POWER),
    on_a_6("brightness-standby", 0xCD, POWER),
    on_a_6("disabled", 0x10, Form::Switch { on: 0xFF, off: 1 }),
];

const TIME: &[Field] = &[
    on_a_6("zone", 0x2E, Form::Signed(-11, 12)),
    on_a_6("summer-time", 0x30, Form::Bit(1)),
    on_a_6("24-hours", 0x30, Form::Bit(2)),
    on_a_6("day-first", 0x30, Form::Bit(4)),
];

const LOG: &[Field] = &[
    on_a_6("interval", 0, Form::Byte(8)),
    on_a_6("source", 1, Form::LogSource),
];

const GROUPS: &[Group] = &[
    many("fan", 8, FAN_BLOCK_START, FAN_BLOCK_LEN, FAN),
    many("two-point", 16, TWO_POINT_START, TWO_POINT_LEN, TWO_POINT),
    many("preset", 32, PRESET_START, 2, &[on_both("power", 0, POWER)]),
    many("target", 8, PID_START, PID_LEN, TARGET),
    many("curve", 4, CURVE_START, CURVE_LEN, CURVE),
    many("led", 1, LED_SETTINGS_START, 0, LED),
    one_at("led-red", 0x314, OUTPUT),
    one_at("led-green", 0x31B, OUTPUT),
    one_at("led-blue", 0x322, OUTPUT),
    one_at("relay", 0x329, RELAY),
    many("power", 2, 0x330, 7, OUTPUT),
    many("temperature", 8, 0xDB, 2, &[on_both("offset", 0, OFFSET)]),
    Group {
        numbers: Some((9, 8)),
        ..many("temperature", 8, 0xEB, 2, &[on_a_6("offset", 0, OFFSET)])
    },
    many("amplifier", 4, 0x133, 2, &[on_a_6("offset", 0, OFFSET)]),
    many(
        "software",
        8,
        SOFTWARE_SETTINGS_START,
        SOFTWARE_SETTINGS_LEN,
        SOFTWARE,
    ),
    many(
        "software",
        8,
        SOFTWARE_OFFSET,
        2,
        &[on_a_6("offset", 0, OFFSET)],
    ),
    many(
        "virtual",
        4,
        VIRTUAL_SETTINGS_START,
        VIRTUAL_SETTINGS_LEN,
        VIRTUAL,
    ),
    many(
        "virtual",
        4,
        VIRTUAL_OFFSET,
        2,
        &[on_a_6("offset", 0, OFFSET)],
    ),
    only(&[1, 2, 3], many("flow", 14, 0x19F, 6, FLOW)),
    many("power-measurement", 4, 0x1F3, 6, POWER_MEASUREMENT),
    many("temperature-alarm", 16, 0x7CE, 9, TEMPERATURE_ALARM),
    many("fan-alarm", 8, 0x85E, 4, FAN_ALARM),
    many("flow-alarm", 4, 0x88E, 9, FLOW_ALARM),
    many("pump-alarm", 4, 0x8B2, 4, PUMP_ALARM),
    many("fill-alarm", 4, 0x8C2, 9, FILL_ALARM),
    one("alarms", &[on_a_6("delay", 0x7CC, Form::Word(0, 3_600))]),
    Group {
        numbers: Some((0, 4)),
        ..many("alarm-level", 4, 0x7B0, 7, LEVEL)
    },
    many("timer", 16, 0x90A, 7, TIMER),
    one("display", DISPLAY),
    one("keys", KEYS),
    one("time", TIME),
    one(
        "outputs",
        &[on_a_6(
            "other-tools",
            0xA4D,
            Form::Switch {
                on: 0xAA,
                off: 0xFF,
            },
        )],
    ),
    many("log", 16, 0x780, 3, LOG),
    one(
        "aquabus",
        &[
            on_a_6("reduce-speed", 0xA56, Form::Bit(1)),
            on_a_6("sync-time", 0xA56, Form::Bit(2)),
        ],
    ),
];

// The lower field, the upper one, and whether both may hold the same value.
const LIMITS: &[(&str, &str, bool)] = &[
    ("minimum-speed", "maximum-speed", true),
    ("minimum-power", "maximum-power", false),
    ("off-below", "on-above", false),
    ("from", "to", true),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Setting {
    group: u8,
    item: u8,
    field: u8,
    point: u8,
}

fn number(text: &str) -> Option<u8> {
    text.parse()
        .ok()
        .filter(|number: &u8| number.to_string() == text)
}

impl Setting {
    pub fn all() -> impl Iterator<Item = Self> {
        (0..).zip(GROUPS).flat_map(|(group, entry)| {
            let items = entry.numbers.map_or(1, |(_, count)| count);
            (0..items).flat_map(move |item| {
                (0..).zip(entry.fields).flat_map(move |(field, place)| {
                    let points = if place.points { CURVE_POINTS } else { 1 };
                    (0..points).map(move |point| Self {
                        group,
                        item,
                        field,
                        point,
                    })
                })
            })
        })
    }

    fn group(self) -> &'static Group {
        &GROUPS[usize::from(self.group)]
    }

    fn field(self) -> &'static Field {
        &self.group().fields[usize::from(self.field)]
    }

    fn beside(self, name: &str) -> Option<Self> {
        let field = self.group().fields.iter().position(|f| f.name == name)?;
        Some(Self {
            field: u8::try_from(field).ok()?,
            ..self
        })
    }

    fn place(self) -> usize {
        let group = self.group();
        let field = self.field();
        group.start
            + usize::from(self.item) * group.step
            + field.offset
            + 2 * usize::from(self.point)
    }

    pub fn on_model(self, model: Model) -> bool {
        let group = self.group();
        let number = group.numbers.map_or(0, |(first, _)| first + self.item);
        (self.field().on_a_5 || model == Model::Aquaero6)
            && group.recorded.is_none_or(|items| items.contains(&number))
            && (self.field().form != Form::FanControl
                || usize::from(self.item) < OUTPUT_COUNT
                || model == Model::Aquaero6)
    }

    pub fn accepts(self, model: Model, raw: i32) -> bool {
        let word = |takes: &dyn Fn(u16) -> bool| u16::try_from(raw).is_ok_and(takes);
        self.on_model(model)
            && match self.field().form {
                Form::Word(low, high) => (i32::from(low)..=i32::from(high)).contains(&raw),
                Form::Signed(low, high) => (i32::from(low)..=i32::from(high)).contains(&raw),
                Form::Byte(high) => (0..=i32::from(high)).contains(&raw),
                Form::Seconds(high) => u32::try_from(raw).is_ok_and(|raw| raw <= high),
                Form::Bit(_) | Form::Switch { .. } => raw == 0 || raw == 1,
                Form::FanControl => {
                    let fan = usize::from(self.item);
                    raw == 0
                        || raw == 1
                        || (raw == 2 && (fan >= OUTPUT_COUNT || model.can_pwm(fan)))
                }
                Form::LowBits => (0..=0x7F).contains(&raw),
                Form::Source => word(&|raw| raw == NO_SOURCE || model.takes_source(raw)),
                Form::Controller => {
                    word(&|raw| raw == CONTROLLER_NONE || model.knows_controller(raw))
                }
                Form::Action => raw == NO_ACTION || (0..=LAST_ACTION).contains(&raw),
                Form::Code(codes) => word(&|raw| raw == NO_SOURCE || codes.contains(&raw)),
                Form::LogSource => word(&|raw| {
                    raw == NO_SOURCE
                        || model.takes_source(raw)
                        || (CONTROLLER_PID..CONTROLLER_END).contains(&raw)
                        || LOGGED.iter().any(|codes| codes.contains(&raw))
                }),
                Form::Fallback => {
                    let (low, high) = model.software_limits().fallback;
                    (i32::from(low)..=i32::from(high)).contains(&raw)
                }
                Form::Timeout => {
                    let (low, high) = model.software_limits().timeout;
                    (i32::from(low)..=i32::from(high)).contains(&raw)
                }
            }
    }

    fn read(self, report: &[u8]) -> i32 {
        let at = self.place();
        let word = u16::from_be_bytes([report[at], report[at + 1]]);
        match self.field().form {
            Form::Signed(..) | Form::Fallback => i32::from(word.cast_signed()),
            Form::Word(..)
            | Form::Source
            | Form::Controller
            | Form::Action
            | Form::Code(_)
            | Form::LogSource
            | Form::Timeout => i32::from(word),
            Form::Byte(_) | Form::FanControl => i32::from(report[at]),
            Form::Seconds(_) => {
                i32::from_be_bytes([report[at], report[at + 1], report[at + 2], report[at + 3]])
            }
            Form::Bit(mask) => i32::from(report[at] & mask != 0),
            Form::LowBits => i32::from(report[at] & 0x7F),
            Form::Switch { on, .. } => i32::from(report[at] == on),
        }
    }

    fn write(self, report: &mut [u8], raw: i32) {
        let at = self.place();
        let bytes = raw.to_be_bytes();
        match self.field().form {
            Form::Word(..)
            | Form::Signed(..)
            | Form::Source
            | Form::Controller
            | Form::Action
            | Form::Code(_)
            | Form::LogSource
            | Form::Fallback
            | Form::Timeout => report[at..at + 2].copy_from_slice(&bytes[2..]),
            Form::Byte(_) | Form::FanControl => report[at] = bytes[3],
            Form::Seconds(_) => report[at..at + 4].copy_from_slice(&bytes),
            Form::LowBits => report[at] = report[at] & 0x80 | bytes[3],
            Form::Bit(mask) if raw == 0 => report[at] &= !mask,
            Form::Bit(mask) => report[at] |= mask,
            Form::Switch { on, off } => report[at] = if raw == 0 { off } else { on },
        }
    }
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let group = self.group();
        f.write_str(group.name)?;
        if let Some((first, _)) = group.numbers {
            write!(f, "{}", first + self.item)?;
        }
        f.write_str(".")?;
        if self.field().points {
            write!(f, "point{}.", self.point + 1)?;
        }
        f.write_str(self.field().name)
    }
}

impl FromStr for Setting {
    type Err = UnknownSetting;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let found = text.split_once('.').and_then(|(head, rest)| {
            (0..).zip(GROUPS).find_map(|(group, entry)| {
                let item = match entry.numbers {
                    None => (head == entry.name).then_some(0)?,
                    Some((first, count)) => number(head.strip_prefix(entry.name)?)?
                        .checked_sub(first)
                        .filter(|item| *item < count)?,
                };
                (0..).zip(entry.fields).find_map(|(field, place)| {
                    let point = if place.points {
                        let (point, name) = rest.strip_prefix("point")?.split_once('.')?;
                        number(point)?
                            .checked_sub(1)
                            .filter(|point| *point < CURVE_POINTS && name == place.name)?
                    } else {
                        (rest == place.name).then_some(0)?
                    };
                    Some(Self {
                        group,
                        item,
                        field,
                        point,
                    })
                })
            })
        });
        found.ok_or_else(|| UnknownSetting(text.to_owned()))
    }
}

impl Settings {
    pub fn get(&self, setting: Setting) -> i32 {
        setting.read(&self.report)
    }

    /// Whether the byte behind a switch or a set of switches is one whose meaning is known.
    pub fn is_known(&self, setting: Setting) -> bool {
        let byte = self.report[setting.place()];
        match setting.field().form {
            Form::Switch { on, off } => byte == on || byte == off,
            Form::LowBits => byte & 0x80 == 0,
            _ => true,
        }
    }

    /// Also names a switch that only changes from one byte for off to another.
    pub fn differences(&self, after: &Self) -> Vec<(Setting, i32)> {
        let other_off = |setting: Setting| {
            let at = setting.place();
            matches!(setting.field().form, Form::Switch { .. })
                && self.report[at] != after.report[at]
        };
        Setting::all()
            .map(|setting| (setting, after.get(setting)))
            .filter(|&(setting, value)| self.get(setting) != value || other_off(setting))
            .collect()
    }

    /// The source an output reads through the controller with this code.
    fn source_behind(&self, code: u16) -> Option<u16> {
        if CONTROLLER_LED_1.contains(&code) {
            let by_sensor = self.report[LED_SETTINGS_START + LED_MODE_OFFSET] == 0;
            return by_sensor.then(|| self.word(LED_SETTINGS_START));
        }
        let (first, start, step) = match code {
            CONTROLLER_PID..CONTROLLER_TWO_POINT => (CONTROLLER_PID, PID_START, PID_LEN),
            CONTROLLER_TWO_POINT..CONTROLLER_CURVE => {
                (CONTROLLER_TWO_POINT, TWO_POINT_START, TWO_POINT_LEN)
            }
            CONTROLLER_CURVE..CONTROLLER_PRESET => (CONTROLLER_CURVE, CURVE_START, CURVE_LEN),
            _ => return None,
        };
        Some(self.word(start + usize::from(code - first) * step))
    }

    /// The sources whose readings show that `source` has one in `after`: the source itself, or
    /// what a virtual sensor reads there if its sources change.
    fn shown_by(&self, after: &Self, source: u16) -> Vec<u16> {
        let mut next = vec![source];
        let (mut read, mut seen) = (Vec::new(), Vec::new());
        let mut changes = false;
        while let Some(source) = next.pop() {
            let Some(TemperatureSource::Virtual(number)) = TemperatureSource::from_raw(source)
            else {
                read.push(source);
                continue;
            };
            if seen.contains(&number) {
                continue;
            }
            seen.push(number);
            let at = VIRTUAL_SETTINGS_START + usize::from(number - 1) * VIRTUAL_SETTINGS_LEN;
            changes |= self.report[at..at + 6] != after.report[at..at + 6];
            let sources = (0..3).map(|n| after.word(at + 2 * n));
            next.extend(sources.filter(|&source| source != NO_SOURCE));
        }
        if changes { read } else { vec![source] }
    }

    /// The temperature sources that need a reading before `after` is written: each newly chosen
    /// one, and the one behind each output whose control changes. A controller without a source
    /// needs none.
    pub fn sources_needed(&self, after: &Self) -> Vec<u16> {
        let mut needed: Vec<u16> = Setting::all()
            .filter(|setting| setting.field().form == Form::Source)
            .map(|setting| (self.word(setting.place()), after.word(setting.place())))
            .filter(|&(old, new)| old != new && new != NO_SOURCE)
            .flat_map(|(_, new)| self.shown_by(after, new))
            .collect();
        let outputs = Setting::all()
            .filter(|setting| setting.field().form == Form::Controller)
            .map(Setting::place);
        let later_slots = (8..OUTPUT_COUNT + AQUABUS_FAN_COUNT)
            .map(|slot| FAN_BLOCK_START + slot * FAN_BLOCK_LEN + 0x10);
        for at in outputs.chain(later_slots) {
            let behind = |settings: &Self| {
                let code = settings.word(at);
                (code, settings.source_behind(code))
            };
            let (code, source) = behind(after);
            let Some(source) = source else { continue };
            let read = self.shown_by(after, source);
            if behind(self) == (code, Some(source)) && read == [source] {
                continue;
            }
            needed.extend(read.into_iter().filter(|&source| source != NO_SOURCE));
        }
        needed.sort_unstable();
        needed.dedup();
        needed
    }

    /// Whether settings alone lead back to these bytes. Some switches have more than one byte for off.
    pub fn leads_back_to(&self, before: &Self) -> bool {
        let mut report = self.report.clone();
        for (setting, value) in self.differences(before) {
            setting.write(&mut report, value);
        }
        for setting in Setting::all().filter(|s| matches!(s.field().form, Form::Switch { .. })) {
            let at = setting.place();
            report[at] = before.report[at];
        }
        self != before && report == before.report
    }

    pub fn with_changes(
        &self,
        model: Model,
        changes: &[(Setting, i32)],
    ) -> Result<Self, SettingsError> {
        let found = self.word(SETTINGS_STRUCTURE_OFFSET);
        if found != STRUCTURE_VERSION {
            return Err(SettingsError::Structure { found });
        }
        let mut after = self.clone();
        for (index, &(setting, value)) in changes.iter().enumerate() {
            if changes[..index]
                .iter()
                .any(|(earlier, _)| *earlier == setting)
            {
                return Err(SettingsError::SettingTwice { setting });
            }
            if !setting.on_model(model) {
                return Err(SettingsError::SettingModel { setting, model });
            }
            if !setting.accepts(model, value) {
                return Err(SettingsError::SettingValue { setting });
            }
            if self.get(setting) != value {
                setting.write(&mut after.report, value);
            }
        }
        for &(setting, _) in changes {
            after.check_beside(setting)?;
            after.check_software_state(setting, model)?;
            if setting.group().name == "virtual" && after.feeds_itself(setting) {
                return Err(SettingsError::SettingValue { setting });
            }
        }
        Ok(after)
    }

    fn check_software_state(&self, setting: Setting, model: Model) -> Result<(), SettingsError> {
        let state = SOFTWARE_SETTINGS_START + usize::from(setting.item) * SOFTWARE_SETTINGS_LEN;
        if matches!(setting.field().form, Form::Fallback | Form::Timeout)
            && !Software::state_known(self.report[state], model)
        {
            return Err(SettingsError::SoftwareState);
        }
        Ok(())
    }

    /// Whether a virtual sensor reads itself, also through others.
    fn feeds_itself(&self, setting: Setting) -> bool {
        let own = u16::from(setting.item);
        let mut next = vec![own];
        let mut seen = Vec::new();
        while let Some(item) = next.pop() {
            for source in 0..3 {
                let at =
                    VIRTUAL_SETTINGS_START + usize::from(item) * VIRTUAL_SETTINGS_LEN + 2 * source;
                if let Some(TemperatureSource::Virtual(number)) =
                    TemperatureSource::from_raw(self.word(at))
                {
                    let read = number - 1;
                    if read == own {
                        return true;
                    }
                    if !seen.contains(&read) {
                        seen.push(read);
                        next.push(read);
                    }
                }
            }
        }
        false
    }

    fn check_beside(&self, setting: Setting) -> Result<(), SettingsError> {
        let name = setting.field().name;
        for &(low, high, same) in LIMITS {
            if name != low && name != high {
                continue;
            }
            if let (Some(low), Some(high)) = (setting.beside(low), setting.beside(high)) {
                let (from, to) = (self.get(low), self.get(high));
                if from > to || (from == to && !same) {
                    return Err(SettingsError::SettingOrder { low, high });
                }
            }
        }
        if setting.field().points && setting.field().form == CURVE_TEMPERATURE {
            let points = (0..CURVE_POINTS).map(|point| Setting { point, ..setting });
            for (low, high) in points.clone().zip(points.skip(1)) {
                if self.get(low) > self.get(high) {
                    return Err(SettingsError::SettingOrder { low, high });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
    use super::*;

    const SIX: Model = Model::Aquaero6;

    fn setting(name: &str) -> Setting {
        name.parse().unwrap()
    }

    fn settings(bytes: &[(usize, &[u8])]) -> Settings {
        let mut report: Vec<u8> = (0..SETTINGS_REPORT_LEN)
            .map(|i| (i * 7 % 251) as u8)
            .collect();
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for sensor in 0..8 {
            report[0x177 + 5 * sensor] = 1;
        }
        for sensor in 0..4 {
            report[0x15B + 7 * sensor..0x161 + 7 * sensor].fill(0xFF);
        }
        report[0x72E..0x732].copy_from_slice(&[0xF0, 0x60, 0x2E, 0xE0]);
        for point in 0..16u16 {
            let at = 0x664 + 2 * usize::from(point);
            report[at..at + 2].copy_from_slice(&(2000 + 500 * point).to_be_bytes());
        }
        for (at, bytes) in bytes {
            report[*at..at + bytes.len()].copy_from_slice(bytes);
        }
        Settings::from_report(&report).unwrap()
    }

    fn zeros() -> Settings {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        Settings::from_report(&report).unwrap()
    }

    #[test]
    fn every_setting_has_one_name_and_only_that_name() {
        let names: HashSet<String> = Setting::all()
            .map(|setting| {
                let name = setting.to_string();
                assert_eq!(name.parse(), Ok(setting), "{name}");
                name
            })
            .collect();
        assert_eq!(names.len(), Setting::all().count());
        for wrong in [
            "",
            "fan1",
            "fan0.source",
            "fan01.source",
            "fan+1.source",
            "fan9.source",
            "fan1.point1.source",
            "curve1.temperature",
            "curve1.point0.temperature",
            "curve1.point17.power",
            "curve5.source",
            "led2.source",
            "alarm-level4.led",
            "temperature17.offset",
            "flow-alarm5.type",
            "relay1.source",
            "software1.point1.offset",
            "fan1.source ",
        ] {
            assert!(wrong.parse::<Setting>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_values_the_windows_software_wrote_change_exactly_the_recorded_bytes() {
        // Name, place, bytes before, value, bytes after.
        type Recorded = (&'static str, usize, &'static [u8], i32, &'static [u8]);
        let recorded: &[Recorded] = &[
            ("fan1.minimum-speed", 0x20C, &[0, 0], 15000, &[0x3A, 0x98]),
            ("fan1.maximum-speed", 0x20E, &[0, 0], 15000, &[0x3A, 0x98]),
            ("fan1.minimum-power", 0x210, &[0, 0], 9900, &[0x26, 0xAC]),
            (
                "fan1.maximum-power",
                0x212,
                &[0x27, 0x10],
                9900,
                &[0x26, 0xAC],
            ),
            ("fan1.boost-power", 0x214, &[0x27, 0x10], 0, &[0, 0]),
            ("fan1.boost-time", 0x216, &[0, 1], 600, &[2, 0x58]),
            ("fan1.hold-minimum-power", 0x21A, &[5], 0, &[4]),
            ("fan1.fuse", 0x21A, &[5], 1, &[7]),
            ("fan1.start-boost", 0x21A, &[5], 0, &[1]),
            ("fan1.control", 0x21B, &[0], 1, &[1]),
            ("fan1.source", 0x21C, &[0, 0x48], 0xFFFF, &[0xFF, 0xFF]),
            ("fan1.source", 0x21C, &[0xFF, 0xFF], 0x7C, &[0, 0x7C]),
            ("fan5.source", 0x26C, &[0, 0x59], 0x48, &[0, 0x48]),
            ("fan5.control", 0x26B, &[0], 1, &[1]),
            ("fan5.control", 0x26B, &[0], 2, &[2]),
            ("fan1.fuse-current", 0x21E, &[3, 0xE8], 200, &[0, 0xC8]),
            ("two-point1.source", 0x4FC, &[0xFF, 0xFF], 0x0A, &[0, 0x0A]),
            ("two-point1.on", 0x4FE, &[0x0D, 0xAC], -4000, &[0xF0, 0x60]),
            ("two-point1.off", 0x500, &[0xF0, 0x60], 12000, &[0x2E, 0xE0]),
            ("preset1.power", 0x55C, &[0x27, 0x10], 0, &[0, 0]),
            ("preset2.power", 0x55E, &[0x27, 0x10], 9900, &[0x26, 0xAC]),
            (
                "target1.temperature",
                0x59E,
                &[3, 0x20],
                -4000,
                &[0xF0, 0x60],
            ),
            ("target2.temperature", 0x5AE, &[5, 0x14], 1400, &[5, 0x78]),
            ("target1.factor-p", 0x5A0, &[0, 0], 30000, &[0x75, 0x30]),
            ("target1.factor-i", 0x5A2, &[1, 0x2C], 310, &[1, 0x36]),
            ("target1.factor-d", 0x5A4, &[0, 0], 30000, &[0x75, 0x30]),
            ("target1.reset-time", 0x5A6, &[0, 1], 600, &[2, 0x58]),
            ("target1.hysteresis", 0x5A8, &[0, 0], 1000, &[3, 0xE8]),
            ("target3.source", 0x5BC, &[0, 0x18], 0xFFFF, &[0xFF, 0xFF]),
            (
                "curve2.startup-temperature",
                0x662,
                &[0xF8, 0x30],
                11000,
                &[0x2A, 0xF8],
            ),
            (
                "curve2.point1.temperature",
                0x664,
                &[7, 0xD0],
                2100,
                &[8, 0x34],
            ),
            ("curve2.point1.power", 0x684, &[7, 0xD0], 2550, &[9, 0xF6]),
            (
                "curve2.point16.power",
                0x6A2,
                &[0x27, 0x10],
                6000,
                &[0x17, 0x70],
            ),
            ("led1.source", 0x72C, &[0xFF, 0xFF], 0, &[0, 0]),
            ("led1.from", 0x72E, &[9, 0xC4], 2600, &[0x0A, 0x28]),
            ("led1.to", 0x730, &[0x0F, 0xA0], 4100, &[0x10, 4]),
            ("led1.mode", 0x732, &[2], 3, &[3]),
            ("led1.effect-speed", 0x733, &[0], 9, &[9]),
            ("led1.colour1-hue", 0x735, &[0, 0], 1365, &[5, 0x55]),
            (
                "led1.colour1-saturation",
                0x737,
                &[0, 0],
                4095,
                &[0x0F, 0xFF],
            ),
            (
                "led1.colour1-brightness",
                0x739,
                &[0x0F, 0xFF],
                2055,
                &[8, 7],
            ),
            ("led1.colour2-hue", 0x73B, &[0, 0], 3752, &[0x0E, 0xA8]),
            (
                "led1.colour2-saturation",
                0x73D,
                &[0x0F, 0xFF],
                3071,
                &[0x0B, 0xFF],
            ),
            ("led1.colour2-brightness", 0x73F, &[8, 7], 0, &[0, 0]),
            ("led-red.source", 0x314, &[0xFF, 0xFF], 0x48, &[0, 0x48]),
            ("led-red.minimum-power", 0x316, &[0, 0], 9900, &[0x26, 0xAC]),
            (
                "led-red.maximum-power",
                0x318,
                &[0x27, 0x10],
                100,
                &[0, 0x64],
            ),
            ("led-red.switched", 0x31A, &[0], 1, &[2]),
            ("led-green.minimum-power", 0x31D, &[0, 0], 100, &[0, 0x64]),
            ("led-green.hold-minimum-power", 0x321, &[0], 1, &[1]),
            (
                "led-blue.maximum-power",
                0x326,
                &[0x27, 0x10],
                9900,
                &[0x26, 0xAC],
            ),
            ("led-blue.switched", 0x328, &[2], 0, &[0]),
            ("relay.source", 0x329, &[0xFF, 0xFF], 0x48, &[0, 0x48]),
            ("relay.off-below", 0x32B, &[0, 0], 4500, &[0x11, 0x94]),
            ("relay.on-above", 0x32D, &[0x27, 0x10], 5500, &[0x15, 0x7C]),
            ("power1.source", 0x330, &[0, 0x48], 0xFFFF, &[0xFF, 0xFF]),
            (
                "power1.maximum-power",
                0x334,
                &[0x27, 0x10],
                9900,
                &[0x26, 0xAC],
            ),
            ("power2.minimum-power", 0x339, &[0, 0], 9900, &[0x26, 0xAC]),
            ("power2.hold-minimum-power", 0x33D, &[0], 1, &[1]),
            ("temperature1.offset", 0xDB, &[0, 0], -1000, &[0xFC, 0x18]),
            ("software1.offset", 0xFB, &[0xFC, 0x18], 1000, &[3, 0xE8]),
            ("virtual3.offset", 0x10F, &[0, 0], 200, &[0, 0xC8]),
            ("software1.enabled", 0x177, &[1], 0, &[0]),
            (
                "software1.fallback",
                0x178,
                &[0x13, 0x88],
                -4000,
                &[0xF0, 0x60],
            ),
            ("software1.timeout", 0x17A, &[1, 0x2C], 1, &[0, 1]),
            ("virtual3.source1", 0x169, &[0xFF, 0xFF], 0, &[0, 0]),
            ("virtual3.source2", 0x16B, &[0xFF, 0xFF], 7, &[0, 7]),
            ("virtual3.source3", 0x16D, &[0, 0x0A], 0xFFFF, &[0xFF, 0xFF]),
            ("virtual3.source1", 0x169, &[0, 0x19], 0x2C, &[0, 0x2C]),
            ("virtual3.mode", 0x16F, &[3], 4, &[4]),
            ("flow1.pulses-per-litre", 0x19F, &[2, 0x0A], 147, &[0, 0x93]),
            (
                "flow1.display-minimum",
                0x1A1,
                &[0, 0],
                30000,
                &[0x75, 0x30],
            ),
            ("flow1.display-maximum", 0x1A3, &[5, 0xDC], 1550, &[6, 0x0E]),
            ("flow3.display-minimum", 0x1AD, &[0, 0], 50, &[0, 0x32]),
            (
                "temperature-alarm1.source",
                0x7CE,
                &[0xFF, 0xFF],
                0x0A,
                &[0, 0x0A],
            ),
            ("temperature-alarm1.type", 0x7D0, &[0], 2, &[2]),
            (
                "temperature-alarm1.warning",
                0x7D1,
                &[0x0F, 0xA0],
                4100,
                &[0x10, 4],
            ),
            ("temperature-alarm1.warning-level", 0x7D3, &[3], 1, &[1]),
            (
                "temperature-alarm1.alarm",
                0x7D4,
                &[0x13, 0x88],
                5150,
                &[0x14, 0x1E],
            ),
            ("temperature-alarm1.alarm-level", 0x7D6, &[3], 2, &[2]),
            (
                "temperature-alarm2.source",
                0x7D7,
                &[0xFF, 0xFF],
                0,
                &[0, 0],
            ),
            (
                "temperature-alarm16.source",
                0x855,
                &[0xFF, 0xFF],
                0,
                &[0, 0],
            ),
            (
                "power-measurement1.flow",
                0x1F3,
                &[0xFF, 0xFF],
                0x88,
                &[0, 0x88],
            ),
            (
                "power-measurement1.source1",
                0x1F5,
                &[0xFF, 0xFF],
                0,
                &[0, 0],
            ),
            (
                "power-measurement1.source2",
                0x1F7,
                &[0, 7],
                0xFFFF,
                &[0xFF, 0xFF],
            ),
            ("flow-alarm1.source", 0x88E, &[0xFF, 0xFF], 0x8A, &[0, 0x8A]),
            ("fan-alarm1.warning", 0x85E, &[3], 0, &[0]),
            ("fan-alarm1.warning-level", 0x85F, &[2], 3, &[3]),
            ("fan-alarm1.alarm", 0x860, &[3], 0, &[0]),
            ("fan-alarm1.alarm-level", 0x861, &[2], 0, &[0]),
            ("flow-alarm1.type", 0x890, &[0], 1, &[1]),
            ("flow-alarm1.warning", 0x891, &[0, 0], 32767, &[0x7F, 0xFF]),
            ("flow-alarm1.warning-level", 0x893, &[1], 0, &[0]),
            ("flow-alarm1.alarm", 0x894, &[0, 0xC8], 210, &[0, 0xD2]),
            ("flow-alarm1.alarm-level", 0x896, &[2], 0, &[0]),
            ("pump-alarm1.enabled", 0x8B4, &[1], 1, &[0]),
            ("pump-alarm1.level", 0x8B5, &[2], 3, &[3]),
            ("fill-alarm1.enabled", 0x8C4, &[0], 0, &[1]),
            ("fill-alarm1.warning", 0x8C5, &[0, 0], 10000, &[0x27, 0x10]),
            ("fill-alarm1.warning-level", 0x8C7, &[1], 0, &[0]),
            (
                "fill-alarm1.alarm",
                0x8C8,
                &[0x0B, 0xB8],
                3100,
                &[0x0C, 0x1C],
            ),
            ("fill-alarm1.alarm-level", 0x8CA, &[2], 0, &[0]),
            ("alarms.delay", 0x7CC, &[0, 0], 3600, &[0x0E, 0x10]),
            ("alarm-level0.led", 0x7B0, &[0], 1, &[1]),
            ("alarm-level0.action3", 0x7B5, &[0xFF, 0xFF], 1, &[0, 1]),
            (
                "alarm-level1.action1",
                0x7B8,
                &[0xFF, 0xFF],
                0x14,
                &[0, 0x14],
            ),
            ("alarm-level3.led", 0x7C5, &[1], 0, &[0]),
            ("timer1.days", 0x90A, &[0], 0x40, &[0x40]),
            (
                "timer1.time",
                0x90B,
                &[0, 0, 0, 0],
                49530,
                &[0, 0, 0xC1, 0x7A],
            ),
            ("timer1.action", 0x90F, &[0xFF, 0xFF], 5, &[0, 5]),
            ("timer2.days", 0x911, &[0], 2, &[2]),
            ("display.language", 0x1A, &[0], 1, &[1]),
            ("display.inverted", 0x26, &[0], 1, &[1]),
            ("display.temperature-unit", 0xC5, &[1], 2, &[2]),
            ("display.flow-unit", 0xC6, &[5], 0, &[0]),
            ("display.menu-time", 0x2C, &[0, 5], 600, &[2, 0x58]),
            ("display.page-time", 0xD3, &[0, 0x3C], 70, &[0, 0x46]),
            (
                "display.backlight",
                0x1F,
                &[0x27, 0x10],
                9900,
                &[0x26, 0xAC],
            ),
            (
                "display.backlight-standby",
                0xC9,
                &[1, 0xF4],
                600,
                &[2, 0x58],
            ),
            (
                "display.backlight-dimmed",
                0x21,
                &[0x0F, 0xA0],
                4100,
                &[0x10, 4],
            ),
            ("display.contrast", 0x1B, &[0, 0], 10000, &[0x27, 0x10]),
            (
                "display.contrast-standby",
                0x1D,
                &[0x17, 0x70],
                6100,
                &[0x17, 0xD4],
            ),
            ("display.dim", 0x25, &[0], 0, &[1]),
            ("display.dim-after", 0x23, &[0, 0xF0], 250, &[0, 0xFA]),
            ("keys.volume", 0xC8, &[2], 3, &[3]),
            ("keys.brightness", 0x27, &[0x13, 0x88], 5100, &[0x13, 0xEC]),
            ("keys.brightness-inactive", 0x29, &[1, 0xF4], 0, &[0, 0]),
            (
                "keys.brightness-standby",
                0xCD,
                &[0, 0],
                10000,
                &[0x27, 0x10],
            ),
            ("keys.disabled", 0x10, &[0], 1, &[0xFF]),
            ("keys.disabled", 0x10, &[0xFF], 0, &[1]),
            ("time.zone", 0x2E, &[0, 1], -11, &[0xFF, 0xF5]),
            ("time.summer-time", 0x30, &[3], 0, &[2]),
            ("time.24-hours", 0x30, &[3], 0, &[1]),
            ("time.day-first", 0x30, &[3], 1, &[7]),
            ("outputs.other-tools", 0xA4D, &[0xFF], 1, &[0xAA]),
            ("outputs.other-tools", 0xA4D, &[0xAA], 0, &[0xFF]),
            ("log1.interval", 0x780, &[7], 8, &[8]),
            ("log13.source", 0x7A5, &[0, 0x9C], 0xFFFF, &[0xFF, 0xFF]),
            ("log1.source", 0x781, &[0xFF, 0xFF], 0xED, &[0, 0xED]),
            ("aquabus.reduce-speed", 0xA56, &[3], 0, &[2]),
            ("aquabus.sync-time", 0xA56, &[3], 0, &[1]),
        ];
        for &(name, at, stored, value, written) in recorded {
            let base =
                if name.contains("m-power") || name.contains("-speed") || name.contains("relay") {
                    let mut base = zeros();
                    for block in [0x210, 0x316, 0x31D, 0x324, 0x32B, 0x332, 0x339] {
                        base.report[block + 2..block + 4].copy_from_slice(&[0x27, 0x10]);
                    }
                    base.report[0x20E..0x210].copy_from_slice(&[0x3A, 0x98]);
                    base
                } else {
                    settings(&[])
                };
            let mut bytes = base.as_report().to_vec();
            bytes[at..at + stored.len()].copy_from_slice(stored);
            let before = Settings::from_report(&bytes).unwrap();
            let changed = setting(name);
            let old = before.get(changed);
            let after = before.with_changes(SIX, &[(changed, value)]).unwrap();
            bytes[at..at + written.len()].copy_from_slice(written);
            assert_eq!(after.as_report(), bytes, "{name}");
            assert_eq!(before.differences(&after), [(changed, value)], "{name}");
            if stored != [0] || name != "keys.disabled" {
                assert_eq!(
                    after.with_changes(SIX, &[(changed, old)]),
                    Ok(before),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_last_of_each_kind_lies_where_the_recording_shows_it() {
        let before = settings(&[(0x2A7, &[2]), (0x8AB, &[2]), (0x8C0, &[1]), (0x8DF, &[1])]);
        for (name, at, value, bytes) in [
            ("temperature-alarm9.warning", 0x819, 4000, &[0x0F, 0xA0][..]),
            ("temperature-alarm16.warning", 0x858, 4000, &[0x0F, 0xA0]),
            ("fan-alarm8.alarm", 0x87C, 0, &[0]),
            ("flow-alarm4.type", 0x8AB, 0, &[0]),
            ("pump-alarm4.enabled", 0x8C0, 1, &[0]),
            ("fill-alarm4.enabled", 0x8DF, 1, &[0]),
            ("timer16.days", 0x973, 1, &[1]),
            ("log16.interval", 0x7AD, 1, &[1]),
            ("two-point16.source", 0x556, 0, &[0, 0]),
            ("two-point16.on", 0x558, 3500, &[0x0D, 0xAC]),
            ("preset32.power", 0x59A, 5000, &[0x13, 0x88]),
            ("target8.source", 0x60C, 0, &[0, 0]),
            ("curve4.source", 0x6E8, 0xFFFF, &[0xFF, 0xFF]),
            ("software8.offset", 0x109, 100, &[0, 0x64]),
            ("software8.timeout", 0x19D, 299, &[1, 0x2B]),
            ("virtual4.offset", 0x111, 100, &[0, 0x64]),
            ("virtual4.mode", 0x176, 1, &[1]),
            ("amplifier4.offset", 0x139, 100, &[0, 0x64]),
            ("flow2.display-maximum", 0x1A9, 1500, &[5, 0xDC]),
            ("flow3.display-maximum", 0x1AF, 1500, &[5, 0xDC]),
            ("power-measurement4.flow", 0x205, 0x88, &[0, 0x88]),
            ("power-measurement4.source1", 0x207, 0, &[0, 0]),
            ("power-measurement4.source2", 0x209, 7, &[0, 7]),
            ("fan8.control", 0x2A7, 0, &[0]),
            ("power2.maximum-power", 0x33B, 10_000, &[0x27, 0x10]),
        ] {
            let mut expected = before.as_report().to_vec();
            if name.starts_with("power2") {
                expected[0x339..0x33B].fill(0);
            }
            let start = Settings::from_report(&expected).unwrap();
            let after = start.with_changes(SIX, &[(setting(name), value)]).unwrap();
            expected[at..at + bytes.len()].copy_from_slice(bytes);
            assert_eq!(after.as_report(), expected, "{name}");
        }
    }

    #[test]
    fn no_setting_touches_the_bytes_of_another() {
        let low = zeros();
        for changed in Setting::all() {
            let mut report = low.report.clone();
            let value = i32::from(low.get(changed) == 0);
            changed.write(&mut report, value);
            let after = Settings { report };
            assert_eq!(low.differences(&after), [(changed, value)], "{changed}");
        }
    }

    #[test]
    fn only_settings_lead_back_and_an_unknown_byte_or_bit_does_not() {
        let now = zeros();
        assert!(!now.leads_back_to(&now));
        for (at, byte, back) in [
            (0x10, 1, true),
            (0x21A, 1, true),
            (0x21A, 0x81, false),
            (0x20C, 0xFF, true),
            (0x03, 1, false),
            (0xA8E, 1, false),
        ] {
            let mut before = now.clone();
            before.report[at] = byte;
            assert_eq!(now.leads_back_to(&before), back, "{at:#x}");
        }
    }

    #[test]
    fn an_undo_names_a_switch_that_only_changes_its_byte_for_off() {
        let before = zeros();
        let mut now = before.clone();
        now.report[0x10] = 1;
        assert_eq!(now.differences(&before), [(setting("keys.disabled"), 0)]);
        assert!(now.leads_back_to(&before));
    }

    #[test]
    fn a_led_output_needs_the_source_only_while_a_sensor_sets_its_colour() {
        let mut before = settings(&[(0x72C, &[0xFF, 0xFF])]);
        let follow = [(setting("led-red.source"), 0x7C)];
        let after = before.with_changes(SIX, &follow).unwrap();
        assert_eq!(before.sources_needed(&after), []);
        before.report[0x72C..0x72E].copy_from_slice(&[0, 5]);
        for (mode, needed) in [(0, vec![5]), (1, vec![]), (2, vec![]), (3, vec![])] {
            before.report[0x732] = mode;
            let after = before.with_changes(SIX, &follow).unwrap();
            assert_eq!(before.sources_needed(&after), needed);
        }
        before.report[0x314..0x316].copy_from_slice(&[0, 0x7C]);
        let after = before.with_changes(SIX, &[(setting("led1.mode"), 0)]);
        assert_eq!(before.sources_needed(&after.unwrap()), [5]);
    }

    #[test]
    fn a_virtual_sensor_that_changes_too_counts_by_what_it_reads_afterwards() {
        let before = settings(&[
            (0x15B, &[0, 3, 0, 4]),
            (0x162, &[0, 0x18]),
            (0x61C, &[0, 0x19]),
            (0x21C, &[0xFF, 0xFF]),
        ]);
        let follow = (setting("fan1.source"), 0x58);
        let needed = |changes: &[(Setting, i32)]| {
            before.sources_needed(&before.with_changes(SIX, changes).unwrap())
        };
        assert_eq!(needed(&[follow]), [0x19]);
        let one = (setting("virtual1.source1"), 0xFFFF);
        let other = (setting("virtual1.source2"), 0xFFFF);
        assert_eq!(needed(&[follow, one]), [4]);
        assert_eq!(needed(&[follow, one, other]), []);
        let following = before.with_changes(SIX, &[follow]).unwrap();
        let emptied = following.with_changes(SIX, &[one, other]).unwrap();
        assert_eq!(following.sources_needed(&emptied), []);
    }

    #[test]
    fn a_whole_curve_moves_in_one_change_and_its_points_stay_in_order() {
        let mut before = zeros();
        for point in 0..16 {
            let at = 0x620 + 2 * point;
            before.report[at..at + 2].copy_from_slice(&(2000 + 100 * point as u16).to_be_bytes());
        }
        let point = |number: i32, field: &str| setting(&format!("curve1.point{number}.{field}"));
        let mut changes: Vec<_> = (1..=16)
            .flat_map(|n| {
                [
                    (point(n, "temperature"), -2000 + 800 * n),
                    (point(n, "power"), 10_000 - 500 * n),
                ]
            })
            .collect();
        changes.push((setting("curve1.source"), 0x2F));
        changes.push((setting("curve1.startup-temperature"), -2000));
        let after = before.with_changes(SIX, &changes).unwrap();
        for &(setting, value) in &changes {
            assert_eq!(after.get(setting), value);
        }
        assert_eq!(after.as_report()[..0x61C], before.as_report()[..0x61C]);
        assert_eq!(after.as_report()[0x660..], before.as_report()[0x660..]);
        assert_eq!(
            before.with_changes(SIX, &[(point(3, "temperature"), 2301)]),
            Err(SettingsError::SettingOrder {
                low: point(3, "temperature"),
                high: point(4, "temperature"),
            })
        );
        let equal = [(point(3, "temperature"), 2300)];
        assert!(before.with_changes(SIX, &equal).is_ok());
    }

    #[test]
    fn one_wrong_value_refuses_the_whole_change() {
        let before = zeros();
        let good = (setting("target1.temperature"), 3000);
        for (name, value) in [
            ("fan1.minimum-power", 9901),
            ("fan1.maximum-power", 99),
            ("fan1.control", 3),
            ("fan1.source", 0x7F),
            ("fan1.source", 0x3F),
            ("fan1.source", -1),
            ("target1.source", 0x1A),
            ("target1.source", 0x0C),
            ("target1.temperature", 12_001),
            ("curve1.point1.power", -1),
            ("curve1.point1.temperature", 11_001),
            ("software1.timeout", 601),
            ("software1.fallback", -4001),
            ("timer1.time", 86_400),
            ("timer1.action", 0x15),
            ("log1.source", 0x8B),
            ("log1.source", 0x9E),
            ("log1.source", 0xDE),
            ("flow-alarm1.source", 0),
            ("flow-alarm1.source", 0x8B),
            ("pump-alarm1.source", 0xDF),
            ("fill-alarm1.source", 0),
            ("led1.colour1-hue", 4096),
            ("keys.disabled", 0xFF),
            ("time.zone", 13),
        ] {
            let setting = setting(name);
            let changes = [good, (setting, value)];
            let changes = if setting == good.0 {
                &changes[1..]
            } else {
                &changes
            };
            assert_eq!(
                before.with_changes(SIX, changes),
                Err(SettingsError::SettingValue { setting }),
                "{name}"
            );
        }
        assert_eq!(
            before.with_changes(SIX, &[good, good]),
            Err(SettingsError::SettingTwice { setting: good.0 })
        );
        let mut other = before;
        other.report[1..3].copy_from_slice(&1013u16.to_be_bytes());
        assert_eq!(
            other.with_changes(SIX, &[good]),
            Err(SettingsError::Structure { found: 1013 })
        );
    }

    #[test]
    fn a_lower_limit_stays_below_the_upper_one() {
        let before = settings(&[
            (0x20C, &[0; 6]),
            (0x212, &[0x13, 0x88]),
            (0x32B, &[0, 0, 0x13, 0x88]),
        ]);
        let change = |changes: &[(&str, i32)]| {
            let changes: Vec<_> = changes.iter().map(|&(n, v)| (setting(n), v)).collect();
            before.with_changes(SIX, &changes)
        };
        for (low, high) in [
            ("fan1.minimum-power", "fan1.maximum-power"),
            ("relay.off-below", "relay.on-above"),
        ] {
            let error = Err(SettingsError::SettingOrder {
                low: setting(low),
                high: setting(high),
            });
            assert_eq!(change(&[(low, 5000)]), error);
            assert_eq!(change(&[(low, 6000)]), error);
            assert!(change(&[(low, 4999)]).is_ok());
            assert!(change(&[(low, 6000), (high, 7000)]).is_ok());
        }
        assert!(change(&[("fan1.minimum-speed", 1)]).is_err());
        assert!(change(&[("fan1.boost-power", 1)]).is_ok());
        assert!(change(&[("led1.from", 4000), ("led1.to", 4000)]).is_ok());
        assert_eq!(
            change(&[("led1.to", 4000), ("led1.from", 4100)]),
            Err(SettingsError::SettingOrder {
                low: setting("led1.from"),
                high: setting("led1.to"),
            })
        );
        let odd = settings(&[(0x20C, &[1, 0, 0, 0])]);
        assert!(
            odd.with_changes(SIX, &[(setting("fan1.boost-time"), 2)])
                .is_ok()
        );
    }

    #[test]
    fn a_numbered_item_whose_bytes_were_never_recorded_is_only_read() {
        let before = settings(&[]);
        for (name, takes) in [
            ("flow1.pulses-per-litre", true),
            ("flow2.pulses-per-litre", true),
            ("flow3.pulses-per-litre", true),
            ("flow4.pulses-per-litre", false),
            ("flow14.pulses-per-litre", false),
        ] {
            let setting = setting(name);
            let after = before.with_changes(SIX, &[(setting, 500)]);
            assert_eq!(setting.on_model(SIX), takes, "{name}");
            assert_eq!(after.is_ok(), takes, "{name}");
        }
    }

    #[test]
    fn the_unknown_bit_beside_the_days_of_a_timer_stays() {
        let before = settings(&[(0x90A, &[0x81])]);
        let days = setting("timer1.days");
        assert_eq!(before.get(days), 1);
        let after = before.with_changes(SIX, &[(days, 2)]).unwrap();
        assert_eq!(after.as_report()[0x90A], 0x82);
        assert_eq!(after.with_changes(SIX, &[(days, 1)]), Ok(before));
        assert!(!days.accepts(SIX, 0x80));
    }

    #[test]
    fn a_virtual_sensor_never_reads_itself() {
        let before = settings(&[]);
        let list = |changes: &[(&str, i32)]| {
            let changes: Vec<_> = changes.iter().map(|&(n, v)| (setting(n), v)).collect();
            before.with_changes(SIX, &changes)
        };
        let refused = |name: &str| {
            Err(SettingsError::SettingValue {
                setting: setting(name),
            })
        };
        assert_eq!(
            list(&[("virtual1.source3", 0x18)]),
            refused("virtual1.source3")
        );
        assert!(list(&[("virtual1.source1", 0x19)]).is_ok());
        assert_eq!(
            list(&[("virtual1.source1", 0x19), ("virtual2.source2", 0x18)]),
            refused("virtual1.source1")
        );
        assert!(list(&[("virtual3.source1", 0x18), ("virtual4.source1", 0x18)]).is_ok());
    }

    #[test]
    fn an_aquaero_5_takes_only_what_is_proven_there() {
        let five = Model::Aquaero5;
        let before = zeros();
        let timeout = [(setting("software1.timeout"), 60)];
        assert_eq!(
            before.with_changes(five, &timeout),
            Err(SettingsError::SoftwareState)
        );
        assert!(settings(&[]).with_changes(five, &timeout).is_ok());
        for (name, value) in [
            ("fan1.boost-power", 5000),
            ("fan1.fuse", 1),
            ("fan1.start-boost", 1),
            ("fan1.fuse-current", 500),
            ("software1.enabled", 1),
            ("virtual1.mode", 1),
            ("led1.mode", 1),
            ("led-red.switched", 1),
            ("relay.source", 0x48),
            ("alarms.delay", 5),
            ("timer1.days", 1),
            ("power-measurement1.flow", 0x88),
            ("log1.source", 0x96),
            ("display.language", 1),
            ("outputs.other-tools", 1),
        ] {
            let setting = setting(name);
            assert_eq!(
                before.with_changes(five, &[(setting, value)]),
                Err(SettingsError::SettingModel {
                    setting,
                    model: five
                })
            );
        }
        for (name, value, accepted) in [
            ("fan4.control", 2, true),
            ("fan3.control", 2, false),
            ("fan3.control", 1, true),
            ("fan5.control", 1, false),
            ("fan1.source", 0x7B, true),
            ("fan1.source", 0x7C, false),
            ("fan1.source", 0xFFFF, true),
            ("target1.source", 0x19, true),
            ("target1.source", 0x2C, false),
            ("software1.timeout", 3600, true),
            ("software1.timeout", 29, false),
            ("software1.fallback", -1, false),
            ("temperature1.offset", 1000, true),
        ] {
            assert_eq!(setting(name).accepts(five, value), accepted, "{name}");
        }
    }
}
