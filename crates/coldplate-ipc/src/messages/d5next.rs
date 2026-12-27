pub const D5_NEXT_ALARM_RANGE_SINCE: u32 = 74;
pub const D5_NEXT_NAMES_SINCE: u32 = 72;
pub const D5_NEXT_SENSORS_SINCE: u32 = 71;
pub const D5_NEXT_SETUP_SINCE: u32 = 69;
pub const D5_NEXT_FACTORS_SINCE: u32 = 68;
pub const D5_NEXT_EFFECTS_SINCE: u32 = 67;
pub const D5_NEXT_PROFILES_SINCE: u32 = 65;
pub const D5_NEXT_PAGES_SINCE: u32 = 64;
pub const D5_NEXT_PUMP_SINCE: u32 = 57;
pub const D5_NEXT_ALARM_LIMIT_SINCE: u32 = 50;
pub const D5_NEXT_LIGHTING_SINCE: u32 = 29;
pub const D5_NEXT_FAN_SINCE: u32 = 28;
pub const D5_NEXT_CALIBRATION_SINCE: u32 = 27;
pub const D5_NEXT_SETTINGS_SINCE: u32 = 26;

enum Request {
    SetD5NextLighting {
        serial: String,
        query: u32,
        edit: d5next::LightingEdit,
    },
    SetD5NextFan {
        serial: String,
        query: u32,
        edit: d5next::FanEdit,
    },
    SetD5NextPump {
        serial: String,
        query: u32,
        edit: d5next::PumpEdit,
    },
    CalibrateD5Next {
        serial: String,
        query: u32,
        edit: d5next::Calibration,
    },
    SetD5NextSensors {
        serial: String,
        query: u32,
        edit: d5next::PumpEdit,
    },
    SetD5NextAlarms {
        serial: String,
        query: u32,
        edit: d5next::PageEdit,
    },
    SetD5NextDisplay {
        serial: String,
        query: u32,
        edit: d5next::PageEdit,
    },
    SwitchD5NextProfile {
        serial: String,
        query: u32,
        edit: d5next::ProfileEdit,
    },
    KeepD5NextProfile {
        serial: String,
        query: u32,
        edit: d5next::ProfileKeep,
    },
    SetD5NextAlarmLimit {
        serial: String,
        query: u32,
        edit: d5next::AlarmLimit,
    },
    ReadD5NextSettings {
        serial: String,
        query: u32,
    },
    ReadD5NextNames {
        serial: String,
        query: u32,
    },
    SetD5NextNames {
        serial: String,
        query: u32,
        edit: d5next::names::Edit,
    },
}

enum Event {
    D5NextSettings {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_write: bool,
        result: Result<Box<d5next::Snapshot>, String>,
    },
    D5NextNames {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_write: bool,
        result: Result<Box<d5next::names::Snapshot>, String>,
    },
}
