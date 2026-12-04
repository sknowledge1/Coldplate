// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

mod names;
mod setting;
mod settings;
mod status;

use std::fmt;

pub use names::{NameSlot, Names, NamesError, ParseNameSlotError};
pub use setting::{Kind, ParseSettingError, Setting};
pub use settings::{Difference, Settings, SettingsError, ValueError};
pub use status::{FanStatus, STATUS_REPORT_MIN_LEN, Status};

pub use crate::octo::{
    Coolant, CurvePoint, FlowSensorChoice, FlowSensorType, MAX_NAME_LEN, NameError, ParseError,
    ParseValueError, SAVE_REPORT, SoftwareSensor, Temperature, TemperatureSensor,
};

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf00d;

pub const STATUS_REPORT_ID: u8 = 0x01;

pub const SETTINGS_REPORT_ID: u8 = 0x03;
pub const SETTINGS_REPORT_LEN: usize = 961;

pub const NAMES_REPORT_ID: u8 = 0x08;
pub const NAMES_REPORT_LEN: usize = 1013;

pub const PUMP_FLOOR: i32 = 2_000;

pub const FACTORY_FLOW_PULSES: u16 = 169;

macro_rules! index_type {
    ($name:ident, $count:expr) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(u8);

        impl $name {
            pub const COUNT: usize = $count;

            pub fn new(index: usize) -> Option<Self> {
                (index < Self::COUNT).then_some(Self(index as u8))
            }

            pub fn from_number(number: usize) -> Option<Self> {
                number.checked_sub(1).and_then(Self::new)
            }

            pub fn index(self) -> usize {
                usize::from(self.0)
            }

            pub fn number(self) -> usize {
                self.index() + 1
            }

            pub fn all() -> impl Iterator<Item = Self> {
                (0..Self::COUNT).map(|index| Self(index as u8))
            }
        }
    };
}

index_type!(Fan, 4);
index_type!(LedController, 8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpRisk {
    pub setting: Setting,
    pub value: i32,
}

impl fmt::Display for PumpRisk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if matches!(self.setting, Setting::HoldMinimumPower(_)) {
            write!(f, "{} = off lets the output stop", self.setting)
        } else {
            write!(
                f,
                "{} = {} is below 20 %",
                self.setting,
                self.setting.format(self.value)
            )
        }
    }
}

pub fn pump_risk(setting: Setting, value: i32) -> Option<PumpRisk> {
    let risky = match setting {
        Setting::MinimumPower(_)
        | Setting::MaximumPower(_)
        | Setting::FallbackPower(_)
        | Setting::PowerPreset(_)
        | Setting::CurvePower(..) => value < PUMP_FLOOR,
        Setting::HoldMinimumPower(_) => value == 0,
        _ => false,
    };
    risky.then_some(PumpRisk { setting, value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_could_run_a_pump_below_20_percent_are_named() {
        let fan = Fan::from_number(4).unwrap();
        let point = CurvePoint::from_number(16).unwrap();
        for setting in [
            Setting::MinimumPower(fan),
            Setting::MaximumPower(fan),
            Setting::FallbackPower(fan),
            Setting::PowerPreset(fan),
            Setting::CurvePower(fan, point),
        ] {
            assert!(pump_risk(setting, 1_999).is_some(), "{setting}");
            assert!(pump_risk(setting, 0).is_some(), "{setting}");
            assert!(pump_risk(setting, 2_000).is_none(), "{setting}");
        }
        assert!(pump_risk(Setting::HoldMinimumPower(fan), 0).is_some());
        assert!(pump_risk(Setting::HoldMinimumPower(fan), 1).is_none());
        assert!(pump_risk(Setting::StartBoost(fan), 0).is_none());
        assert!(pump_risk(Setting::TargetTemperature(fan), 0).is_none());
    }
}
