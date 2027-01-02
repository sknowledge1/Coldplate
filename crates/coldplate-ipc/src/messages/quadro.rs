pub const QUADRO_OVERRIDES_SINCE: u32 = 83;
pub const QUADRO_SENSOR_UNITS_SINCE: u32 = 83;
pub const QUADRO_WIDE_SCALE_SINCE: u32 = 83;
pub const QUADRO_LED_RECORDS_SINCE: u32 = 83;
pub const QUADRO_PROFILES_SINCE: u32 = 83;
pub const QUADRO_EFFECT_SLOTS_SINCE: u32 = 59;
pub const QUADRO_EFFECT_COPY_SINCE: u32 = 49;
pub const QUADRO_EFFECTS_SINCE: u32 = 47;
pub const QUADRO_SINGLE_COLOUR_SINCE: u32 = 46;
pub const QUADRO_AQUABUS_SINCE: u32 = 45;
pub const QUADRO_RGBPX_SINCE: u32 = 12;
pub const QUADRO_FEEDS_SINCE: u32 = 11;
pub const QUADRO_NAMES_SINCE: u32 = 10;
pub const QUADRO_EDITS_SINCE: u32 = 9;
pub const QUADRO_SETTINGS_SINCE: u32 = 8;

enum Request {
    ReadQuadroSettings {
        serial: String,
        query: u32,
    },
    ReadQuadroNames {
        serial: String,
        query: u32,
    },
    ApplyQuadroNames {
        serial: String,
        read: u32,
        query: u32,
        changes: Vec<quadro::NameChange>,
    },
    ApplyQuadroSettings {
        serial: String,
        read: u32,
        query: u32,
        changes: Vec<SettingChange>,
        allow_low: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        aquabus_review: Option<quadro::AquabusReview>,
    },
    ReadQuadroProfiles {
        serial: String,
        query: u32,
    },
    /// Renames the profile, or without a name keeps the settings of `read` in it.
    KeepQuadroProfile {
        serial: String,
        read: u32,
        query: u32,
        profile: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Loads a profile. Answered like a change of the settings.
    SwitchQuadroProfile {
        serial: String,
        read: u32,
        query: u32,
        profile: u8,
    },
    /// Replaces one LED controller's record, both as hex. Answered like a change of the settings.
    SetQuadroLed {
        serial: String,
        read: u32,
        query: u32,
        controller: u8,
        before: String,
        after: String,
    },
    /// Channels 1 to 4 are the fans, 5 is the LED strip.
    SetQuadroOverride {
        serial: String,
        channel: u8,
        settings: FanOverride,
    },
    /// Links the chosen parts to input values, and makes those that are missing.
    LinkQuadroOverride {
        serial: String,
        channel: u8,
        /// What the output is called, for the names of the input values.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
        input_offset: bool,
        output_offset: bool,
        output_scale: bool,
    },
    SetQuadroFeeds {
        target: quadro::Target,
        before: Vec<quadro::Feed>,
        after: Vec<quadro::Feed>,
        /// The sources that do not fit the lists above. Without this, they stay.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wide: Option<quadro::WideChange>,
    },
}

enum Event {
    QuadroWritten {
        serial: String,
        query: u32,
        /// The service takes another change before it saves this one.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    QuadroSettings {
        serial: String,
        query: u32,
        report: Result<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous: Option<String>,
    },
    QuadroNames {
        serial: String,
        query: u32,
        report: Result<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous: Option<String>,
    },
    QuadroProfiles {
        serial: String,
        query: u32,
        result: Result<Vec<quadro::Profile>, String>,
    },
    QuadroOverrides {
        serial: String,
        /// Of the four fans, then of the LED strip.
        overrides: Vec<FanOverride>,
        /// What Coldplate sent since this QUADRO was connected.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sent: Option<Vec<quadro::Overriding>>,
        /// What the QUADRO says about its fans. Nobody has confirmed what it means.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reported: Option<Vec<quadro::Overriding>>,
    },
}
