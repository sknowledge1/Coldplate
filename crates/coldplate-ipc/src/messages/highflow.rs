pub const HIGH_FLOW_USB_CURRENT_SINCE: u32 = 44;
pub const HIGH_FLOW_AQUABUS_SINCE: u32 = 43;
pub const HIGH_FLOW_STANDBY_SINCE: u32 = 42;
pub const HIGH_FLOW_VOLUME_SINCE: u32 = 20;
pub const HIGH_FLOW_NAMES_SINCE: u32 = 19;
pub const HIGH_FLOW_RGBPX_SINCE: u32 = 18;
pub const HIGH_FLOW_ALARMS_SINCE: u32 = 15;
pub const HIGH_FLOW_DISPLAY_SINCE: u32 = 14;
pub const HIGH_FLOW_SINCE: u32 = 13;

enum Request {
    HighFlowVolume {
        serial: String,
        query: u32,
        reset: Option<highflow::ResetVolume>,
    },
    HighFlowSettings {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        with_names: bool,
        edit: Option<highflow::Change>,
    },
}

enum Event {
    HighFlowVolume {
        serial: String,
        query: u32,
        result: Result<highflow::Volume, String>,
    },
    HighFlowSettings {
        serial: String,
        query: u32,
        result: Result<highflow::Snapshot, String>,
    },
}
