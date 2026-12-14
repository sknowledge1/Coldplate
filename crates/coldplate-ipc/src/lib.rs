#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]

pub mod aquaero;
pub mod assistant;
pub mod curve;
pub mod d5next;
pub mod farbwerk;
pub mod folders;
pub mod graph;
pub mod highflow;
pub mod i18n;
pub mod leakshield;
pub mod logfile;
pub mod octo;
pub mod package;
pub mod play;
pub mod pumps;
pub mod quadro;
pub mod rgbpx;
pub mod sandbox;
pub mod settings;
pub mod state;
pub mod taking;
pub mod telemetry;
pub mod udev;
pub mod values;

use std::collections::BTreeMap;
use std::env;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use i18n::{tr, tr_static, trc, trf, trn};
pub use play::{
    AccountKind, Accounts, Action, AutoRule, Category, Compare, ControlKind, Deed, FanOverride,
    GlobalProfile, GlobalProfileStatus, GlobalProfiles, HomeAssistant, Hotkey, InputControl,
    InputValue, MailAccount, MqttAccount, OutputAction, Payload, Power, Press, ProcessNeed,
    RuleCondition, Security, VirtualSensor, WhenNone,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum Request {
    Subscribe,
    UseOcto {
        connection: u64,
        serial: Option<String>,
    },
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
    CalibrateD5Next {
        serial: String,
        query: u32,
        edit: d5next::Calibration,
    },
    SetD5NextAlarmLimit {
        serial: String,
        query: u32,
        edit: d5next::AlarmLimit,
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
    ReadD5NextSettings {
        serial: String,
        query: u32,
    },
    ReadAquastreamXtSettings {
        serial: String,
        query: u32,
    },
    Farbwerk360Settings {
        serial: String,
        query: u32,
        edit: Option<farbwerk::Edit>,
    },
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
    SetSettings {
        changes: Vec<SettingChange>,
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
    SetLeakshieldFeed {
        serial: String,
        revision: u64,
        sources: Option<leakshield::Sources>,
    },
    SetQuadroFeeds {
        target: quadro::Target,
        before: Vec<quadro::Feed>,
        after: Vec<quadro::Feed>,
    },
    SetSoftwareSensor {
        sensor: u8,
        source: Option<String>,
    },
    SetSoftwareSensorScale {
        sensor: u8,
        scale: f64,
        offset: f64,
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
    SetLogs {
        logs: Vec<LogSet>,
    },
    ClearLog {
        log: String,
    },
    DeleteLogData {
        log: String,
        value: String,
        from: u64,
        to: u64,
    },
    ExportLogData {
        log: String,
        value: String,
        from: u64,
        to: u64,
        path: PathBuf,
        #[serde(default)]
        format: logfile::LogFile,
        #[serde(default)]
        name: String,
        #[serde(default)]
        unit: String,
        #[serde(default = "one")]
        factor: f64,
        #[serde(default)]
        offset: f64,
    },
    DescribeLogValue {
        query: u32,
        log: String,
        value: String,
    },
    SetExports {
        exports: Vec<ExportSet>,
    },
    QueryLog {
        query: u32,
        log: String,
        values: Vec<String>,
        from: u64,
        to: u64,
        points: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces: Option<u32>,
    },
    SetInputs {
        inputs: Vec<InputValue>,
    },
    SetInput {
        id: String,
        value: f64,
    },
    PressControl {
        input: String,
        control: String,
    },
    SetVirtualSensors {
        sensors: Vec<VirtualSensor>,
    },
    SetActions {
        actions: Vec<OutputAction>,
    },
    RunAction {
        index: u32,
    },
    PlaySound {
        sound: String,
    },
    TestBlock {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sensor: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<u32>,
        block: u32,
    },
    SetGlobalProfiles {
        profiles: GlobalProfiles,
    },
    RemoveGlobalProfile {
        profile: u8,
    },
    SwitchGlobalProfile {
        profile: u8,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        again: bool,
    },
    SetHotkeys {
        hotkeys: Vec<Hotkey>,
    },
    PressHotkey {
        hotkey: String,
    },
    BindHotkeys,
    SetOverride {
        fan: u8,
        settings: FanOverride,
    },
    LinkOverride {
        fan: u8,
        input_offset: bool,
        output_offset: bool,
        output_scale: bool,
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
    },
    SetService {
        settings: ServiceSettings,
    },
    SetSpeedScale {
        key: String,
        action: SpeedScaleAction,
    },
    MarkPump {
        fan: u8,
        pump: Option<bool>,
    },
    SetScreenArea {
        led: u8,
        area: ScreenArea,
    },
    ShareScreen {
        on: bool,
    },
    SetSoundInput {
        led: u8,
        slot: u8,
        source: SoundSource,
    },
    SetSoundSource {
        led: u8,
        source: SoundSource,
    },
    ReadState,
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
    SetAccounts {
        accounts: Accounts,
    },
    TestAccount {
        kind: AccountKind,
        name: String,
    },
    SetIcon {
        finish: Finish,
    },
    SetPageValues {
        pages: Vec<PageValues>,
    },
    NewWebPassword,
    SetHomeAssistant {
        settings: HomeAssistantSwitches,
    },
    MakeWaterDifference {
        room: String,
        water: u8,
    },
    SupplyHomeAssistantValue {
        id: String,
        reading: assistant::Reading,
    },
    ResetHomeAssistantInput {
        id: String,
    },
    NewHomeAssistantKey,
    HomeAssistantPairing,
    Quit,
}

pub const PROTOCOL: u32 = 56;
pub const AQUASTREAM_XT_SETTINGS_SINCE: u32 = 56;
pub const FARBWERK_360_RETURN_SINCE: u32 = 55;
pub const CHANGED_NOTICE_SINCE: u32 = 54;
pub const FARBWERK_360_SLOTS_SINCE: u32 = 53;
pub const AQUAERO_FIRST_POINT_SINCE: u32 = 52;
pub const OCTO_MEMORY_SINCE: u32 = 51;
pub const D5_NEXT_ALARM_LIMIT_SINCE: u32 = 50;
pub const QUADRO_EFFECT_COPY_SINCE: u32 = 49;
pub const OCTO_CONNECTION_SINCE: u32 = 48;
pub const QUADRO_EFFECTS_SINCE: u32 = 47;
pub const QUADRO_SINGLE_COLOUR_SINCE: u32 = 46;
pub const QUADRO_AQUABUS_SINCE: u32 = 45;
pub const HIGH_FLOW_USB_CURRENT_SINCE: u32 = 44;
pub const HIGH_FLOW_AQUABUS_SINCE: u32 = 43;
pub const HIGH_FLOW_STANDBY_SINCE: u32 = 42;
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
pub const D5_NEXT_LIGHTING_SINCE: u32 = 29;
pub const D5_NEXT_FAN_SINCE: u32 = 28;
pub const D5_NEXT_CALIBRATION_SINCE: u32 = 27;
pub const D5_NEXT_SETTINGS_SINCE: u32 = 26;
pub const LEAKSHIELD_FEED_SINCE: u32 = 25;
pub const FARBWERK_360_OFFSETS_SINCE: u32 = 24;
pub const FARBWERK_360_SINCE: u32 = 23;
pub const OCTO_SOUND_INPUTS_SINCE: u32 = 22;
pub const OCTO_SCREEN_SINCE: u32 = 21;
pub const HIGH_FLOW_VOLUME_SINCE: u32 = 20;
pub const HIGH_FLOW_NAMES_SINCE: u32 = 19;
pub const HIGH_FLOW_RGBPX_SINCE: u32 = 18;
pub const OCTO_SOUND_SINCE: u32 = 17;
pub const SPEED_SCALES_SINCE: u32 = 16;
pub const HIGH_FLOW_ALARMS_SINCE: u32 = 15;
pub const HIGH_FLOW_DISPLAY_SINCE: u32 = 14;
pub const HIGH_FLOW_SINCE: u32 = 13;
pub const QUADRO_RGBPX_SINCE: u32 = 12;
pub const QUADRO_FEEDS_SINCE: u32 = 11;
pub const QUADRO_NAMES_SINCE: u32 = 10;
pub const QUADRO_EDITS_SINCE: u32 = 9;
pub const QUADRO_SETTINGS_SINCE: u32 = 8;
pub const HOME_CONTROL_SINCE: u32 = 7;
pub const OCTO_REVIEW_SINCE: u32 = 6;
pub const PAGE_VALUES_SINCE: u32 = 1;
pub const FOLDER_SINCE: u32 = 2;
pub const HOME_ASSISTANT_SINCE: u32 = 3;
pub const ALARM_RECOVERY_SINCE: u32 = 4;
pub const STATE_RECOVERY_SINCE: u32 = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct HomeAssistantSwitches {
    pub access: Box<assistant::Access>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activity: Vec<String>,
    pub on: bool,
    pub other_networks: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmRecovery {
    pub serial: String,
    pub alarms: u16,
    pub report: String,
    pub name: String,
}

impl AlarmRecovery {
    pub fn text(&self) -> String {
        // i18n: {0} is the name of a sensor, a fan output or the flow meter
        i18n::trf(
            "Coldplate could not confirm that the alarm for {0} is back on. Settings and names cannot be saved until you decide what to do.",
            &[&self.name],
        )
    }

    pub fn question(&self, switch_on: bool) -> String {
        if switch_on {
            // i18n: {0} is the name of a sensor, a fan output or the flow meter
            i18n::trf(
                "Switch the alarm for {0} back on? This can act on the signal output at once.",
                &[&self.name],
            )
        } else {
            // i18n: {0} is the name of a sensor, a fan output or the flow meter
            i18n::trf(
                "Leave the alarm for {0} off? You may miss a cooling failure. The next save will keep it off.",
                &[&self.name],
            )
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageValues {
    pub name: String,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingChange {
    pub name: String,
    pub value: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "what",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum ProblemKind {
    #[default]
    Other,
    UpdateMode,
    NotAVersion {
        firmware: u16,
    },
    Silent,
    ShortStatus {
        len: u32,
        firmware: Option<u16>,
    },
    NoHidInterface {
        product: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum Event {
    Hello {
        version: String,
        #[serde(default)]
        protocol: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        newer_settings: Option<PathBuf>,
    },
    Device {
        device: Option<DeviceInfo>,
        #[serde(default)]
        connection: u64,
    },
    Devices {
        devices: Vec<SeenDevice>,
    },
    AquaeroSettings {
        serial: String,
        query: u32,
        result: Result<Box<aquaero::Snapshot>, String>,
    },
    D5NextSettings {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_write: bool,
        result: Result<d5next::Snapshot, String>,
    },
    AquastreamXtSettings {
        serial: String,
        query: u32,
        report: Result<String, String>,
    },
    Farbwerk360Settings {
        serial: String,
        query: u32,
        result: Result<farbwerk::Snapshot, String>,
    },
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
    QuadroSettings {
        serial: String,
        query: u32,
        report: Result<String, String>,
    },
    QuadroNames {
        serial: String,
        query: u32,
        report: Result<String, String>,
    },
    OctoSaveHeld {
        held: bool,
    },
    DeviceProblem {
        message: String,
        #[serde(default)]
        kind: ProblemKind,
    },
    Settings {
        report: String,
    },
    Names {
        report: String,
    },
    Sample(Sample),
    History {
        samples: Vec<Sample>,
    },
    HostSensors {
        sensors: Vec<HostSensorInfo>,
    },
    SoftwareSensors {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        quadros: Vec<quadro::Feeds>,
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
    Profiles {
        saved: Vec<Option<u64>>,
        device_matches_active: bool,
        #[serde(default)]
        names: Vec<String>,
    },
    Logs {
        logs: Vec<LogState>,
    },
    Exports {
        exports: Vec<ExportSet>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        problems: BTreeMap<String, String>,
    },
    LogData {
        query: u32,
        series: Vec<LogSeries>,
    },
    LogValue {
        query: u32,
        first: Option<u64>,
        last: Option<u64>,
        count: u64,
    },
    Inputs {
        inputs: Vec<InputValue>,
    },
    VirtualSensors {
        sensors: Vec<VirtualSensor>,
    },
    Actions {
        actions: Vec<OutputAction>,
        fired: Vec<Option<u64>>,
    },
    Blocks {
        sensors: Vec<Vec<Option<f32>>>,
        actions: Vec<Vec<Option<f32>>>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        waiting: Vec<Option<String>>,
    },
    GlobalProfiles {
        profiles: GlobalProfiles,
        active: u8,
        #[serde(default)]
        status: GlobalProfileStatus,
    },
    Rules {
        met: Vec<Option<bool>>,
    },
    ShowPage {
        page: String,
        desktop: bool,
    },
    Hotkeys {
        hotkeys: Vec<Hotkey>,
        bound: bool,
    },
    Overrides {
        overrides: Vec<FanOverride>,
    },
    Service {
        settings: ServiceSettings,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        octo: Option<Box<OctoChoice>>,
        #[serde(default)]
        shutdowns: Vec<u64>,
    },
    SpeedScales {
        scales: BTreeMap<String, SpeedScale>,
    },
    PumpMarks {
        marks: Vec<Option<bool>>,
    },
    ScreenLighting {
        areas: Vec<ScreenArea>,
        sharing: bool,
        problem: Option<String>,
    },
    SoundSources {
        sources: Vec<SoundSource>,
        #[serde(default)]
        extra: Vec<[SoundSource; 3]>,
    },
    DeviceChanged {
        notice: Option<ChangedNotice>,
    },
    Accounts {
        accounts: Accounts,
    },
    LogExported {
        path: PathBuf,
        problem: Option<String>,
    },
    AccountTest {
        kind: AccountKind,
        name: String,
        problem: Option<String>,
    },
    Tray {
        shown: bool,
    },
    WebPage {
        on: bool,
        port: u16,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        addresses: Vec<String>,
        #[serde(default)]
        password: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    HomeAssistant {
        settings: HomeAssistantSwitches,
        #[serde(default)]
        port: u16,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        addresses: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key_made: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heard: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heard_from: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        public: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    HomeAssistantPairing {
        pairing: String,
    },
    HasRead {
        ids: Vec<String>,
    },
    Stopping,
    Done,
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpeedScaleAction {
    Automatic,
    Manual,
    Reset,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeedScale {
    pub key: String,
    pub automatic: bool,
    pub peak: u32,
    pub top: u32,
}

impl SpeedScale {
    pub fn effective(&self, manual: i32) -> i32 {
        if self.automatic && self.top > 0 {
            i32::try_from(self.top).unwrap_or(manual)
        } else {
            manual
        }
    }
}

pub const LOG_INTERVAL: (u32, u32) = (1, 3600);
pub const LOG_KEEP: (u64, u64) = (3600, 1000 * 86_400);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "StoredLogSet")]
pub struct LogSet {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub interval: u32,
    pub keep_seconds: u64,
    pub values: Vec<String>,
}

impl Default for LogSet {
    fn default() -> Self {
        Self {
            id: "log".to_string(),
            // i18n: what a data log is called while it has no name
            name: trc("name", "Log"),
            active: true,
            interval: 10,
            keep_seconds: 0,
            values: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", default)]
struct StoredLogSet {
    id: String,
    name: String,
    active: bool,
    interval: u32,
    keep_seconds: Option<u64>,
    keep_days: Option<u32>,
    values: Vec<String>,
}

impl Default for StoredLogSet {
    fn default() -> Self {
        let log = LogSet::default();
        Self {
            id: log.id,
            name: log.name,
            active: log.active,
            interval: log.interval,
            keep_seconds: None,
            keep_days: None,
            values: log.values,
        }
    }
}

impl From<StoredLogSet> for LogSet {
    fn from(stored: StoredLogSet) -> Self {
        let keep_seconds = match (stored.keep_seconds, stored.keep_days) {
            (Some(seconds), _) => seconds,
            (None, Some(0)) | (None, None) => 0,
            (None, Some(days)) => (u64::from(days) * 86_400).min(LOG_KEEP.1),
        };
        Self {
            id: stored.id,
            name: stored.name,
            active: stored.active,
            interval: stored.interval,
            keep_seconds,
            values: stored.values,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogState {
    pub log: LogSet,
    pub since: Option<u64>,
    pub logged: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct ExportSet {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub path: String,
    pub memory: bool,
    pub interval: u32,
    pub format: ExportFormat,
    pub values: Vec<String>,
}

impl Default for ExportSet {
    fn default() -> Self {
        Self {
            id: "export".to_string(),
            // i18n: what a file written for other programs is called while it has no name
            name: trc("name", "Export"),
            active: true,
            path: String::new(),
            memory: false,
            interval: 10,
            format: ExportFormat::Json,
            values: Vec::new(),
        }
    }
}

impl ExportSet {
    pub fn file(&self) -> Option<PathBuf> {
        let path = self.path.trim();
        if path.is_empty() {
            return None;
        }
        if self.memory {
            let name = PathBuf::from(path).file_name()?.to_owned();
            return Some(PathBuf::from("/dev/shm").join(name));
        }
        Some(PathBuf::from(path))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportFormat {
    Xml,
    #[default]
    Json,
    Csv,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OctoChoice {
    pub selected: Option<String>,
    pub fixed: bool,
    pub needs_choice: bool,
    #[serde(default)]
    pub unsaved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fan_overrides: Vec<u8>,
}

impl OctoChoice {
    pub fn overrides_note(&self) -> String {
        if self.fan_overrides.is_empty() {
            return String::new();
        }
        let outputs = self
            .fan_overrides
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        // i18n: {0} lists the numbers of OCTO outputs that will receive fan overrides
        trf(
            "Check the wiring on outputs {0}. This computer will override their fan settings.",
            &[&outputs],
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct ServiceSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub octo: Option<String>,
    pub monitor: Monitor,
    pub modules: Modules,
    pub maintenance: bool,
    pub guard_shutdown: bool,
    pub start_delay: u32,
    pub wake_hold: u32,
    pub safe_mode: bool,
    pub audio: Audio,
    pub language: String,
    pub log_service: bool,
    pub log_outputs: bool,
    pub restart: RestartChoice,
    pub web: WebPage,
}

pub const WEB_PORT: u16 = 3184;
pub const LOWEST_WEB_PORT: u16 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct WebPage {
    pub on: bool,
    pub port: u16,
}

impl Default for WebPage {
    fn default() -> Self {
        Self {
            on: false,
            port: WEB_PORT,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RestartChoice {
    #[default]
    Ask,
    PutBack,
    Nothing,
}

impl Default for ServiceSettings {
    fn default() -> Self {
        Self {
            octo: None,
            monitor: Monitor::default(),
            modules: Modules::default(),
            maintenance: false,
            guard_shutdown: true,
            start_delay: START_DELAY,
            wake_hold: WAKE_HOLD,
            safe_mode: false,
            audio: Audio::default(),
            language: String::new(),
            log_service: true,
            log_outputs: true,
            restart: RestartChoice::Ask,
            web: WebPage::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Finish {
    #[default]
    Copper,
    Black,
    White,
}

impl Finish {
    pub const ALL: [Self; 3] = [Self::Copper, Self::Black, Self::White];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: a finish of Coldplate's icon
            Self::Copper => tr_static("Copper"),
            // i18n: a finish of Coldplate's icon
            Self::Black => tr_static("Black"),
            // i18n: a finish of Coldplate's icon
            Self::White => tr_static("White"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Copper => "copper",
            Self::Black => "black",
            Self::White => "white",
        }
    }
}

pub const START_DELAY: u32 = 5;
pub const MOST_START_DELAY: u32 = 600;
pub const WAKE_HOLD: u32 = 15;
pub const MOST_WAKE_HOLD: u32 = 600;

impl ServiceSettings {
    pub fn running(&self) -> Modules {
        if self.maintenance {
            Modules::NONE
        } else {
            self.modules
        }
    }

    #[must_use]
    pub fn in_safe_mode(mut self) -> Self {
        self.monitor = Monitor::NONE;
        self.modules = Modules::NONE;
        self.audio.enabled = false;
        self.safe_mode = true;
        self
    }
}

pub const AUDIO_BANDS: [f64; 24] = [
    18.0, 40.0, 67.0, 100.0, 135.0, 180.0, 230.0, 300.0, 365.0, 450.0, 550.0, 660.0, 800.0, 950.0,
    1100.0, 1300.0, 1500.0, 1800.0, 2200.0, 2600.0, 3000.0, 3500.0, 4000.0, 4700.0,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Audio {
    pub enabled: bool,
    pub device: String,
    pub filters: Vec<AudioFilter>,
}

impl Default for Audio {
    fn default() -> Self {
        let filter = |id, name: String, bands: (u8, u8), sensitivity| AudioFilter {
            id,
            name,
            first_band: bands.0,
            last_band: bands.1,
            sensitivity,
        };
        Self {
            enabled: false,
            device: String::new(),
            filters: vec![
                // i18n: the name of the audio analysis's filter over the lowest bands
                filter(10, trc("audio filter", "Low"), (0, 5), 65.0),
                // i18n: the name of the audio analysis's filter over the middle bands
                filter(11, trc("audio filter", "Mid"), (6, 13), 60.0),
                // i18n: the name of the audio analysis's filter over the highest bands
                filter(12, trc("audio filter", "High"), (14, 23), 60.0),
            ],
        }
    }
}

impl Audio {
    pub fn new_filter(&self, name: &str) -> AudioFilter {
        AudioFilter {
            id: self
                .filters
                .iter()
                .map(|filter| filter.id + 1)
                .max()
                .unwrap_or(10)
                .max(10),
            name: name.to_string(),
            first_band: 0,
            last_band: 23,
            sensitivity: 70.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AudioFilter {
    pub id: u32,
    pub name: String,
    pub first_band: u8,
    pub last_band: u8,
    pub sensitivity: f64,
}

impl AudioFilter {
    pub fn tidy(&mut self) {
        let top = (AUDIO_BANDS.len() - 1) as u8;
        self.first_band = self.first_band.min(top);
        self.last_band = self.last_band.clamp(self.first_band, top);
        self.sensitivity = if self.sensitivity.is_finite() {
            self.sensitivity.clamp(0.0, 100.0)
        } else {
            70.0
        };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SoundSource {
    None,
    #[default]
    Both,
    Left,
    Right,
    Filter(u32),
}

impl SoundSource {
    pub fn key(self) -> String {
        match self {
            Self::None => "none".to_string(),
            Self::Both => "both".to_string(),
            Self::Left => "left".to_string(),
            Self::Right => "right".to_string(),
            Self::Filter(id) => format!("filter{id}"),
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "none" => Self::None,
            "both" => Self::Both,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => {
                let digits = key.strip_prefix("filter")?;
                if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                Self::Filter(digits.parse().ok()?)
            }
        })
    }

    pub fn name(self, filters: &[AudioFilter]) -> String {
        match self {
            // i18n: the sound source of an LED controller: none, so the device gets no sound for it
            Self::None => tr("None"),
            // i18n: the sound source of an LED controller: the level of both channels mixed
            Self::Both => tr("Both channels"),
            // i18n: the sound source of an LED controller: the level of the left channel
            Self::Left => tr("Left channel"),
            // i18n: the sound source of an LED controller: the level of the right channel
            Self::Right => tr("Right channel"),
            Self::Filter(id) => match filters.iter().find(|filter| filter.id == id) {
                // i18n: {0} is the name of a filter of the audio analysis
                Some(filter) => trf("Filter: {0}", &[&filter.name]),
                // i18n: the sound source of an LED controller: a filter of the audio analysis that was removed; {0} is its number
                None => trf("Removed filter {0}", &[&id]),
            },
        }
    }
}

impl TryFrom<String> for SoundSource {
    type Error = String;

    fn try_from(key: String) -> Result<Self, Self::Error> {
        Self::from_key(&key).ok_or_else(|| format!("{key:?} is not a sound source"))
    }
}

impl From<SoundSource> for String {
    fn from(source: SoundSource) -> Self {
        source.key()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Modules {
    pub inputs: bool,
    pub virtual_sensors: bool,
    pub outputs: bool,
    pub profiles: bool,
    pub hotkeys: bool,
}

impl Modules {
    pub const NONE: Self = Self {
        inputs: false,
        virtual_sensors: false,
        outputs: false,
        profiles: false,
        hotkeys: false,
    };
}

impl Default for Modules {
    fn default() -> Self {
        Self {
            inputs: true,
            virtual_sensors: true,
            outputs: true,
            profiles: true,
            hotkeys: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "MonitorFile")]
pub struct Monitor {
    pub processor: bool,
    pub graphics: bool,
    pub memory: bool,
    pub drives: bool,
    pub network: bool,
    pub boards: bool,
    pub power_supplies: bool,
    pub aquaero: bool,
    pub quadro: bool,
}

impl Monitor {
    pub const NONE: Self = Self {
        processor: false,
        graphics: false,
        memory: false,
        drives: false,
        network: false,
        boards: false,
        power_supplies: false,
        aquaero: false,
        quadro: false,
    };
}

impl Default for Monitor {
    fn default() -> Self {
        Self {
            processor: true,
            graphics: true,
            memory: true,
            drives: false,
            network: false,
            boards: true,
            power_supplies: false,
            aquaero: true,
            quadro: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", default)]
struct MonitorFile {
    processor: bool,
    graphics: bool,
    memory: bool,
    drives: bool,
    network: bool,
    boards: bool,
    power_supplies: Option<bool>,
    aquaero: Option<bool>,
    quadro: Option<bool>,
}

impl Default for MonitorFile {
    fn default() -> Self {
        let monitor = Monitor::default();
        Self {
            processor: monitor.processor,
            graphics: monitor.graphics,
            memory: monitor.memory,
            drives: monitor.drives,
            network: monitor.network,
            boards: monitor.boards,
            power_supplies: None,
            aquaero: None,
            quadro: None,
        }
    }
}

impl From<MonitorFile> for Monitor {
    fn from(file: MonitorFile) -> Self {
        let power_supplies = file.power_supplies.unwrap_or(file.boards);
        let aquaero = file.aquaero.unwrap_or(file.boards);
        let quadro = file.quadro.unwrap_or(file.boards);
        Self {
            processor: file.processor,
            graphics: file.graphics,
            memory: file.memory,
            drives: file.drives,
            network: file.network,
            boards: file.boards,
            power_supplies,
            aquaero,
            quadro,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogSeries {
    pub value: String,
    pub start: u64,
    pub step: u64,
    pub values: Vec<Option<f32>>,
    #[serde(default)]
    pub rows: Vec<bool>,
}

fn one() -> f64 {
    1.0
}

fn octo() -> String {
    "OCTO".to_string()
}

pub const FAN_PROGRAMS: [&str; 4] = ["coolercontrold", "fan2go", "fancontrol", "liquidctl"];

pub fn short_hash(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash: u32, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

pub fn is_pump(mark: Option<bool>, name: &str) -> bool {
    mark.unwrap_or_else(|| name.to_lowercase().contains("pump"))
}

pub fn newer_settings_text(folder: &std::path::Path) -> String {
    // i18n: {0} is a folder
    trf(
        "The settings come from a newer Coldplate. This version keeps only what it knows; \
         the newer settings are kept unchanged in {0}.",
        &[&folder.display()],
    )
}

pub fn newer_settings_uncopied_text(
    folder: &std::path::Path,
    error: &dyn std::fmt::Display,
) -> String {
    // i18n: {0} is a folder, {1} what the system said went wrong
    trf(
        "The settings come from a newer Coldplate, and no copy of them can be kept in {0}: {1}. \
         They are not saved until one can be.",
        &[&folder.display(), error],
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyFloor {
    pub profile: u8,
    pub fan: u8,
    pub lowest: i32,
    pub kept: i32,
    pub pump: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PumpFloor {
    pub fan: u8,
    pub lowest: i32,
    pub kept: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ChangedNotice {
    pub restarted: bool,
    pub profile: u8,
    pub differences: u32,
    #[serde(default)]
    pub pumps: Vec<PumpFloor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<(u16, u16)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownNotice {
    pub serial: String,
    pub notice: ChangedNotice,
}

impl ChangedNotice {
    pub fn text(&self, name: &dyn Fn(u8) -> String) -> String {
        let count = self.differences as usize;
        let mut text = if self.restarted {
            // i18n: {0} is the number of a device profile, {n} how many settings differ from it
            trn(
                "The OCTO restarted and came up with other settings than profile {0}: {n} setting differs.",
                "The OCTO restarted and came up with other settings than profile {0}: {n} settings differ.",
                count,
                &[&self.profile],
            )
        } else {
            // i18n: {0} is the number of a device profile, {n} how many settings differ from it
            trn(
                "Something other than Coldplate gave the OCTO other settings than profile {0}: {n} setting differs.",
                "Something other than Coldplate gave the OCTO other settings than profile {0}: {n} settings differ.",
                count,
                &[&self.profile],
            )
        };
        if let Some((from, to)) = self.firmware {
            text.push(' ');
            // i18n: {0} and {1} are firmware version numbers
            text.push_str(&trf("Its firmware changed from {0} to {1}.", &[&from, &to]));
        }
        for pump in &self.pumps {
            text.push(' ');
            // i18n: {0} is the name of a pump output, {1} and {2} powers in percent, {3} the number of a device profile
            text.push_str(&trf(
                "With them {0} can run at {1} %, below the {2} % that profile {3} keeps it at.",
                &[
                    &name(pump.fan),
                    &percent(pump.lowest),
                    &percent(pump.kept),
                    &self.profile,
                ],
            ));
        }
        text
    }
}

fn percent(hundredths: i32) -> String {
    let text = format!("{:.2}", f64::from(hundredths) / 100.0);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    #[serde(default = "octo")]
    pub name: String,
    pub serial: String,
    pub firmware: u16,
    pub hardware: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensorScaling {
    pub scale: f64,
    pub offset: f64,
}

impl SensorScaling {
    pub const NONE: Self = Self {
        scale: 1.0,
        offset: 0.0,
    };

    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}

impl Default for SensorScaling {
    fn default() -> Self {
        Self::NONE
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct LinuxSensors {
    pub chip: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub usb_problem: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub port: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AquaeroStatus {
    pub structure: u16,
    pub firmware: u16,
    pub hardware: u16,
}

impl From<coldplate_proto::aquaero::Status> for AquaeroStatus {
    fn from(status: coldplate_proto::aquaero::Status) -> Self {
        Self {
            structure: status.structure,
            firmware: status.firmware,
            hardware: status.hardware,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SeenDevice {
    pub product: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub usb_port: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub serial: String,
    pub supported: bool,
    #[serde(default)]
    pub kernel_driver: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hwmon: Option<LinuxSensors>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquaero: Option<AquaeroStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquaero_monitor: Option<AquaeroStatus>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aquaero_read_only: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub aquaero_source: String,
    #[serde(default)]
    pub unreachable: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reading: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feed_problem: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quadro_target: Option<quadro::Target>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leak_feed: Option<leakshield::Feed>,
}

impl SeenDevice {
    pub fn reading_problem(&self) -> &str {
        if self.aquaero_monitor.is_some() {
            ""
        } else {
            &self.reading
        }
    }

    pub fn legacy(product: u16, name: &str, port: &str) -> Option<Self> {
        let model = coldplate_proto::devices::legacy(product, name)?;
        Some(Self {
            product,
            name: coldplate_proto::devices::shown_name(product, name),
            kind: i18n::tr(model.kind),
            usb_port: port.into(),
            serial: String::new(),
            supported: false,
            kernel_driver: false,
            hwmon: None,
            aquaero_monitor: None,
            aquaero_read_only: false,
            aquaero_source: String::new(),
            aquaero: None,
            unreachable: false,
            reading: String::new(),
            feed_problem: String::new(),
            quadro_target: None,
            leak_feed: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSensorInfo {
    pub id: String,
    pub name: String,
    pub unit: Unit,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Unit {
    #[default]
    Celsius,
    Percent,
    Rpm,
    Watt,
    Volt,
    Megahertz,
    Megabyte,
    Number,
    Ampere,
    LitrePerHour,
    Second,
    MegabytePerSecond,
    Rational,
    Fahrenheit,
    Kelvin,
    LitrePerMinute,
    GallonPerHour,
    GallonPerMinute,
    FramesPerSecond,
    Milliampere,
    Millivolt,
    Milliwatt,
    Kilowatt,
    Hertz,
    Kilohertz,
    Gigahertz,
    Millisecond,
    Minute,
    Hour,
    Day,
    Millibar,
    Bar,
    Times,
    Gigabyte,
}

impl Unit {
    pub const ALL: [Self; 34] = [
        Self::Number,
        Self::Rational,
        Self::Celsius,
        Self::Fahrenheit,
        Self::Kelvin,
        Self::LitrePerHour,
        Self::LitrePerMinute,
        Self::GallonPerHour,
        Self::GallonPerMinute,
        Self::Rpm,
        Self::Percent,
        Self::FramesPerSecond,
        Self::Milliampere,
        Self::Ampere,
        Self::Millivolt,
        Self::Volt,
        Self::Milliwatt,
        Self::Watt,
        Self::Kilowatt,
        Self::Hertz,
        Self::Kilohertz,
        Self::Megahertz,
        Self::Gigahertz,
        Self::Millisecond,
        Self::Second,
        Self::Minute,
        Self::Hour,
        Self::Day,
        Self::Millibar,
        Self::Bar,
        Self::Times,
        Self::Megabyte,
        Self::Gigabyte,
        Self::MegabytePerSecond,
    ];

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Celsius => "°C",
            Self::Percent => "%",
            Self::Rpm => "rpm",
            Self::Watt => "W",
            Self::Volt => "V",
            Self::Megahertz => "MHz",
            Self::Megabyte => "MiB",
            Self::Number | Self::Rational => "",
            Self::Ampere => "A",
            Self::LitrePerHour => "l/h",
            Self::Second => "s",
            Self::MegabytePerSecond => "MB/s",
            Self::Fahrenheit => "°F",
            Self::Kelvin => "K",
            Self::LitrePerMinute => "l/m",
            Self::GallonPerHour => "g/h",
            Self::GallonPerMinute => "g/m",
            Self::FramesPerSecond => "fps",
            Self::Milliampere => "mA",
            Self::Millivolt => "mV",
            Self::Milliwatt => "mW",
            Self::Kilowatt => "kW",
            Self::Hertz => "Hz",
            Self::Kilohertz => "kHz",
            Self::Gigahertz => "GHz",
            Self::Millisecond => "ms",
            Self::Minute => "m",
            Self::Hour => "h",
            Self::Day => "d",
            Self::Millibar => "mbar",
            Self::Bar => "bar",
            Self::Times => "x",
            Self::Gigabyte => "GiB",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            // i18n: a unit to choose for a value: a whole number without a unit
            Self::Number => tr_static("integer"),
            // i18n: a unit to choose for a value: a number with decimals and no unit
            Self::Rational => tr_static("rational number"),
            other => other.symbol(),
        }
    }

    pub fn presentation(self) -> (usize, f64) {
        match self {
            Self::Celsius | Self::Kelvin => (1, 100.0),
            Self::Fahrenheit => (1, 200.0),
            Self::Percent => (0, 100.0),
            Self::Rpm => (0, 3000.0),
            Self::Watt => (1, 500.0),
            Self::Volt => (2, 13.0),
            Self::Megahertz => (0, 6000.0),
            Self::Megabyte => (0, 65536.0),
            Self::Number => (0, 10.0),
            Self::Rational | Self::Times => (2, 10.0),
            Self::Ampere => (2, 10.0),
            Self::LitrePerHour => (1, 300.0),
            Self::LitrePerMinute | Self::GallonPerMinute => (2, 5.0),
            Self::GallonPerHour => (1, 100.0),
            Self::Second | Self::Minute => (0, 3600.0),
            Self::MegabytePerSecond => (1, 100.0),
            Self::FramesPerSecond => (0, 240.0),
            Self::Milliampere
            | Self::Millivolt
            | Self::Milliwatt
            | Self::Millisecond
            | Self::Millibar => (0, 1000.0),
            Self::Kilowatt | Self::Bar => (2, 2.0),
            Self::Hertz | Self::Kilohertz => (0, 1000.0),
            Self::Gigahertz => (2, 6.0),
            Self::Hour => (1, 24.0),
            Self::Day => (1, 31.0),
            Self::Gigabyte => (1, 64.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    pub time: u64,
    pub report: Option<String>,
    pub host: Vec<Option<i64>>,
}

pub fn socket_path() -> Option<PathBuf> {
    if let Some(path) = chosen_socket() {
        return Some(PathBuf::from(path));
    }
    let runtime = folders::runtime()?;
    Some(match env::var_os("FLATPAK_ID") {
        Some(id) => runtime.join("app").join(id).join("engine.sock"),
        None => runtime.join("coldplate").join("engine.sock"),
    })
}

pub const APP_ID: &str = "io.github.sknowledge1.Coldplate";

fn chosen_socket() -> Option<std::ffi::OsString> {
    env::var_os("COLDPLATE_SOCKET").filter(|path| !path.is_empty())
}

pub fn socket_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = socket_path().into_iter().collect();
    if chosen_socket().is_none()
        && let Some(runtime) = folders::runtime()
    {
        let packaged = runtime.join("app").join(APP_ID).join("engine.sock");
        if !paths.contains(&packaged) {
            paths.push(packaged);
        }
    }
    paths
}

pub fn connect() -> Option<UnixStream> {
    socket_paths()
        .into_iter()
        .find_map(|path| UnixStream::connect(path).ok())
}

pub fn write_message<T: Serialize>(mut writer: impl Write, message: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

pub const MOST_REQUEST_LINE: u64 = 4 * 1024 * 1024;
pub const MOST_EVENT_LINE: u64 = 64 * 1024 * 1024;

pub fn read_message<T: DeserializeOwned>(
    mut reader: impl BufRead,
    most: u64,
) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    if reader
        .by_ref()
        .take(most.saturating_add(1))
        .read_until(b'\n', &mut line)?
        == 0
    {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') && line.len() as u64 > most {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "the line is too long",
        ));
    }
    serde_json::from_slice(&line)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut text = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            text.push(DIGITS[usize::from(byte >> 4)] as char);
            text.push(DIGITS[usize::from(byte & 0x0F)] as char);
        }
        text
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        if !text.len().is_multiple_of(2) {
            return None;
        }
        text.as_bytes()
            .chunks(2)
            .map(|pair| {
                let high = (pair[0] as char).to_digit(16)?;
                let low = (pair[1] as char).to_digit(16)?;
                Some((high << 4 | low) as u8)
            })
            .collect()
    }
}

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Self; 4] = [Self::Top, Self::Bottom, Self::Left, Self::Right];
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub struct ScreenArea {
    pub edge: Edge,
    pub start: u16,
    pub end: u16,
    pub depth: u16,
    pub brightness: u16,
    pub reverse: bool,
}

impl Default for ScreenArea {
    fn default() -> Self {
        Self {
            edge: Edge::Top,
            start: 0,
            end: 1000,
            depth: 150,
            brightness: 1000,
            reverse: false,
        }
    }
}

impl ScreenArea {
    pub fn valid(&self) -> bool {
        self.start < self.end
            && self.end <= 1000
            && (10..=500).contains(&self.depth)
            && (10..=1000).contains(&self.brightness)
    }
}
