enum Request {
    Subscribe,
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
    ExportLogCsv {
        log: String,
        from: u64,
        to: u64,
        path: PathBuf,
        columns: Vec<logfile::CsvColumn>,
        time: logfile::CsvTime,
    },
    ExportLogData {
        #[serde(default)]
        time: logfile::CsvTime,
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
        #[serde(default)]
        protocol: u32,
    },
    ExportChart {
        path: PathBuf,
        format: logfile::LogFile,
        name: String,
        layout: logfile::Layout,
        /// How a CSV in Coldplate's own layout writes the time.
        time: logfile::CsvTime,
        /// Whether a CSV in the other layout writes 12,5 instead of 12.5.
        comma: bool,
        series: Vec<logfile::ChartSeries>,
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
        #[serde(default)]
        protocol: u32,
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
        #[serde(default)]
        protocol: u32,
    },
    SetActions {
        actions: Vec<OutputAction>,
        #[serde(default)]
        protocol: u32,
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
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ask: bool,
    },
    SetHotkeys {
        hotkeys: Vec<Hotkey>,
    },
    RenameOverviewPage {
        from: String,
        to: String,
    },
    PressHotkey {
        hotkey: String,
    },
    BindHotkeys,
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
    ResetHomeAssistantInput {
        id: String,
    },
    NewHomeAssistantKey,
    HomeAssistantPairing,
    Quit,
}

enum Event {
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
    SettingsWritten {
        serial: String,
        query: u32,
    },
    ReadAgain {
        serial: String,
    },
    DeviceProblem {
        message: String,
        #[serde(default)]
        kind: ProblemKind,
    },
    Sample(Sample),
    History {
        samples: Vec<Sample>,
    },
    HostSensors {
        sensors: Vec<HostSensorInfo>,
    },
    Logs {
        #[serde(default)]
        csv: bool,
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
        #[serde(default)]
        trim: f64,
        #[serde(default)]
        back: Vec<Option<i32>>,
        #[serde(default)]
        apart: Vec<bool>,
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
