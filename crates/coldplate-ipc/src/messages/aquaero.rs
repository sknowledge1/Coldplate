pub const AQUAERO_CHANGES_SINCE: u32 = 83;
pub const AQUAERO_SOURCE_SINCE: u32 = 79;
pub const AQUAERO_FAN_MOVE_SINCE: u32 = 78;
pub const AQUAERO_NAMES_SINCE: u32 = 77;
pub const AQUAERO_START_SINCE: u32 = 76;
pub const AQUAERO_SOFTWARE_SINCE: u32 = 70;
pub const AQUAERO_FEEDS_SINCE: u32 = 66;
pub const AQUAERO_CONTROLLER_SINCE: u32 = 61;
pub const AQUAERO_FOLLOW_SINCE: u32 = 61;
pub const AQUAERO_FIRST_POINT_SINCE: u32 = 52;
pub const AQUAERO_SHARED_ASSIGNMENT_SINCE: u32 = 41;
pub const AQUAERO_ASSIGNMENT_SINCE: u32 = 40;
pub const AQUAERO_LAST_TEMPERATURE_SINCE: u32 = 39;
pub const AQUAERO_SHARED_POINT_SINCE: u32 = 38;
pub const AQUAERO_SHARED_TARGET_SINCE: u32 = 37;
pub const AQUAERO_SHARED_PRESET_SINCE: u32 = 36;
pub const AQUAERO_POINT_TEMPERATURE_SINCE: u32 = 35;
pub const AQUAERO_POINT_SINCE: u32 = 34;
pub const AQUAERO_TARGET_SINCE: u32 = 33;
pub const AQUAERO_PRESET_SINCE: u32 = 32;
pub const AQUAERO_MODE_SINCE: u32 = 31;
pub const AQUAERO_SETTINGS_SINCE: u32 = 30;

enum Request {
    SetAquaeroName {
        serial: String,
        key: String,
        name: String,
    },
    SetAquaeroFeeds {
        serial: String,
        before: Vec<quadro::Feed>,
        after: Vec<quadro::Feed>,
    },
    FollowAquaero {
        serial: String,
        replacing: Option<String>,
    },
    ReadAquaeroSettings {
        serial: String,
        query: u32,
    },
    SetAquaeroAssignment {
        serial: String,
        query: u32,
        edit: aquaero::AssignmentEdit,
    },
    SetAquaeroSharedAssignment {
        serial: String,
        query: u32,
        edit: aquaero::SharedAssignmentEdit,
    },
    SetAquaeroController {
        serial: String,
        query: u32,
        edit: aquaero::ControllerEdit,
    },
    SetAquaeroMode {
        serial: String,
        query: u32,
        edit: aquaero::ModeEdit,
    },
    SetAquaeroSharedPreset {
        serial: String,
        query: u32,
        edit: aquaero::SharedPresetEdit,
    },
    SetAquaeroPreset {
        serial: String,
        query: u32,
        edit: aquaero::PresetEdit,
    },
    SetAquaeroSharedTarget {
        serial: String,
        query: u32,
        edit: aquaero::SharedTargetEdit,
    },
    SetAquaeroTarget {
        serial: String,
        query: u32,
        edit: aquaero::TargetEdit,
    },
    SetAquaeroSharedPointTemperature {
        serial: String,
        query: u32,
        edit: aquaero::SharedPointEdit,
    },
    SetAquaeroSharedPoint {
        serial: String,
        query: u32,
        edit: aquaero::SharedPointEdit,
    },
    SetAquaeroPointTemperature {
        serial: String,
        query: u32,
        edit: aquaero::PointEdit,
    },
    SetAquaeroPoint {
        serial: String,
        query: u32,
        edit: aquaero::PointEdit,
    },
    SetAquaeroSoftware {
        serial: String,
        query: u32,
        edit: aquaero::SoftwareEdit,
    },
    SetAquaeroStart {
        serial: String,
        query: u32,
        edit: aquaero::StartEdit,
    },
    SetAquaeroSource {
        serial: String,
        query: u32,
        edit: aquaero::SourceEdit,
    },
    ApplyAquaeroSettings {
        serial: String,
        read: u32,
        query: u32,
        changes: Vec<SettingChange>,
    },
    SaveAquaeroProfile {
        serial: String,
        read: u32,
        query: u32,
        profile: u8,
    },
    LoadAquaeroProfile {
        serial: String,
        read: u32,
        query: u32,
        profile: u8,
    },
    SetAquaeroClock {
        serial: String,
        query: u32,
    },
    ReadAquaeroNames {
        serial: String,
        query: u32,
    },
    WriteAquaeroNames {
        serial: String,
        read: u32,
        query: u32,
        names: std::collections::BTreeMap<String, String>,
    },
}

enum Event {
    AquaeroNames {
        names: std::collections::BTreeMap<String, aquaero::Names>,
    },
    AquaeroSettings {
        serial: String,
        query: u32,
        result: Result<Box<aquaero::Snapshot>, String>,
    },
    DeviceSaved {
        serial: String,
        query: u32,
        result: Result<(), String>,
    },
}
