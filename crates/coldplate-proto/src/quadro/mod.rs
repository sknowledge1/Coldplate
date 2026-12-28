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

pub use bulk::{SoftwareValues, software_sensor_packet};
pub use names::{NameSlot, Names, ParseNameSlotError};
pub use rgbpx::{LedField, Lighting, SingleColour};
pub use setting::{Kind, ParseSettingError, Setting};
pub use settings::{Difference, Settings, ValueError};
pub use status::{FanStatus, Status};
pub use templates::Template;

pub use crate::octo::{
    Coolant, CurvePoint, FlowSensorChoice, FlowSensorType, MAX_NAME_LEN, NameError,
    ParseValueError, SoftwareSensor, Temperature, TemperatureSensor,
};

pub use crate::devices::USB_VENDOR_ID;
use crate::octo::index_type;

pub const PUMP_FLOOR: i32 = 2_000;

pub const FACTORY_FLOW_PULSES: u16 = 169;

index_type!(Fan, crate::catalogue::quadro::FANS);
index_type!(LedController, 8);
index_type!(LedColour, 6);
index_type!(LedThreshold, 5);

pub fn pump_risk(setting: Setting, value: i32) -> bool {
    match setting {
        Setting::MinimumPower(_)
        | Setting::MaximumPower(_)
        | Setting::FallbackPower(_)
        | Setting::PowerPreset(_)
        | Setting::CurvePower(..) => value < PUMP_FLOOR,
        Setting::HoldMinimumPower(_) => value == 0,
        _ => false,
    }
}
