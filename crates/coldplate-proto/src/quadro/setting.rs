// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

use std::fmt;
use std::str::FromStr;

use super::{
    CurvePoint, Fan, LedController, LedField, ParseValueError, SoftwareSensor, TemperatureSensor,
};
use crate::octo::{format_decimal, numbered, parse_decimal};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    U8(usize),
    U16(usize),
    I16(usize),
    Bit8 { offset: usize, mask: u8 },
}

impl Layout {
    pub(crate) fn span(self) -> (usize, usize) {
        match self {
            Self::U8(offset) | Self::Bit8 { offset, .. } => (offset, 1),
            Self::U16(offset) | Self::I16(offset) => (offset, 2),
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
}

const FAN_SETUP: usize = 0x12;
const FAN_SETUP_LEN: usize = 9;
const HOLD_MINIMUM_POWER: u8 = 0x01;
const START_BOOST: u8 = 0x02;
pub(super) const KNOWN_SETUP_BITS: u8 = HOLD_MINIMUM_POWER | START_BOOST;
const CHANNEL: usize = 0x37;
const CHANNEL_LEN: usize = 0x55;

const SOURCE_FLOW: i32 = 4;
const SOURCE_FIRST_SOFTWARE_SENSOR: usize = 5;
const SOURCE_NONE: i32 = 0xFFFF;

const MODE_NAMES: [&str; 3] = ["power-preset", "target-temperature", "curve"];
const MODE_FIRST_FOLLOW: usize = 3;

pub(super) fn setup(fan: Fan) -> usize {
    FAN_SETUP + FAN_SETUP_LEN * fan.index()
}

fn channel(fan: Fan) -> usize {
    CHANNEL + CHANNEL_LEN * fan.index()
}

impl Setting {
    pub fn is_lighting(self) -> bool {
        matches!(
            self,
            Self::Led(..) | Self::LedBrightness | Self::LedStripsEnabled
        )
    }

    pub(crate) fn layout(self) -> Layout {
        match self {
            Self::FlowPulsesPerLitre => Layout::U16(0x06),
            Self::FlowCorrection => Layout::I16(0x08),
            Self::TemperatureOffset(sensor) => Layout::I16(0x0A + 2 * sensor.index()),

            Self::HoldMinimumPower(fan) => Layout::Bit8 {
                offset: setup(fan),
                mask: HOLD_MINIMUM_POWER,
            },
            Self::StartBoost(fan) => Layout::Bit8 {
                offset: setup(fan),
                mask: START_BOOST,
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
            Self::LedBrightness => Layout::U8(0x18a),
            Self::LedStripsEnabled => Layout::Bit8 {
                offset: 0x18c,
                mask: 2,
            },
            Self::Led(led, field) => field.layout(led),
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
            min: -5_000,
            max: 15_000,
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
                max: 1_000,
            },
            Self::FlowCorrection => Kind::Number {
                decimals: 2,
                unit: "%",
                min: -1_000,
                max: 1_000,
            },
            Self::TemperatureOffset(_) => Kind::Number {
                decimals: 2,
                unit: "°C",
                min: -1_500,
                max: 1_500,
            },
            Self::TargetTemperature(_)
            | Self::StartupTemperature(_)
            | Self::CurveTemperature(..) => TEMPERATURE,
            Self::HoldMinimumPower(_) | Self::StartBoost(_) => Kind::Switch,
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
            Self::LedBrightness => Kind::Number {
                decimals: 0,
                unit: "",
                min: 0,
                max: 255,
            },
            Self::LedStripsEnabled => Kind::Switch,
            Self::Led(_, field) => field.kind(),
        }
    }

    pub fn unit(self) -> &'static str {
        match self.kind() {
            Kind::Number { unit, .. } => unit,
            Kind::Switch | Kind::Mode | Kind::Source => "",
        }
    }

    pub fn accepts(self, raw: i32) -> bool {
        match self.kind() {
            Kind::Number { min, max, .. } => (min..=max).contains(&raw),
            Kind::Switch => raw == 0 || raw == 1,
            Kind::Mode => match self {
                Self::Mode(fan) => {
                    let follows_itself = raw == (MODE_FIRST_FOLLOW + fan.index()) as i32;
                    (0..(MODE_FIRST_FOLLOW + Fan::COUNT) as i32).contains(&raw) && !follows_itself
                }
                _ => false,
            },
            Kind::Source if matches!(self, Self::Led(..)) => (0..=3).contains(&raw),
            Kind::Source => (0..=20).contains(&raw) || raw == SOURCE_NONE,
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
                _ if raw == SOURCE_FLOW => "flow".to_string(),
                Ok(source) if source < TemperatureSensor::COUNT => format!("sensor{}", source + 1),
                Ok(source)
                    if (SOURCE_FIRST_SOFTWARE_SENSOR
                        ..SOURCE_FIRST_SOFTWARE_SENSOR + SoftwareSensor::COUNT)
                        .contains(&source) =>
                {
                    format!("soft{}", source - SOURCE_FIRST_SOFTWARE_SENSOR + 1)
                }
                _ => raw.to_string(),
            },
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
                    SOURCE_FLOW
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
        for led in LedController::all() {
            all.extend(LedField::fields().map(|field| Self::Led(led, field)));
        }
        all
    }
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fan = |f: &mut fmt::Formatter<'_>, fan: Fan, field: &str| {
            write!(f, "fan{}.{field}", fan.number())
        };
        match *self {
            Self::FlowPulsesPerLitre => f.write_str("flow.pulses-per-litre"),
            Self::LedBrightness => f.write_str("rgbpx.brightness"),
            Self::LedStripsEnabled => f.write_str("rgbpx.strips"),
            Self::Led(led, field) => write!(f, "rgbpx.led{}.{field}", led.number()),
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseSettingError(String);

impl fmt::Display for ParseSettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the QUADRO has no setting called {:?}", self.0)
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
            ["rgbpx", "brightness"] => Some(Self::LedBrightness),
            ["rgbpx", "strips"] => Some(Self::LedStripsEnabled),
            ["rgbpx", led, rest @ ..] => numbered(led, "led")
                .and_then(LedController::from_number)
                .and_then(|led| LedField::parse(rest).map(|field| Self::Led(led, field))),
            ["flow", "pulses-per-litre"] => Some(Self::FlowPulsesPerLitre),
            ["flow", "correction"] => Some(Self::FlowCorrection),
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
