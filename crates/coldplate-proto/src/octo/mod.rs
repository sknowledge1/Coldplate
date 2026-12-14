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
pub use status::{Alarms, FanStatus, ParseError, Status, StripStatus, Temperature, blank_serial};

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf011;

pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_LEN: usize = 327;
pub const STATUS_FIRMWARE_OFFSET: usize = 0x0D;

pub const SETTINGS_REPORT_ID: u8 = 0x03;
pub const SETTINGS_REPORT_LEN: usize = 1631;

pub const NAMES_REPORT_ID: u8 = 0x08;
pub const NAMES_REPORT_LEN: usize = 1013;

pub const SAVE_REPORT: [u8; 11] = [0x02, 0, 0, 0, 0x02, 0, 0, 0, 0, 0x34, 0xC6];

pub const FAN_COUNT: usize = Fan::COUNT;
pub const TEMP_SENSOR_COUNT: usize = TemperatureSensor::COUNT;
pub const SOFTWARE_SENSOR_COUNT: usize = SoftwareSensor::COUNT;

pub fn valid_serial(serial: &str) -> bool {
    !matches!(serial, "00000-00000" | "65535-65535")
        && serial.split_once('-').is_some_and(|(a, b)| {
            [a, b].iter().all(|half| {
                half.len() == 5
                    && half.bytes().all(|c| c.is_ascii_digit())
                    && half.parse::<u16>().is_ok()
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::report_checksum_is_valid;

    #[test]
    fn the_save_report_carries_a_valid_checksum() {
        assert!(report_checksum_is_valid(&SAVE_REPORT));
    }
}
