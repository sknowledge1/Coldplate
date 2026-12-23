pub use crate::catalogue::octo::SAVE_KIND;
pub use crate::catalogue::octo::STRUCTURE_VERSION;
pub use crate::catalogue::octo::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_FIRMWARE_OFFSET, STATUS_REPORT_ID, STATUS_REPORT_LEN, USB_PRODUCT_ID,
};
mod alarm;
mod backup;
mod bulk;
mod flow;
mod index;
mod names;
mod rgbpx;
mod setting;
mod settings;
mod status;

pub use crate::devices::valid_serial;
pub use alarm::{
    AlarmRisk, alarm_settings_differ, alarms_raised_at_once, is_alarm_setting, output_differs,
};
pub use backup::{Backup, BackupError, BackupPart};
pub use bulk::{
    DEVICE_QUERY, DeviceInfo, FIRST_STRIP_CHANNEL, OVERRIDE_CHANNELS, Override, SCREEN_PACKET_LEN,
    SOFTWARE_SENSOR_LIMIT, SoftwareSensorValue, override_packet, screen_packet,
    software_sensor_packet, sound_packet,
};
pub use flow::{Coolant, FlowSensorChoice, FlowSensorType};
pub use index::{CurvePoint, Fan, LedController, SoftwareSensor, TemperatureSensor};
pub use names::{MAX_NAME_LEN, NameError, NameSlot, Names, NamesError, ParseNameSlotError};
pub(crate) use rgbpx::FieldLayout;
pub use rgbpx::{
    COLOUR_COUNT, CONTROLLERS_PER_STRIP, CURVE_LIMIT, ColourList, Curve, Effect,
    FLAG_BRIGHTNESS_BY_SOURCE, FLAG_SPEED_BY_SOURCE, HUE_STEPS, Hsv, LED_RECORD_LEN,
    LED_RECORDS_OFFSET, LedField, LedRecord, Limits, PARAMETER_COUNT,
    SOURCE_NONE as LED_SOURCE_NONE, SOURCE_SOUND as LED_SOURCE_SOUND, STRIP_COUNT, STRIP_LEDS,
    brightness_byte, controllers_of, strip_of,
};
pub use setting::{FanMode, Kind, ParseSettingError, ParseValueError, Setting, led_source_name};
pub(crate) use setting::{format_decimal, numbered, parse_decimal};
pub use settings::{Difference, Settings, SettingsError, ValueError};
pub use status::{
    Alarms, FLOW_IN_HUNDREDTHS_FIRMWARE, FanStatus, ParseError, Status, StripStatus, Temperature,
    blank_serial,
};

pub use crate::devices::USB_VENDOR_ID;

pub const FAN_COUNT: usize = Fan::COUNT;
pub const TEMP_SENSOR_COUNT: usize = TemperatureSensor::COUNT;
pub const SOFTWARE_SENSOR_COUNT: usize = SoftwareSensor::COUNT;
