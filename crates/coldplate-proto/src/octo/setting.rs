use std::fmt;
use std::str::FromStr;

use coldplate_i18n::trf;

use super::index::{CurvePoint, Fan, LedController, SoftwareSensor, TemperatureSensor};
use super::rgbpx::{self, Effect, FieldLayout, LedField, SOURCE_NONE as LED_SOURCE_NONE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    FlowPulsesPerLitre,
    FlowCorrection,
    TemperatureOffset(TemperatureSensor),

    HoldMinimumPower(Fan),
    StartBoost(Fan),
    MinimumPower(Fan),
    MaximumPower(Fan),
    FallbackPower(Fan),
    ChartMaximumSpeed(Fan),

    Mode(Fan),
    PowerPreset(Fan),
    Source(Fan),
    TargetTemperature(Fan),
    FactorP(Fan),
    FactorI(Fan),
    FactorD(Fan),
    ResetTime(Fan),
    Hysteresis(Fan),
    StartupTemperature(Fan),
    CurveTemperature(Fan, CurvePoint),
    CurvePower(Fan, CurvePoint),

    LedBrightness,
    LedStripsEnabled,
    Led(LedController, LedField),

    SignalOutput,
    FanSpeedAlarm(Fan),
    TemperatureAlarm(TemperatureSensor),
    FlowAlarm,
    TemperatureAlarmLimit(TemperatureSensor),
    FlowAlarmLimit,
    ActiveProfile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    U8(usize),
    U16(usize),
    I16(usize),
    Bit8 {
        offset: usize,
        mask: u8,
    },
    Bit16 {
        offset: usize,
        mask: u16,
        inverted: bool,
    },
}

impl Layout {
    pub(crate) fn span(self) -> (usize, usize) {
        match self {
            Self::U8(offset) | Self::Bit8 { offset, .. } => (offset, 1),
            Self::U16(offset) | Self::I16(offset) | Self::Bit16 { offset, .. } => (offset, 2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Number {
        decimals: u32,
        unit: &'static str,
        min: i32,
        max: i32,
    },
    Switch,
    Mode,
    Source,
    SignalOutput,
    Brightness,
    LedEffect,
    LedSource,
}

const FAN_SETUP: usize = 0x12;
const FAN_SETUP_LEN: usize = 9;
const CHANNEL: usize = 0x5B;
const CHANNEL_LEN: usize = 0x55;

const SOURCE_NONE: i32 = 0xFFFF;
const SOURCE_FLOW: usize = 4;
const SOURCE_FIRST_SOFTWARE_SENSOR: usize = 5;

const MODE_NAMES: [&str; 3] = ["power-preset", "target-temperature", "curve"];
const MODE_FIRST_FOLLOW: usize = 3;
const SIGNAL_OUTPUT_NAMES: [&str; 4] = [
    "speed-signal",
    "power-switch",
    "on-during-alarm",
    "off-during-alarm",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FanMode {
    PowerPreset,
    TargetTemperature,
    Curve,
    Follows(Fan),
    Unknown(u8),
}

impl FanMode {
    pub fn leader(self) -> Option<Fan> {
        match self {
            Self::Follows(leader) => Some(leader),
            _ => None,
        }
    }

    pub fn controls_itself(self) -> bool {
        matches!(
            self,
            Self::PowerPreset | Self::TargetTemperature | Self::Curve
        )
    }
}

impl From<u8> for FanMode {
    fn from(raw: u8) -> Self {
        match raw {
            0 => Self::PowerPreset,
            1 => Self::TargetTemperature,
            2 => Self::Curve,
            _ => Fan::new(usize::from(raw) - MODE_FIRST_FOLLOW)
                .map_or(Self::Unknown(raw), Self::Follows),
        }
    }
}

impl TryFrom<i32> for FanMode {
    type Error = std::num::TryFromIntError;

    fn try_from(raw: i32) -> Result<Self, Self::Error> {
        u8::try_from(raw).map(Self::from)
    }
}

impl From<FanMode> for u8 {
    fn from(mode: FanMode) -> Self {
        match mode {
            FanMode::PowerPreset => 0,
            FanMode::TargetTemperature => 1,
            FanMode::Curve => 2,
            FanMode::Follows(leader) => (MODE_FIRST_FOLLOW + leader.index()) as u8,
            FanMode::Unknown(raw) => raw,
        }
    }
}

impl From<FanMode> for i32 {
    fn from(mode: FanMode) -> Self {
        Self::from(u8::from(mode))
    }
}

fn setup(fan: Fan) -> usize {
    FAN_SETUP + FAN_SETUP_LEN * fan.index()
}

fn channel(fan: Fan) -> usize {
    CHANNEL + CHANNEL_LEN * fan.index()
}

impl Setting {
    pub(crate) fn layout(self) -> Layout {
        match self {
            Self::FlowPulsesPerLitre => Layout::U16(0x06),
            Self::FlowCorrection => Layout::I16(0x08),
            Self::TemperatureOffset(sensor) => Layout::I16(0x0A + 2 * sensor.index()),

            Self::HoldMinimumPower(fan) => Layout::Bit8 {
                offset: setup(fan),
                mask: 0x01,
            },
            Self::StartBoost(fan) => Layout::Bit8 {
                offset: setup(fan),
                mask: 0x02,
            },
            Self::MinimumPower(fan) => Layout::U16(setup(fan) + 1),
            Self::MaximumPower(fan) => Layout::U16(setup(fan) + 3),
            Self::FallbackPower(fan) => Layout::U16(setup(fan) + 5),
            Self::ChartMaximumSpeed(fan) => Layout::U16(setup(fan) + 7),

            Self::Mode(fan) => Layout::U8(channel(fan) - 1),
            Self::PowerPreset(fan) => Layout::U16(channel(fan)),
            Self::Source(fan) => Layout::U16(channel(fan) + 0x02),
            Self::TargetTemperature(fan) => Layout::I16(channel(fan) + 0x04),
            Self::FactorP(fan) => Layout::U16(channel(fan) + 0x06),
            Self::FactorI(fan) => Layout::U16(channel(fan) + 0x08),
            Self::FactorD(fan) => Layout::U16(channel(fan) + 0x0A),
            Self::ResetTime(fan) => Layout::U16(channel(fan) + 0x0C),
            Self::Hysteresis(fan) => Layout::U16(channel(fan) + 0x0E),
            Self::StartupTemperature(fan) => Layout::I16(channel(fan) + 0x12),
            Self::CurveTemperature(fan, point) => {
                Layout::I16(channel(fan) + 0x14 + 2 * point.index())
            }
            Self::CurvePower(fan, point) => Layout::U16(channel(fan) + 0x34 + 2 * point.index()),

            Self::LedBrightness => Layout::U8(0x304),
            Self::LedStripsEnabled => Layout::Bit16 {
                offset: 0x305,
                mask: 0x0002,
                inverted: true,
            },
            Self::Led(controller, field) => match rgbpx::field_offset(controller, field) {
                FieldLayout::U8(offset) => Layout::U8(offset),
                FieldLayout::U16(offset) => Layout::U16(offset),
                FieldLayout::I16(offset) => Layout::I16(offset),
            },

            Self::SignalOutput => Layout::U8(0x64F),
            Self::FanSpeedAlarm(fan) => Layout::Bit16 {
                offset: 0x650,
                mask: 1 << fan.index(),
                inverted: false,
            },
            Self::TemperatureAlarm(sensor) => Layout::Bit16 {
                offset: 0x650,
                mask: 1 << (8 + sensor.index()),
                inverted: false,
            },
            Self::FlowAlarm => Layout::Bit16 {
                offset: 0x650,
                mask: 1 << 12,
                inverted: false,
            },
            Self::TemperatureAlarmLimit(sensor) => Layout::I16(0x652 + 2 * sensor.index()),
            Self::FlowAlarmLimit => Layout::U16(0x65A),
            Self::ActiveProfile => Layout::U8(0x65C),
        }
    }

    pub fn kind(self) -> Kind {
        const PERCENT: Kind = Kind::Number {
            decimals: 2,
            unit: "%",
            min: 0,
            max: 10_000,
        };
        const TEMPERATURE: Kind = Kind::Number {
            decimals: 2,
            unit: "°C",
            min: i16::MIN as i32,
            max: i16::MAX as i32,
        };
        const fn unsigned(decimals: u32, unit: &'static str) -> Kind {
            Kind::Number {
                decimals,
                unit,
                min: 0,
                max: u16::MAX as i32,
            }
        }

        match self {
            Self::FlowPulsesPerLitre => Kind::Number {
                decimals: 0,
                unit: "pulses/l",
                min: 10,
                max: 1000,
            },
            Self::FlowCorrection => Kind::Number {
                decimals: 2,
                unit: "%",
                min: i16::MIN as i32,
                max: i16::MAX as i32,
            },
            Self::TemperatureOffset(_) => Kind::Number {
                decimals: 2,
                unit: "°C",
                min: -1_500,
                max: 1_500,
            },
            Self::TargetTemperature(_)
            | Self::StartupTemperature(_)
            | Self::CurveTemperature(..)
            | Self::TemperatureAlarmLimit(_) => TEMPERATURE,

            Self::HoldMinimumPower(_)
            | Self::StartBoost(_)
            | Self::LedStripsEnabled
            | Self::FanSpeedAlarm(_)
            | Self::TemperatureAlarm(_)
            | Self::FlowAlarm => Kind::Switch,

            Self::MinimumPower(_)
            | Self::MaximumPower(_)
            | Self::FallbackPower(_)
            | Self::PowerPreset(_)
            | Self::CurvePower(..) => PERCENT,

            Self::ChartMaximumSpeed(_) => unsigned(0, "rpm"),
            Self::Mode(_) => Kind::Mode,
            Self::Source(_) => Kind::Source,
            Self::FactorP(_) | Self::FactorI(_) | Self::FactorD(_) => unsigned(0, ""),
            Self::ResetTime(_) => unsigned(1, "s"),
            Self::Hysteresis(_) => unsigned(2, "K"),
            Self::LedBrightness => Kind::Brightness,
            Self::Led(_, LedField::Effect) => Kind::LedEffect,
            Self::Led(_, LedField::Source) => Kind::LedSource,
            Self::Led(_, field) => {
                let (min, max) = field.range();
                Kind::Number {
                    decimals: 0,
                    unit: "",
                    min,
                    max,
                }
            }
            Self::SignalOutput => Kind::SignalOutput,
            Self::FlowAlarmLimit => unsigned(1, "l/h"),
            Self::ActiveProfile => Kind::Number {
                decimals: 0,
                unit: "",
                min: 1,
                max: 4,
            },
        }
    }

    pub fn unit(self) -> &'static str {
        match self.kind() {
            Kind::Number { unit, .. } => unit,
            Kind::Brightness => "%",
            Kind::Switch
            | Kind::Mode
            | Kind::Source
            | Kind::SignalOutput
            | Kind::LedEffect
            | Kind::LedSource => "",
        }
    }

    pub fn accepts(self, raw: i32) -> bool {
        match self.kind() {
            Kind::Number { min, max, .. } => (min..=max).contains(&raw),
            Kind::Switch => raw == 0 || raw == 1,
            Kind::Mode => (0..=10).contains(&raw),
            Kind::Source => (0..=20).contains(&raw) || raw == SOURCE_NONE,
            Kind::SignalOutput => (0..=3).contains(&raw),
            Kind::Brightness => (0..=255).contains(&raw),
            Kind::LedEffect | Kind::LedSource => match self {
                Self::Led(_, field) => field.accepts(raw),
                _ => false,
            },
        }
    }

    pub fn format(self, raw: i32) -> String {
        match self.kind() {
            Kind::Number { decimals, .. } => format_decimal(raw, decimals),
            Kind::Switch => if raw != 0 { "on" } else { "off" }.to_string(),
            Kind::Mode => match usize::try_from(raw) {
                Ok(mode) if mode < MODE_FIRST_FOLLOW => MODE_NAMES[mode].to_string(),
                Ok(mode) if mode < MODE_FIRST_FOLLOW + Fan::COUNT => {
                    format!("fan{}", mode - MODE_FIRST_FOLLOW + 1)
                }
                _ => raw.to_string(),
            },
            Kind::Source => match usize::try_from(raw) {
                _ if raw == SOURCE_NONE => "none".to_string(),
                Ok(source) if source < TemperatureSensor::COUNT => format!("sensor{}", source + 1),
                Ok(SOURCE_FLOW) => "flow".to_string(),
                Ok(source)
                    if (SOURCE_FIRST_SOFTWARE_SENSOR
                        ..SOURCE_FIRST_SOFTWARE_SENSOR + SoftwareSensor::COUNT)
                        .contains(&source) =>
                {
                    format!("soft{}", source - SOURCE_FIRST_SOFTWARE_SENSOR + 1)
                }
                _ => raw.to_string(),
            },
            Kind::SignalOutput => usize::try_from(raw)
                .ok()
                .and_then(|mode| SIGNAL_OUTPUT_NAMES.get(mode))
                .map_or_else(|| raw.to_string(), |name| name.to_string()),
            Kind::Brightness => ((raw * 100 + 127) / 255).to_string(),
            Kind::LedEffect => u8::try_from(raw)
                .ok()
                .and_then(Effect::from_code)
                .map_or_else(
                    || {
                        if raw == 0 {
                            "none".to_string()
                        } else {
                            raw.to_string()
                        }
                    },
                    |effect| effect.key().to_string(),
                ),
            Kind::LedSource => led_source_name(raw),
        }
    }

    pub fn parse(self, text: &str) -> Result<i32, ParseValueError> {
        let text = text.trim();
        let raw = match self.kind() {
            Kind::Number { decimals, .. } => parse_decimal(text, decimals)?,
            Kind::Switch => match text {
                "on" | "1" | "true" | "yes" => 1,
                "off" | "0" | "false" | "no" => 0,
                _ => return Err(ParseValueError::NotASwitch),
            },
            Kind::Mode => {
                if let Some(mode) = MODE_NAMES.iter().position(|&name| name == text) {
                    mode as i32
                } else if let Some(fan) = numbered(text, "fan").and_then(Fan::from_number) {
                    (MODE_FIRST_FOLLOW + fan.index()) as i32
                } else {
                    return Err(ParseValueError::UnknownName);
                }
            }
            Kind::Source => {
                if text == "none" {
                    SOURCE_NONE
                } else if text == "flow" {
                    SOURCE_FLOW as i32
                } else if let Some(sensor) =
                    numbered(text, "sensor").and_then(TemperatureSensor::from_number)
                {
                    sensor.index() as i32
                } else if let Some(sensor) =
                    numbered(text, "soft").and_then(SoftwareSensor::from_number)
                {
                    (SOURCE_FIRST_SOFTWARE_SENSOR + sensor.index()) as i32
                } else {
                    return Err(ParseValueError::UnknownName);
                }
            }
            Kind::SignalOutput => SIGNAL_OUTPUT_NAMES
                .iter()
                .position(|&name| name == text)
                .ok_or(ParseValueError::UnknownName)? as i32,
            Kind::Brightness => {
                let percent = parse_decimal(text, 0)?;
                if !(0..=100).contains(&percent) {
                    return Err(ParseValueError::OutOfRange);
                }
                super::brightness_byte(f64::from(percent))
            }
            Kind::LedEffect => match text {
                "none" => 0,
                _ => i32::from(
                    Effect::from_key(text)
                        .ok_or(ParseValueError::UnknownName)?
                        .code(),
                ),
            },
            Kind::LedSource => (0..=LED_SOURCE_LAST)
                .chain([LED_SOURCE_NONE])
                .find(|&raw| led_source_name(raw) == text)
                .ok_or(ParseValueError::UnknownName)?,
        };
        if self.accepts(raw) {
            Ok(raw)
        } else {
            Err(ParseValueError::OutOfRange)
        }
    }

    pub fn all() -> Vec<Self> {
        let mut all = vec![Self::FlowPulsesPerLitre, Self::FlowCorrection];
        all.extend(TemperatureSensor::all().map(Self::TemperatureOffset));
        for fan in Fan::all() {
            all.extend([
                Self::HoldMinimumPower(fan),
                Self::StartBoost(fan),
                Self::MinimumPower(fan),
                Self::MaximumPower(fan),
                Self::FallbackPower(fan),
                Self::ChartMaximumSpeed(fan),
            ]);
        }
        for fan in Fan::all() {
            all.extend([
                Self::Mode(fan),
                Self::PowerPreset(fan),
                Self::Source(fan),
                Self::TargetTemperature(fan),
                Self::FactorP(fan),
                Self::FactorI(fan),
                Self::FactorD(fan),
                Self::ResetTime(fan),
                Self::Hysteresis(fan),
                Self::StartupTemperature(fan),
            ]);
            all.extend(CurvePoint::all().map(|point| Self::CurveTemperature(fan, point)));
            all.extend(CurvePoint::all().map(|point| Self::CurvePower(fan, point)));
        }
        all.extend([Self::LedBrightness, Self::LedStripsEnabled]);
        for controller in LedController::all() {
            all.extend(
                LedField::all()
                    .into_iter()
                    .map(|field| Self::Led(controller, field)),
            );
        }
        all.push(Self::SignalOutput);
        all.extend(Fan::all().map(Self::FanSpeedAlarm));
        all.extend(TemperatureSensor::all().map(Self::TemperatureAlarm));
        all.extend(TemperatureSensor::all().map(Self::TemperatureAlarmLimit));
        all.extend([Self::FlowAlarm, Self::FlowAlarmLimit, Self::ActiveProfile]);
        all
    }
}

pub(crate) fn format_decimal(raw: i32, decimals: u32) -> String {
    if decimals == 0 {
        return raw.to_string();
    }
    let scale = 10_i32.pow(decimals);
    let sign = if raw < 0 { "-" } else { "" };
    let magnitude = raw.unsigned_abs();
    let scale = scale.unsigned_abs();
    format!(
        "{sign}{}.{:0width$}",
        magnitude / scale,
        magnitude % scale,
        width = decimals as usize
    )
}

pub(crate) fn parse_decimal(text: &str, decimals: u32) -> Result<i32, ParseValueError> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !all_digits(whole) || !all_digits(fraction) {
        return Err(ParseValueError::NotANumber);
    }
    if fraction.len() > decimals as usize {
        return Err(ParseValueError::TooPrecise { decimals });
    }

    let mut value: i64 = 0;
    let padded = fraction
        .bytes()
        .chain(std::iter::repeat(b'0'))
        .take(decimals as usize);
    for digit in whole.bytes().chain(padded) {
        value = value * 10 + i64::from(digit - b'0');
        if value > i64::from(i32::MAX) {
            return Err(ParseValueError::OutOfRange);
        }
    }
    let value = value as i32;
    Ok(if negative { -value } else { value })
}

const LED_SOURCE_LAST: i32 = rgbpx::SOURCE_SOUND;

pub fn led_source_name(raw: i32) -> String {
    const FIRST_FAN: i32 = 21;
    match raw {
        LED_SOURCE_NONE => "none".to_string(),
        0..=3 => format!("sensor{}", raw + 1),
        4 => "flow".to_string(),
        5..=20 => format!("soft{}", raw - 4),
        FIRST_FAN..=36 => {
            let fan = (raw - FIRST_FAN) / 2 + 1;
            if (raw - FIRST_FAN) % 2 == 0 {
                format!("fan{fan}-speed")
            } else {
                format!("fan{fan}-power")
            }
        }
        rgbpx::SOURCE_SOUND => "sound".to_string(),
        _ => raw.to_string(),
    }
}

pub(crate) fn numbered(text: &str, prefix: &str) -> Option<usize> {
    let digits = text.strip_prefix(prefix)?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseValueError {
    NotANumber,
    TooPrecise { decimals: u32 },
    NotASwitch,
    UnknownName,
    OutOfRange,
}

impl fmt::Display for ParseValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotANumber => f.write_str("not a number"),
            Self::TooPrecise { decimals: 0 } => f.write_str("must be a whole number"),
            Self::TooPrecise { decimals } => {
                write!(f, "the device stores at most {decimals} decimal places")
            }
            Self::NotASwitch => f.write_str("expected on or off"),
            Self::UnknownName => f.write_str("not one of the names this setting accepts"),
            Self::OutOfRange => f.write_str("outside the range this setting accepts"),
        }
    }
}

impl std::error::Error for ParseValueError {}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fan = |f: &mut fmt::Formatter<'_>, fan: Fan, field: &str| {
            write!(f, "fan{}.{field}", fan.number())
        };
        match *self {
            Self::FlowPulsesPerLitre => f.write_str("flow.pulses-per-litre"),
            Self::FlowCorrection => f.write_str("flow.correction"),
            Self::TemperatureOffset(sensor) => write!(f, "sensor{}.offset", sensor.number()),
            Self::HoldMinimumPower(x) => fan(f, x, "hold-minimum-power"),
            Self::StartBoost(x) => fan(f, x, "start-boost"),
            Self::MinimumPower(x) => fan(f, x, "minimum-power"),
            Self::MaximumPower(x) => fan(f, x, "maximum-power"),
            Self::FallbackPower(x) => fan(f, x, "fallback-power"),
            Self::ChartMaximumSpeed(x) => fan(f, x, "chart-maximum-speed"),
            Self::Mode(x) => fan(f, x, "mode"),
            Self::PowerPreset(x) => fan(f, x, "power"),
            Self::Source(x) => fan(f, x, "source"),
            Self::TargetTemperature(x) => fan(f, x, "target-temperature"),
            Self::FactorP(x) => fan(f, x, "factor-p"),
            Self::FactorI(x) => fan(f, x, "factor-i"),
            Self::FactorD(x) => fan(f, x, "factor-d"),
            Self::ResetTime(x) => fan(f, x, "reset-time"),
            Self::Hysteresis(x) => fan(f, x, "hysteresis"),
            Self::StartupTemperature(x) => fan(f, x, "startup-temperature"),
            Self::CurveTemperature(x, point) => {
                write!(f, "fan{}.curve{}.temperature", x.number(), point.number())
            }
            Self::CurvePower(x, point) => {
                write!(f, "fan{}.curve{}.power", x.number(), point.number())
            }
            Self::LedBrightness => f.write_str("rgbpx.brightness"),
            Self::LedStripsEnabled => f.write_str("rgbpx.strips"),
            Self::Led(controller, field) => rgbpx::write_led_setting(f, controller, field),
            Self::SignalOutput => f.write_str("alarm.signal-output"),
            Self::FanSpeedAlarm(x) => write!(f, "alarm.fan{}", x.number()),
            Self::TemperatureAlarm(sensor) => write!(f, "alarm.sensor{}", sensor.number()),
            Self::TemperatureAlarmLimit(sensor) => {
                write!(f, "alarm.sensor{}.limit", sensor.number())
            }
            Self::FlowAlarm => f.write_str("alarm.flow"),
            Self::FlowAlarmLimit => f.write_str("alarm.flow.limit"),
            Self::ActiveProfile => f.write_str("profile"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseSettingError(String);

impl fmt::Display for ParseSettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // i18n: {0} is what was asked for, in quotes
        f.write_str(&trf(
            "there is no setting called {0}",
            &[&format!("{:?}", self.0)],
        ))
    }
}

impl std::error::Error for ParseSettingError {}

impl FromStr for Setting {
    type Err = ParseSettingError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = text.split('.').collect();
        let fan = |part: &str| numbered(part, "fan").and_then(Fan::from_number);
        let sensor = |part: &str| numbered(part, "sensor").and_then(TemperatureSensor::from_number);
        let point = |part: &str| numbered(part, "curve").and_then(CurvePoint::from_number);

        let setting = match parts.as_slice() {
            ["flow", "pulses-per-litre"] => Some(Self::FlowPulsesPerLitre),
            ["flow", "correction"] => Some(Self::FlowCorrection),
            ["rgbpx", "brightness"] => Some(Self::LedBrightness),
            ["rgbpx", "strips"] => Some(Self::LedStripsEnabled),
            ["rgbpx", controller, field @ ..] => numbered(controller, "led")
                .and_then(LedController::from_number)
                .zip(LedField::parse(field))
                .map(|(controller, field)| Self::Led(controller, field)),
            ["profile"] => Some(Self::ActiveProfile),
            ["alarm", "signal-output"] => Some(Self::SignalOutput),
            ["alarm", "flow"] => Some(Self::FlowAlarm),
            ["alarm", "flow", "limit"] => Some(Self::FlowAlarmLimit),
            ["alarm", part] => fan(part)
                .map(Self::FanSpeedAlarm)
                .or_else(|| sensor(part).map(Self::TemperatureAlarm)),
            ["alarm", part, "limit"] => sensor(part).map(Self::TemperatureAlarmLimit),
            [part, "offset"] => sensor(part).map(Self::TemperatureOffset),
            [part, curve, field] => match (fan(part), point(curve), *field) {
                (Some(fan), Some(point), "temperature") => Some(Self::CurveTemperature(fan, point)),
                (Some(fan), Some(point), "power") => Some(Self::CurvePower(fan, point)),
                _ => None,
            },
            [part, field] => fan(part).and_then(|fan| {
                Some(match *field {
                    "hold-minimum-power" => Self::HoldMinimumPower(fan),
                    "start-boost" => Self::StartBoost(fan),
                    "minimum-power" => Self::MinimumPower(fan),
                    "maximum-power" => Self::MaximumPower(fan),
                    "fallback-power" => Self::FallbackPower(fan),
                    "chart-maximum-speed" => Self::ChartMaximumSpeed(fan),
                    "mode" => Self::Mode(fan),
                    "power" => Self::PowerPreset(fan),
                    "source" => Self::Source(fan),
                    "target-temperature" => Self::TargetTemperature(fan),
                    "factor-p" => Self::FactorP(fan),
                    "factor-i" => Self::FactorI(fan),
                    "factor-d" => Self::FactorD(fan),
                    "reset-time" => Self::ResetTime(fan),
                    "hysteresis" => Self::Hysteresis(fan),
                    "startup-temperature" => Self::StartupTemperature(fan),
                    _ => return None,
                })
            }),
            _ => None,
        };
        setting.ok_or_else(|| ParseSettingError(text.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ranges_of_the_device_pages_fit_their_fields() {
        let fan = Fan::new(7).unwrap();
        let sensor = TemperatureSensor::new(1).unwrap();
        let point = CurvePoint::new(15).unwrap();
        for (setting, low, high) in [
            (Setting::PowerPreset(fan), 0, 10_000),
            (Setting::TargetTemperature(fan), -4000, 12_000),
            (Setting::FactorP(fan), 0, 30_000),
            (Setting::FactorI(fan), 0, 30_000),
            (Setting::FactorD(fan), 0, 30_000),
            (Setting::ResetTime(fan), 1, 600),
            (Setting::Hysteresis(fan), 0, 1000),
            (Setting::StartupTemperature(fan), -2000, 11_000),
            (Setting::CurveTemperature(fan, point), -2000, 11_075),
            (Setting::CurvePower(fan, point), 0, 10_000),
            (Setting::MinimumPower(fan), 0, 10_000),
            (Setting::MaximumPower(fan), 0, 10_000),
            (Setting::FallbackPower(fan), 0, 10_000),
            (Setting::ChartMaximumSpeed(fan), 100, 20_000),
            (Setting::TemperatureAlarmLimit(sensor), -2000, 10_000),
            (Setting::FlowAlarmLimit, 0, 3000),
        ] {
            for raw in [low, high] {
                assert!(setting.accepts(raw), "{setting} {raw}");
                assert_eq!(setting.parse(&setting.format(raw)), Ok(raw), "{setting}");
            }
            if low < 0 {
                assert!(
                    matches!(setting.layout(), Layout::I16(_)),
                    "{setting} is written signed"
                );
            }
        }
    }
}
