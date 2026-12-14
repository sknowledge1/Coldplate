pub use crate::catalogue::quadro::SAVE_KIND;
pub use crate::catalogue::quadro::STRUCTURE_VERSION;
pub use crate::catalogue::quadro::{
    BACKUP_FORMAT, NAMES_REPORT_ID, NAMES_REPORT_LEN, SAVE_REPORT, SETTINGS_REPORT_ID,
    SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, USB_PRODUCT_ID,
};
mod bulk;
mod names;
mod rgbpx;
mod setting;
mod settings;
mod status;
mod templates;

use std::fmt;

pub use bulk::{SoftwareValues, software_sensor_packet};
pub use names::{NameSlot, Names, NamesError, ParseNameSlotError};
pub use rgbpx::{LedField, Lighting, SingleColour};
pub use setting::{Kind, ParseSettingError, Setting};
pub use settings::{Difference, Settings, SettingsError, ValueError};
pub use status::{FanStatus, Status};
pub use templates::Template;

pub use crate::octo::{
    Coolant, CurvePoint, FlowSensorChoice, FlowSensorType, MAX_NAME_LEN, NameError, ParseError,
    ParseValueError, SoftwareSensor, Temperature, TemperatureSensor,
};

pub use crate::devices::USB_VENDOR_ID;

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

index_type!(Fan, crate::catalogue::quadro::FANS);
index_type!(LedController, 8);
index_type!(LedColour, 6);
index_type!(LedThreshold, 5);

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
