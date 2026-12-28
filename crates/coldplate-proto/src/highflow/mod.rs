pub use crate::catalogue::high_flow_next::SAVE_KIND;
pub use crate::catalogue::high_flow_next::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_REPORT_ID, STATUS_REPORT_LEN, STATUS_REPORT_MIN_LEN, USB_PRODUCT_ID,
};
mod names;
mod setting;
mod settings;
mod status;

pub use names::{NameSlot, Names, ParseNameSlotError};
pub use setting::{
    Alarm, Kind, LED_SOURCES, ParseSettingError, Setting, SignalOutput, USB_SPEC_LIMIT, strip_leds,
};
pub use settings::{
    AlarmRisk, Difference, Problem, Risk, Settings, ValueError, alarms_firing_at_once,
};
pub use status::{Alarms, Status};

pub use crate::devices::USB_VENDOR_ID;
use crate::octo::index_type;

pub const VOLUME_RESET_REPORT: [u8; 11] = [0x02, 0, 0, 0, 0x64, 0, 0, 0, 0, 0x3C, 0xCE];

index_type!(LedController, 8);
index_type!(SoftwareSensor, 8);
index_type!(Page, 16);
index_type!(Chart, 4);
index_type!(CalibrationPoint, 10);
