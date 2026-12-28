use std::fmt;
use std::str::FromStr;

use super::{
    CurvePoint, Fan, LedController, LedField, ParseValueError, SoftwareSensor, TemperatureSensor,
};
use crate::layout::Layout;
use crate::octo::{
    Kind, MODE_FIRST_FOLLOW, SOURCE_FIRST_SOFTWARE_SENSOR, SOURCE_NONE, UnknownSetting, by_name,
    numbered,
};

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

include!("../generated/quadro.rs");

controller_fields! {
    layout {
        Self::LedBrightness => Layout::U8(0x18a),
        Self::LedStripsEnabled => Layout::Bit8 {
            offset: 0x18c,
            mask: 2,
            inverted: true,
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
        self.kind().unit()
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
            Kind::SignalOutput | Kind::Brightness | Kind::LedEffect | Kind::LedSource => false,
        }
    }

    pub fn format(self, raw: i32) -> String {
        self.kind().format(raw, Fan::COUNT)
    }

    pub fn parse(self, text: &str) -> Result<i32, ParseValueError> {
        let raw = self.kind().parse(text, Fan::COUNT)?;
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

impl FromStr for Setting {
    type Err = UnknownSetting;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = text.split('.').collect();
        let setting = match parts.as_slice() {
            ["rgbpx", "brightness"] => Some(Self::LedBrightness),
            ["rgbpx", "strips"] => Some(Self::LedStripsEnabled),
            ["rgbpx", led, rest @ ..] => numbered(led, "led")
                .and_then(LedController::from_number)
                .zip(by_name(rest, LedField::fields()))
                .map(|(led, field)| Self::Led(led, field)),
            _ => Self::controller_key(&parts),
        };
        setting.ok_or_else(|| UnknownSetting(text.to_string()))
    }
}
