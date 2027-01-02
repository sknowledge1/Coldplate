pub const OCTO_REMOVE_SINCE: u32 = 80;
pub const OCTO_OFFSET_REVIEW_SINCE: u32 = 73;
pub const OCTO_EDIT_REVIEW_SINCE: u32 = 63;
pub const OCTO_WRITE_PROTECTIONS_SINCE: u32 = 62;
pub const OCTO_INSTANCE_SINCE: u32 = 60;
pub const OCTO_OPEN_SWITCH_SINCE: u32 = 58;
pub const OCTO_MEMORY_SINCE: u32 = 51;
pub const OCTO_CONNECTION_SINCE: u32 = 48;
pub const OCTO_SOUND_INPUTS_SINCE: u32 = 22;
pub const OCTO_SCREEN_SINCE: u32 = 21;
pub const OCTO_SOUND_SINCE: u32 = 17;
pub const OCTO_REVIEW_SINCE: u32 = 6;

enum Request {
    OpenOcto {
        serial: String,
        safe_mode: bool,
    },
    UseOcto {
        connection: u64,
        serial: Option<String>,
    },
    SetSettings {
        changes: Vec<SettingChange>,
    },
    EditOcto {
        changes: Vec<SettingChange>,
        review: Box<octo::EditReview>,
    },
    ApplyOcto {
        review: Box<octo::Review>,
        change: octo::Change,
    },
    WriteSettings {
        report: String,
    },
    SetName {
        slot: String,
        name: String,
    },
    SetSoftwareSensor {
        sensor: u8,
        source: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    SetSoftwareSensorScale {
        sensor: u8,
        scale: f64,
        offset: f64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    SetDeviceDescription {
        description: String,
    },
    SaveProfile {
        profile: u8,
    },
    SwitchProfile {
        profile: u8,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alarm_now: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        put_back: Option<ShownNotice>,
    },
    RenameProfile {
        profile: u8,
        name: String,
    },
    SetOverride {
        fan: u8,
        settings: FanOverride,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    LinkOverride {
        fan: u8,
        input_offset: bool,
        output_offset: bool,
        output_scale: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    SetStripOverride {
        strip: u8,
        settings: FanOverride,
    },
    LinkStripOverride {
        strip: u8,
    },
    RememberOcto {
        serial: String,
        replacing: Option<String>,
        connection: u64,
        review: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset: Option<String>,
    },
    RemoveOcto {
        serial: String,
        review: Option<String>,
    },
    ConfirmState {
        recovery: state::Recovery,
    },
    ResolveAlarm {
        recovery: AlarmRecovery,
        switch_on: bool,
    },
    ForgetAlarms {
        alarms: u16,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    CopyFanToProfiles {
        fan: u8,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    KeepDeviceSettings {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<ShownNotice>,
    },
}

enum Event {
    OctoSaveHeld {
        held: bool,
    },
    Settings {
        report: String,
    },
    Names {
        report: String,
    },
    SoftwareSensors {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        quadros: Vec<quadro::Feeds>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        quadros_wide: Vec<quadro::WideFeeds>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        aquaeros: Vec<aquaero::Feeds>,
        sources: Vec<Option<String>>,
        #[serde(default)]
        scaling: Vec<SensorScaling>,
        #[serde(default)]
        units: Vec<Option<Unit>>,
    },
    DeviceDescription {
        description: String,
    },
    ProfileAlarms {
        profile: u8,
        risks: Vec<String>,
    },
    StateRecovery {
        recovery: Option<state::Recovery>,
    },
    AlarmRecovery {
        recovery: Option<AlarmRecovery>,
    },
    ForgetAlarmRisks {
        alarms: u16,
        risks: Vec<String>,
    },
    FanCopy {
        fan: u8,
        profiles: Vec<u8>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lowered: Vec<CopyFloor>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skipped: Vec<u8>,
        stored: bool,
    },
    OctoRemoval {
        removal: Box<OctoRemoval>,
    },
    Profiles {
        saved: Vec<Option<u64>>,
        device_matches_active: bool,
        #[serde(default)]
        names: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaced: Option<ReplacedSettings>,
    },
}
