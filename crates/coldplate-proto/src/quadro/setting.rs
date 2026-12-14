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

include!("../generated/quadro.rs");

const SOURCE_FLOW: i32 = 4;
const SOURCE_FIRST_SOFTWARE_SENSOR: usize = 5;
const SOURCE_NONE: i32 = 0xFFFF;

const MODE_NAMES: [&str; 3] = ["power-preset", "target-temperature", "curve"];
const MODE_FIRST_FOLLOW: usize = 3;

controller_fields! {
    layout {
        Self::LedBrightness => Layout::U8(0x18a),
        Self::LedStripsEnabled => Layout::Bit8 {
            offset: 0x18c,
            mask: 2,
        },
        Self::Led(led, field) => field.layout(led),
    }
    kind {
        Self::LedBrightness => Kind::Number {
            decimals: 0,
            unit: "",
            min: 0,
            max: 255,
        },
        Self::LedStripsEnabled => Kind::Switch,
        Self::Led(_, field) => field.kind(),
    }
    display(f) {
        Self::LedBrightness => f.write_str("rgbpx.brightness"),
        Self::LedStripsEnabled => f.write_str("rgbpx.strips"),
        Self::Led(led, field) => write!(f, "rgbpx.led{}.{field}", led.number()),
    }
}

impl Setting {
    pub fn is_lighting(self) -> bool {
        matches!(
            self,
            Self::Led(..) | Self::LedBrightness | Self::LedStripsEnabled
        )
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
            Kind::Source => {
                (0..(SOURCE_FIRST_SOFTWARE_SENSOR + SoftwareSensor::COUNT) as i32).contains(&raw)
                    || raw == SOURCE_NONE
            }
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
        let mut all = Self::controller_fields();
        all.extend([Self::LedBrightness, Self::LedStripsEnabled]);
        for led in LedController::all() {
            all.extend(LedField::fields().map(|field| Self::Led(led, field)));
        }
        all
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
        let setting = match parts.as_slice() {
            ["rgbpx", "brightness"] => Some(Self::LedBrightness),
            ["rgbpx", "strips"] => Some(Self::LedStripsEnabled),
            ["rgbpx", led, rest @ ..] => numbered(led, "led")
                .and_then(LedController::from_number)
                .and_then(|led| LedField::parse(rest).map(|field| Self::Led(led, field))),
            _ => Self::controller_key(&parts),
        };
        setting.ok_or_else(|| ParseSettingError(text.to_string()))
    }
}
