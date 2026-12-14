pub use crate::catalogue::farbwerk_360::SAVE_KIND;
pub use crate::catalogue::farbwerk_360::{
    SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN,
    STATUS_REPORT_MIN_LEN, USB_PRODUCT_ID,
};
mod settings;
mod status;

pub use crate::octo::TemperatureSensor;
pub use settings::{
    CONTROLLER_COUNT, CONTROLLER_LEDS, Controller, Difference, EFFECTS, FIRST_LED_LIMIT, LedField,
    PALETTE_COLOURS, PARAMETER_COUNT, PARAMETER_LIMIT, ParseSettingError, ParseValueError, Route,
    STRIP_COUNT, STRIP_LEDS, SetError, Setting, Settings, SettingsError,
};
pub use status::{SOFTWARE_SENSOR_COUNT, Status, TEMP_SENSOR_COUNT};

pub use crate::devices::USB_VENDOR_ID;
