#![forbid(unsafe_code)]
#![warn(clippy::unwrap_used, clippy::expect_used)]

pub mod access;
pub mod aquaero;
pub mod aquastream_xt;
pub mod assistant;
mod audio;
pub mod boot;
mod choice;
pub mod collector;
pub mod curve;
pub mod d5next;
pub mod farbwerk;
pub mod folders;
pub mod graph;
pub mod hex;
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
pub mod service_start;
pub mod settings;
pub mod state;
pub mod taking;
pub mod telemetry;
pub mod udev;
mod unit_field;
pub mod values;

use std::collections::BTreeMap;
use std::env;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use audio::{AUDIO_BANDS, Audio, AudioFilter, SoundSource};
pub use choice::{OctoChoice, OctoRemoval, OverrideReset, Unfed};
use i18n::{tr_static, trc, trf, trn};
pub use play::{
    AccountKind, Accounts, Action, AskedPage, AutoRule, Category, Compare, ControlKind, Deed,
    FanOverride, GlobalProfile, GlobalProfileStatus, GlobalProfiles, HomeAssistant, Hotkey,
    InputControl, InputValue, MailAccount, MqttAccount, OutputAction, Payload, Power, Press,
    ProcessNeed, RuleCondition, Security, VirtualSensor, WhenNone,
};

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

pub const PROTOCOL: u32 = 83;
pub const PAGE_RENAME_SINCE: u32 = 82;
pub const AUTOMATION_VALUES_SINCE: u32 = 81;
pub const CHANGED_NOTICE_SINCE: u32 = 54;
pub const SPEED_SCALES_SINCE: u32 = 16;
pub const HOME_CONTROL_SINCE: u32 = 7;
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
    #[serde(skip_serializing_if = "logfile::Layout::is_own")]
    pub layout: logfile::Layout,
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
            layout: logfile::Layout::Coldplate,
            values: Vec::new(),
        }
    }
}

impl ExportSet {
    /// The ID of an export begins with this until its type is chosen.
    pub const UNTYPED: &str = "untyped";

    pub fn typed(&self) -> bool {
        !self.id.starts_with(Self::UNTYPED)
    }

    pub fn file(&self) -> Option<PathBuf> {
        let path = self.path.trim();
        if path.is_empty() || !self.typed() {
            return None;
        }
        if self.memory {
            let name = PathBuf::from(path).file_name()?.to_owned();
            return Some(PathBuf::from("/dev/shm").join(name));
        }
        Some(PathBuf::from(path))
    }

    pub fn shares_file(&self, other: &Self) -> bool {
        self.active && other.active && self.file().is_some_and(|file| other.file() == Some(file))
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct ServiceSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub octo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aquaero: Option<String>,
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
            aquaero: None,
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

pub const START_DELAY: u32 = 0;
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
    /// Minimum, maximum and mean of the original readings in the requested range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statistics: Option<[f64; 3]>,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lowers: Vec<PumpFloor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tops: Vec<PumpFloor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownNotice {
    pub serial: String,
    pub notice: ChangedNotice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ReplacedSettings {
    pub profile: u8,
    pub report: String,
}

impl ChangedNotice {
    pub fn is_shown_as(&self, shown: &Self) -> bool {
        let older = Self {
            last: false,
            lowers: Vec::new(),
            tops: Vec::new(),
            ..self.clone()
        };
        *self == *shown || older == *shown
    }

    pub fn text(&self, name: &dyn Fn(u8) -> String) -> String {
        let count = self.differences as usize;
        let mut text = if self.last && self.restarted {
            // i18n: {n} is how many settings of the device differ from the ones before
            trn(
                "The OCTO restarted and came up with other settings than before: {n} setting differs.",
                "The OCTO restarted and came up with other settings than before: {n} settings differ.",
                count,
                &[],
            )
        } else if self.last {
            // i18n: {n} is how many settings of the device differ from the ones before
            trn(
                "Something other than Coldplate changed {n} setting of the OCTO.",
                "Something other than Coldplate changed {n} settings of the OCTO.",
                count,
                &[],
            )
        } else if self.restarted {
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
            if self.last {
                // i18n: {0} is the name of a pump output, {1} and {2} powers in percent
                text.push_str(&trf(
                    "With them {0} can run at {1} %, before it kept at least {2} %.",
                    &[&name(pump.fan), &percent(pump.lowest), &percent(pump.kept)],
                ));
                continue;
            }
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
        for line in top_lines(&self.tops, name) {
            text.push(' ');
            text.push_str(&line);
        }
        for pump in &self.lowers {
            text.push(' ');
            // i18n: a warning before old settings are written back; {0} is the name of a pump output, {1} and {2} powers in percent
            text.push_str(&trf(
                "Putting the old ones back lets {0} go down to {1} %. Now it keeps at least {2} %.",
                &[&name(pump.fan), &percent(pump.lowest), &percent(pump.kept)],
            ));
        }
        text
    }
}

pub fn top_lines(tops: &[PumpFloor], name: &dyn Fn(u8) -> String) -> Vec<String> {
    tops.iter()
        .map(|pump| {
            // i18n: a warning before old settings are written back; {0} is the name of a pump output, {1} and {2} powers in percent
            trf(
                "With the old ones {0} reaches at most {1} %. Now it can reach {2} %.",
                &[&name(pump.fan), &percent(pump.lowest), &percent(pump.kept)],
            )
        })
        .collect()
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Aquaero4Aquabus {
    pub pumps: [bool; 2],
    pub tubemeter: bool,
    pub multiswitches: [bool; 2],
    pub unknown: bool,
    pub transmission_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Aquaero4FlowSettings {
    pub impulses: u16,
    pub unknown_bits: u16,
    pub second_impulses: Option<u16>,
    pub check_power: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Aquaero4Status {
    pub settings_mark: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_settings: Option<Aquaero4FlowSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aquabus: Option<Aquaero4Aquabus>,
    pub firmware: String,
    pub hardware: String,
    pub connected: Vec<u8>,
    pub sensors: Vec<String>,
    pub flow: String,
    pub fans: Vec<String>,
    pub flow_unit_unconfirmed: bool,
    pub fan_4_measures_flow: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heat: Option<[Option<Aquaero4Heat>; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controllers: Option<Aquaero4Controllers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alarms: Option<Aquaero4Alarms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timer: Option<Aquaero4Timer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Aquaero4Heat {
    pub cold: u8,
    pub warm: u8,
    pub second_flow: bool,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Aquaero4Timer {
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub difference_minutes: i64,
    pub relay_on: bool,
    pub times: [[u8; 5]; 4],
    pub device_control: u8,
}

impl Aquaero4Status {
    pub fn with_timer(status: &coldplate_proto::aquaero4::Status, difference_minutes: i64) -> Self {
        Self {
            timer: Some(Aquaero4Timer {
                weekday: status.clock.weekday,
                hour: status.clock.hour,
                minute: status.clock.minute,
                difference_minutes,
                relay_on: status.relay & 1 != 0,
                times: status.switch_times.map(|t| t.fields()),
                device_control: status.device_control,
            }),
            ..status.into()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Aquaero4Alarms {
    pub switches: u16,
    pub word: u16,
    pub temperatures: [Option<u16>; 6],
    pub has_limit: [bool; 4],
    pub shutdown_delay: u8,
    pub relay_seconds: u8,
    pub stored: [[u8; 6]; 5],
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Aquaero4Controllers {
    pub fans: Vec<Aquaero4Fan>,
    pub sensors: Vec<Aquaero4Sensor>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Aquaero4Fan {
    pub mode: u16,
    pub sensors: [Option<u8>; 2],
    pub fixed_rpm: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Aquaero4Sensor {
    pub start_decidegrees: u16,
    pub full_power_decidegrees: u16,
    pub target_decidegrees: u16,
    pub hysteresis: u8,
    pub delay: u8,
    pub factor: u8,
}

impl From<&coldplate_proto::aquaero4::Status> for Aquaero4Controllers {
    fn from(status: &coldplate_proto::aquaero4::Status) -> Self {
        Self {
            fans: status
                .fans
                .iter()
                .map(|fan| Aquaero4Fan {
                    mode: fan.mode,
                    sensors: fan.sensors,
                    fixed_rpm: fan.fixed_rpm,
                })
                .collect(),
            sensors: status
                .sensors
                .iter()
                .map(|sensor| Aquaero4Sensor {
                    start_decidegrees: sensor.controller.start_decidegrees,
                    full_power_decidegrees: sensor.controller.full_power_decidegrees,
                    target_decidegrees: sensor.controller.target_decidegrees,
                    hysteresis: sensor.controller.hysteresis,
                    delay: sensor.controller.delay,
                    factor: sensor.controller.factor,
                })
                .collect(),
        }
    }
}

impl From<&coldplate_proto::aquaero4::Status> for Aquaero4Status {
    fn from(status: &coldplate_proto::aquaero4::Status) -> Self {
        use coldplate_proto::aquaero4::{FLOW_INPUT_FAN, Temperature, revision};

        Self {
            settings_mark: status.settings_mark,
            flow_settings: Some(Aquaero4FlowSettings {
                impulses: status.flow_impulses,
                unknown_bits: status.unknown_flow_bits(),
                second_impulses: status
                    .fan_4_measures_flow()
                    .then_some(status.fans[FLOW_INPUT_FAN].pulses),
                check_power: status.second_flow_needs_power_check(),
            }),
            profile: Some(status.profile),
            aquabus: Some(Aquaero4Aquabus {
                pumps: status.aquabus.pumps.map(|pump| pump.is_some()),
                tubemeter: status.aquabus.level_mm.is_some(),
                multiswitches: status.aquabus.multiswitches,
                unknown: status.aquabus.unknown,
                transmission_error: false,
            }),
            firmware: revision(status.firmware),
            hardware: revision(status.hardware),
            connected: (1..)
                .zip(&status.sensors)
                .filter(|(_, sensor)| sensor.temperature != Temperature::NotConnected)
                .map(|(number, _)| number)
                .collect(),
            sensors: status.sensors.iter().map(|s| s.name.clone()).collect(),
            flow: status.flow_name.clone(),
            fans: status.fans.iter().map(|fan| fan.name.clone()).collect(),
            flow_unit_unconfirmed: status.flow_unit_unconfirmed(),
            fan_4_measures_flow: status.fan_4_measures_flow(),
            heat: Some(std::array::from_fn(|n| {
                let inputs = status.heat_inputs[n]?;
                Some(Aquaero4Heat {
                    cold: inputs.cold,
                    warm: inputs.warm,
                    second_flow: inputs.second_flow,
                    available: status.measured_heat(n).is_some(),
                })
            })),
            controllers: Some(status.into()),
            timer: None,
            alarms: Some(Aquaero4Alarms {
                switches: status.alarms.switches,
                word: status.alarms.word(),
                temperatures: status.sensors.each_ref().map(|s| s.alarm_decidegrees),
                has_limit: [
                    status.alarms.flow_limits[0] != 0,
                    status.alarms.flow_limits[1] != 0,
                    status.alarms.level_limit != 0,
                    status.alarms.wave_limit != 0,
                ],
                shutdown_delay: status.alarms.shutdown_delay,
                relay_seconds: status.alarms.relay_seconds,
                stored: status.alarms.stored,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aquaero4Rename {
    pub sensor: usize,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Aquaero4Change {
    Rename(Vec<Aquaero4Rename>),
    Restore,
    Save,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aquaero4Edit {
    pub read: u32,
    pub change: Aquaero4Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Aquaero4Outcome {
    SaveSent,
    Changed,
    NotChanged,
    Unconfirmed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Aquaero4Names {
    pub sensors: Vec<String>,
    pub previous: Vec<Aquaero4Rename>,
    pub lost: Vec<Aquaero4Rename>,
    pub unsaved: bool,
    pub save_unsure: bool,
    pub settings_mark: u64,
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
    /// The active profile of an aquaero, counted from 1. After a change its settings are others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquaero_profile: Option<u8>,
    /// The alarm level an aquaero reports. None from a service that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquaero_alarm: Option<u8>,
    #[serde(default)]
    pub unreachable: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reading: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub feed_problem: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub software_sent: Vec<Option<aquaero::Sent>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quadro_target: Option<quadro::Target>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leak_feed: Option<leakshield::Feed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquaero4: Option<Aquaero4Status>,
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
            aquaero_profile: None,
            aquaero_alarm: None,
            aquaero: None,
            unreachable: false,
            reading: String::new(),
            feed_problem: String::new(),
            software_sent: Vec::new(),
            quadro_target: None,
            leak_feed: None,
            aquaero4: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostSensorInfo {
    pub id: String,
    pub name: String,
    #[serde(flatten, with = "unit_field")]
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
    // Versions up to 0.11.1 stop at a unit they do not know. They read these as a
    // plain number, and `unit_field` keeps the name beside it.
    #[serde(rename(serialize = "rational"))]
    MegabyteDecimal,
    #[serde(rename(serialize = "rational"))]
    GigabyteDecimal,
    #[serde(rename(serialize = "rational"))]
    Terabyte,
    #[serde(rename(serialize = "rational"))]
    KilobytePerSecond,
    #[serde(rename(serialize = "rational"))]
    RelativeHumidity,
    #[serde(rename(serialize = "rational"))]
    Ohm,
    #[serde(rename(serialize = "rational"))]
    Kilohm,
    #[serde(rename(serialize = "rational"))]
    Megohm,
    #[serde(rename(serialize = "rational"))]
    Millimetre,
    #[serde(rename(serialize = "rational"))]
    Centimetre,
    #[serde(rename(serialize = "rational"))]
    Metre,
    #[serde(rename(serialize = "rational"))]
    Kilometre,
    #[serde(rename(serialize = "rational"))]
    Litre,
    #[serde(rename(serialize = "rational"))]
    MicrosiemensPerCentimetre,
}

impl Unit {
    pub const ALL: [Self; 48] = [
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
        Self::MegabyteDecimal,
        Self::GigabyteDecimal,
        Self::Terabyte,
        Self::Megabyte,
        Self::Gigabyte,
        Self::MegabytePerSecond,
        Self::KilobytePerSecond,
        Self::RelativeHumidity,
        Self::Ohm,
        Self::Kilohm,
        Self::Megohm,
        Self::Millimetre,
        Self::Centimetre,
        Self::Metre,
        Self::Kilometre,
        Self::Litre,
        Self::MicrosiemensPerCentimetre,
    ];

    /// The units Home Assistant can send. It learns them by name.
    pub fn from_home_assistant() -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(|unit| unit.newer_name().is_none())
    }

    /// The name of a unit that versions up to 0.11.1 do not know.
    pub fn newer_name(self) -> Option<&'static str> {
        Some(match self {
            Self::MegabyteDecimal => "megabyte-decimal",
            Self::GigabyteDecimal => "gigabyte-decimal",
            Self::Terabyte => "terabyte",
            Self::KilobytePerSecond => "kilobyte-per-second",
            Self::RelativeHumidity => "relative-humidity",
            Self::Ohm => "ohm",
            Self::Kilohm => "kilohm",
            Self::Megohm => "megohm",
            Self::Millimetre => "millimetre",
            Self::Centimetre => "centimetre",
            Self::Metre => "metre",
            Self::Kilometre => "kilometre",
            Self::Litre => "litre",
            Self::MicrosiemensPerCentimetre => "microsiemens-per-centimetre",
            _ => return None,
        })
    }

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
            Self::MegabyteDecimal => "MB",
            Self::GigabyteDecimal => "GB",
            Self::Terabyte => "TB",
            Self::KilobytePerSecond => "kB/s",
            Self::RelativeHumidity => "%Rh",
            Self::Ohm => "Ohm",
            Self::Kilohm => "kOhm",
            Self::Megohm => "MOhm",
            Self::Millimetre => "mm",
            Self::Centimetre => "cm",
            Self::Metre => "m",
            Self::Kilometre => "km",
            Self::Litre => "l",
            Self::MicrosiemensPerCentimetre => "µS/cm",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            // i18n: a unit to choose for a value: a whole number without a unit
            Self::Number => tr_static("integer"),
            // i18n: a unit to choose for a value: a number with decimals and no unit
            Self::Rational => tr_static("rational number"),
            // i18n: a unit to choose for a value: a length of one metre; "m" alone is the minute
            Self::Metre => tr_static("metre"),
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
            Self::Megabyte | Self::MegabyteDecimal => (0, 65536.0),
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
            Self::Gigabyte | Self::GigabyteDecimal => (1, 64.0),
            Self::Terabyte | Self::Megohm | Self::Metre | Self::Litre => (2, 10.0),
            Self::KilobytePerSecond
            | Self::Ohm
            | Self::Millimetre
            | Self::MicrosiemensPerCentimetre => (0, 1000.0),
            Self::RelativeHumidity | Self::Kilohm | Self::Centimetre | Self::Kilometre => {
                (1, 100.0)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sample {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub octo_save_pending: bool,
    pub time: u64,
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<(usize, Unit)>,
    pub host: Vec<Option<i64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fine: BTreeMap<String, i64>,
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

#[cfg(test)]
mod aquaero4_tests {
    use coldplate_proto::aquaero4::{Status, made_up, timer};

    use super::*;

    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(rename_all = "kebab-case", default)]
    struct OlderStatus {
        firmware: String,
        hardware: String,
        connected: Vec<u8>,
        sensors: Vec<String>,
        flow: String,
        fans: Vec<String>,
        flow_unit_unconfirmed: bool,
        fan_4_measures_flow: bool,
    }

    fn status(change: impl Fn(&mut [u8])) -> Aquaero4Status {
        let mut report = made_up(12345 << 16 | 1);
        change(&mut report);
        Aquaero4Status::with_timer(&Status::parse(&report).unwrap(), -12)
    }

    #[test]
    fn an_older_service_cannot_report_an_empty_aquabus() {
        let mut sent = serde_json::to_value(status(|_| {})).unwrap();
        assert!(sent.as_object_mut().unwrap().remove("aquabus").is_some());
        let received: Aquaero4Status = serde_json::from_value(sent).unwrap();
        assert!(received.aquabus.is_none());
        assert!(received.timer.is_some());
    }

    #[test]
    fn an_older_window_and_an_older_service_both_stay_readable() {
        let now = status(|_| {});
        let mut sent = serde_json::to_value(&now).unwrap();
        let older: OlderStatus = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!(older.fans, now.fans);
        assert_eq!(older.connected, now.connected);
        assert!(sent.as_object_mut().unwrap().remove("timer").is_some());
        let previous: Aquaero4Status = serde_json::from_value(sent.clone()).unwrap();
        assert!(previous.timer.is_none());
        assert_eq!(previous.flow_settings, now.flow_settings);
        assert_eq!(previous.aquabus, now.aquabus);
        assert_eq!(previous.alarms, now.alarms);
        assert_eq!(previous.controllers, now.controllers);
        assert_eq!(previous.profile, now.profile);
        for added in [
            "controllers",
            "alarms",
            "settings-mark",
            "profile",
            "flow-settings",
        ] {
            assert!(sent.as_object_mut().unwrap().remove(added).is_some());
        }
        let received: Aquaero4Status = serde_json::from_value(sent).unwrap();
        assert_eq!(
            received,
            Aquaero4Status {
                controllers: None,
                alarms: None,
                timer: None,
                flow_settings: None,
                settings_mark: 0,
                profile: None,
                ..now
            }
        );
    }

    #[test]
    fn heat_inputs_are_optional_and_independent_of_the_timer() {
        let now = status(|report| {
            report[0x0B4] = 0x23;
            report[0x0B5] = 2;
        });
        let mut sent = serde_json::to_value(&now).unwrap();
        let received: Aquaero4Status = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!(
            received.heat,
            Some([
                None,
                Some(Aquaero4Heat {
                    cold: 3,
                    warm: 2,
                    second_flow: true,
                    available: false,
                }),
            ])
        );
        assert!(sent.as_object_mut().unwrap().remove("heat").is_some());
        let older: Aquaero4Status = serde_json::from_value(sent).unwrap();
        assert_eq!(older, Aquaero4Status { heat: None, ..now });
    }

    #[test]
    fn the_menu_shows_both_on_times_before_both_off_times() {
        let page = status(|report| {
            report[0x175] = 1;
            report[0x117..0x11C].copy_from_slice(&[21, 30, 0, 7, 255]);
            report[0x11C..0x121].copy_from_slice(&[23, 0, 1, 9, 1]);
            report[0x121..0x126].copy_from_slice(&[7, 15, 2, 8, 10]);
        });
        let timer = page.timer.unwrap();
        assert_eq!(timer::keys(timer.device_control), "Locked");
        let rows = timer::rows(timer.times);
        let shown: Vec<_> = rows
            .iter()
            .map(|row| (row.name.as_str(), row.when.as_str(), row.duration.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Switch on 1", "Monday to Friday 07:15:02", "10 s"),
                ("Switch on 2", "Not used", ""),
                ("Switch off 1", "Every day 21:30:00", "Permanently"),
                ("Switch off 2", "Saturday and Sunday 23:00:01", "1 s"),
            ]
        );
        assert!(timer::rows(status(|_| {}).timer.unwrap().times).is_empty());
    }

    #[test]
    fn a_disconnected_sensor_keeps_its_alarm_limit_and_the_shutdown_times() {
        let page = status(|report| {
            report[0x0A9..0x0AB].copy_from_slice(&425u16.to_be_bytes());
            report[0x0B7] = 10;
            report[0x0D6] = 1;
            report[0x116] = 180;
            report[0x12D] = 255;
            report[0x1D8..0x1DA].copy_from_slice(&0x8010u16.to_be_bytes());
        });
        assert!(!page.connected.contains(&5));
        let alarms = page.alarms.unwrap();
        assert_eq!(
            alarms.temperatures,
            [None, None, None, None, Some(425), None]
        );
        assert_eq!(alarms.has_limit, [false, true, true, false]);
        assert_eq!(alarms.word, 16);
        assert_eq!((alarms.shutdown_delay, alarms.relay_seconds), (180, 255));
    }

    #[test]
    fn a_service_without_flow_settings_keeps_the_timer_and_sensor_names() {
        let now = status(|_| {});
        let mut sent = serde_json::to_value(&now).unwrap();
        let fields = sent.as_object_mut().unwrap();
        assert!(fields.remove("flow-settings").is_some());
        let received: Aquaero4Status = serde_json::from_value(sent).unwrap();
        assert_eq!(
            received,
            Aquaero4Status {
                flow_settings: None,
                ..now
            }
        );
    }

    #[test]
    fn flow_settings_follow_the_display_unit_and_the_role_of_fan_four() {
        for mode in [0u16, 1, 2, 3, 4, 0x8000, 0x8003] {
            let page = status(|report| {
                report[0x021..0x02C].copy_from_slice(b"Second loop");
                report[0x02C..0x037].copy_from_slice(b"First meter");
                report[0x08D..0x091].copy_from_slice(&[0x01, 0xFD, 0x02, 0x26]);
                report[0x0D2..0x0D4].copy_from_slice(&mode.to_be_bytes());
            });
            assert_eq!(page.flow, "First meter");
            assert_eq!(page.fans[3], "Second loop");
            assert_eq!(page.flow_unit_unconfirmed, mode & 1 != 0);
            assert_eq!(page.fan_4_measures_flow, mode & 2 != 0);
            let flow = page.flow_settings.unwrap();
            assert_eq!(flow.impulses, 550);
            assert_eq!(flow.second_impulses, (mode & 2 != 0).then_some(509));
            assert_eq!(flow.check_power, mode & 2 != 0);
            assert_eq!(flow.unknown_bits, mode & 0xFFFC);
        }
    }

    #[test]
    fn unnamed_flow_sensors_keep_zero_and_the_largest_count() {
        for (first, second) in [(0u16, u16::MAX), (u16::MAX, 0)] {
            let page = status(|report| {
                report[0x021..0x037].fill(0);
                report[0x08D..0x08F].copy_from_slice(&second.to_be_bytes());
                report[0x08F..0x091].copy_from_slice(&first.to_be_bytes());
                report[0x0D3] = 2;
            });
            assert!(page.flow.is_empty() && page.fans[3].is_empty());
            let flow = page.flow_settings.unwrap();
            assert_eq!(flow.impulses, first);
            assert_eq!(flow.second_impulses, Some(second));
        }
    }

    #[test]
    fn a_changed_setting_is_announced_and_a_changed_power_is_not() {
        let before = status(|_| {});
        assert_eq!(before, status(|report| report[0x0C6] = 200));
        for at in [
            0x0BA, 0x0BF, 0x0CB, 0x0DF, 0x0EB, 0x0F6, 0x0FD, 0x108, 0x10E,
        ] {
            let after = status(|report| report[at] = 7);
            assert_ne!(before.controllers, after.controllers, "{at:#x}");
        }
    }
}
