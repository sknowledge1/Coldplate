mod settings;
mod status;

pub use settings::{
    CONTROLLER_COUNT, Controller, Difference, EFFECTS, FIRST_LED_LIMIT, LedField, PALETTE_COLOURS,
    PARAMETER_COUNT, PARAMETER_LIMIT, ParseSettingError, ParseValueError, Route, STRIP_COUNT,
    SetError, Setting, Settings, SettingsError,
};
pub use status::{SOFTWARE_SENSOR_COUNT, Status, TEMP_SENSOR_COUNT};

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf010;

pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_LEN: usize = 0xB6;
pub const STATUS_REPORT_MIN_LEN: usize = 0x5A;

pub const SETTINGS_REPORT_ID: u8 = 0x03;
pub const SETTINGS_REPORT_LEN: usize = 1666;

pub const SAVE_REPORT: [u8; 11] = crate::octo::SAVE_REPORT;
