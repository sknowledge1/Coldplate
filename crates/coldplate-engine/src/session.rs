use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub use coldplate_device::octo::Error as DeviceError;
use coldplate_device::octo::SAVE_DELAY;
use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{tr, tr_static, trf, trn};
use coldplate_ipc::logfile::{self, LogFile};
use coldplate_ipc::play::{MQTT_TEST_TOPIC, is_id};
use coldplate_ipc::taking;
use coldplate_ipc::values::{self, STATE_PREFIX, Source};
use coldplate_ipc::{
    AccountKind, Accounts, Action, AudioFilter, ChangedNotice, Deed, DeviceInfo, Event, ExportSet,
    FanOverride, GlobalProfileStatus, GlobalProfiles, HostSensorInfo, Hotkey, InputControl,
    InputValue, LOG_INTERVAL, LOG_KEEP, LogSet, OutputAction, PageValues, Payload, Power,
    ProblemKind, PumpFloor, Request, RestartChoice, Sample, SeenDevice, SensorScaling,
    ServiceSettings, Unit, VirtualSensor, hex, i18n,
};
use coldplate_proto::octo::{
    CurvePoint, FIRST_STRIP_CHANNEL, Fan, LedController, MAX_NAME_LEN, NameSlot, Names,
    OVERRIDE_CHANNELS, Override, SOFTWARE_SENSOR_LIMIT, STATUS_FIRMWARE_OFFSET as FIRMWARE_OFFSET,
    STATUS_REPORT_ID, STATUS_REPORT_LEN, STRIP_COUNT, Setting, Settings, SoftwareSensor,
    SoftwareSensorValue, Status, Temperature,
};
use coldplate_proto::versions::{self, Listening, Look, NotRunning, OCTO_OVERRIDE_FROM};

use crate::config::Config;
use crate::datalog::LogFiles;
use crate::desktop::Stop;
use crate::effects::{Doer, Errand, Failure, Mail, Message, Note, Shown};
use crate::events::{Category, EventLog};
use crate::guard;
use crate::logread::{LogReads, Read};
use crate::mqtt::{Datum, json_payload};
use crate::play::Runtime;
use crate::profiles::{self, PROFILE_COUNT, ProfileStore};
use crate::state::State;

mod alarms;
mod apply;
mod asks;
mod assistant;
mod exports;
mod feeds;
mod logs;
mod recovery;
mod remote;
mod saves;
mod scales;
mod scheduling;
mod screen;
mod selection;
mod sound;
mod writes;

pub use asks::{Ask, Asked};
use scheduling::Chosen;

pub const EXPORT_THREAD: &str = "coldplate-export";
pub const LOG_READ_THREAD: &str = "coldplate-log-read";
const HISTORY_LEN: usize = 900;
const PRUNE_INTERVAL: u64 = 180;
const MOST_VALUES: usize = 256;
const MOST_OF_A_KIND: usize = 64;
const MOST_NAME_LEN: usize = 60;
const MOST_CONTROLS: usize = 16;
const MOST_DEEDS: usize = 16;
const SHUTDOWN_GUARD: u64 = 600;
const SHUTDOWN_STREAK: u32 = 3;
const MAINTENANCE_HOLD: u64 = 60;
pub(crate) const SLEEP_GAP: u64 = 5;
const PUT_BACK_LIMIT: usize = 3;
const WRITTEN_KEPT: usize = 64;
const PUT_BACK_SPAN: Duration = Duration::from_secs(600);
const FOREIGN_NOTE_GAP: Duration = Duration::from_secs(60);
const REFRESH_TRIES: u8 = 3;
const VIRTUAL_LIMIT: f64 = 9.0e15;
const SOFTWARE_SOURCE_FIRST: i32 = 5;
const NOT_TAKEN_AFTER: u8 = 20;

pub trait Port {
    fn read_settings(&mut self) -> Result<Settings, DeviceError>;
    fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError>;
    fn read_names(&mut self) -> Result<Names, DeviceError>;
    fn query(&mut self) -> Result<u8, DeviceError>;
    fn write_names(&mut self, names: &Names) -> Result<(), DeviceError>;
    fn save(&mut self) -> Result<(), DeviceError>;
    fn send_software_sensors(
        &mut self,
        values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
    ) -> Result<(), DeviceError>;
    fn send_overrides(
        &mut self,
        overrides: &[Override; OVERRIDE_CHANNELS],
    ) -> Result<(), DeviceError>;
    fn send_screen(
        &mut self,
        packet: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
        timeout: std::time::Duration,
    ) -> Result<(), DeviceError>;
    fn send_sound(&mut self, levels: &[[u8; 4]; LedController::COUNT]) -> Result<(), DeviceError>;
    fn holders(&mut self) -> Vec<String> {
        Vec::new()
    }
}

struct Device {
    info: DeviceInfo,
    settings: Settings,
    names: Names,
    profiles: ProfileStore,
    written: VecDeque<u16>,
    told: Option<Vec<PumpFloor>>,
    save_at: Option<Instant>,
    save_held: bool,
    saved: Option<(Instant, u16)>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub broadcast: Vec<Event>,
    pub reply: Vec<Event>,
}

impl Outcome {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            broadcast: Vec::new(),
            reply: vec![Event::Failed {
                message: message.into(),
            }],
        }
    }

    fn done(events: Vec<Event>) -> Self {
        Self {
            broadcast: events,
            reply: vec![Event::Done],
        }
    }
}

pub(crate) fn octo_changed_message() -> String {
    tr(
        "The OCTO connection changed while this request was waiting. Check the device and try again.",
    )
}

#[derive(PartialEq)]
enum OctoBinding {
    Waiting,
    Seen(u64),
    Refused,
}

pub struct Session {
    config: Config,
    config_path: Option<PathBuf>,
    newer_settings: Option<PathBuf>,
    folders: Folders,
    hardware: Vec<HostSensorInfo>,
    host_sensors: Vec<HostSensorInfo>,
    quadro_packets: Vec<(
        coldplate_ipc::quadro::Target,
        coldplate_proto::quadro::SoftwareValues,
    )>,
    device: Option<Device>,
    octo_changed: Option<Instant>,
    octo_connection: u64,
    octo_choice: coldplate_ipc::OctoChoice,
    octo_retry: Option<Instant>,
    octo_clients: HashMap<u64, OctoBinding>,
    device_problem: Option<(String, ProblemKind)>,
    problems_noted: HashSet<(PathBuf, std::mem::Discriminant<ProblemKind>)>,
    listening: Listening,
    overrides_held_noted: bool,
    sent_software: [bool; SoftwareSensor::COUNT],
    not_taken: [u8; SoftwareSensor::COUNT],
    not_taken_noted: bool,
    old_scale_uses_noted: HashSet<(String, String)>,
    page_values: BTreeMap<u64, Vec<PageValues>>,
    unlisted_old: Vec<String>,
    history: VecDeque<Sample>,
    scales: scales::Scales,
    parked_saves: HashMap<String, saves::Owed>,
    held_saves: HashSet<String>,
    logs: logs::Logs,
    prune_at: u64,
    automatic: exports::Automatic,
    runtime: Runtime,
    input_values: Vec<f64>,
    virtual_last: Vec<Option<i64>>,
    reading: (Option<Status>, Vec<Option<i64>>),
    active_profile: u8,
    pending_profiles: HashSet<String>,
    start_profile: Option<u8>,
    state: State,
    events: EventLog,
    outputs: EventLog,
    doer: Box<dyn Doer>,
    started: Option<u64>,
    hotkeys_bound: bool,
    rules_met: Vec<Option<bool>>,
    hold_until: Option<u64>,
    hold_from_next: bool,
    asleep: bool,
    woke: bool,
    alerts_from: Option<u64>,
    running_from: Option<u64>,
    awake_from: Option<u64>,
    standing_by: bool,
    seen: Vec<SeenDevice>,
    quit: bool,
    rediscover: bool,
    fresh: bool,
    reopen: bool,
    restart_pending: Option<guard::Held>,
    refresh_failures: u8,
    put_backs: VecDeque<Instant>,
    forget_until: Option<Instant>,
    foreign_noted: Option<Instant>,
    exporting: Vec<(std::path::PathBuf, std::thread::JoinHandle<io::Result<()>>)>,
    reads: LogReads,
    web_shown: (Vec<String>, Option<String>),
    web_told: Option<Event>,
    mark: Option<String>,
    home_assistant_seen: crate::web::Followed,
    home_assistant_told: Option<Event>,
    assistant: assistant::Assistant,
    screen: screen::Screen,
    sound: sound::Sound,
}

pub fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub fn problem_kind(not: NotRunning) -> ProblemKind {
    match not {
        NotRunning::UpdateMode => ProblemKind::UpdateMode,
        NotRunning::NotAVersion(firmware) => ProblemKind::NotAVersion { firmware },
        NotRunning::Short { len, firmware } => ProblemKind::ShortStatus {
            len: u32::try_from(len).unwrap_or(u32::MAX),
            firmware,
        },
        NotRunning::Silent => ProblemKind::Silent,
    }
}

fn lend<'a>(port: &'a mut Option<&mut dyn Port>) -> Option<&'a mut dyn Port> {
    match port {
        Some(port) => Some(&mut **port),
        None => None,
    }
}

fn state_sensors() -> Vec<HostSensorInfo> {
    let sensor = |id: &str, name: &str| HostSensorInfo {
        id: format!("{STATE_PREFIX}octo/{id}"),
        name: name.to_string(),
        unit: Unit::Number,
        folder: Vec::new(),
    };
    vec![
        // i18n: a value of the device: 0, 1 after an alarm, 2 during one
        sensor("alarm", &tr("Alarm state")),
        // i18n: a value of the device: the number of the profile it is in
        sensor("profile", &tr("Profile")),
    ]
}

fn global_profile_sensor() -> HostSensorInfo {
    HostSensorInfo {
        id: GLOBAL_PROFILE.to_string(),
        // i18n: a value: the number of the global profile that is active, -1 for none
        name: tr("Global profile"),
        unit: Unit::Number,
        folder: vec!["Coldplate".to_string()],
    }
}

const GLOBAL_PROFILE: &str = "coldplate/global-profile";

fn fan_settings(fan: Fan) -> impl Iterator<Item = Setting> {
    let each: [fn(Fan) -> Setting; 16] = [
        Setting::HoldMinimumPower,
        Setting::StartBoost,
        Setting::MinimumPower,
        Setting::MaximumPower,
        Setting::FallbackPower,
        Setting::ChartMaximumSpeed,
        Setting::Mode,
        Setting::PowerPreset,
        Setting::Source,
        Setting::TargetTemperature,
        Setting::FactorP,
        Setting::FactorI,
        Setting::FactorD,
        Setting::ResetTime,
        Setting::Hysteresis,
        Setting::StartupTemperature,
    ];
    each.into_iter()
        .map(move |setting| setting(fan))
        .chain(CurvePoint::all().flat_map(move |point| {
            [
                Setting::CurveTemperature(fan, point),
                Setting::CurvePower(fan, point),
            ]
        }))
}

fn service_sensors() -> Vec<HostSensorInfo> {
    let sensor = |id: &str, name: String, unit: Unit| HostSensorInfo {
        id: format!("coldplate/{id}"),
        name,
        unit,
        folder: vec!["Coldplate".to_string()],
    };
    vec![
        global_profile_sensor(),
        sensor(
            "running",
            // i18n: a value: seconds since Coldplate's service started
            tr("Time since the service started"),
            Unit::Second,
        ),
        sensor(
            "awake",
            // i18n: a value: seconds since the computer last woke from sleep, else since the service started
            tr("Time since waking"),
            Unit::Second,
        ),
        sensor(
            "device",
            // i18n: a value: 1 while the service has the OCTO open, otherwise 0
            tr("OCTO open"),
            Unit::Number,
        ),
    ]
}

fn software_sensor_value(
    hundredths: i64,
    unit: Unit,
    scaling: SensorScaling,
) -> Option<SoftwareSensorValue> {
    let value = values::to_held_unit(
        hundredths as f64 / 100.0 * scaling.scale + scaling.offset,
        unit,
    );
    if value.is_nan() {
        return None;
    }
    let shifted = value * 10f64.powi(i32::from(values::places_sent(unit)));
    let cut = (shifted + shifted.signum() * 1e-6).trunc();
    let limit = f64::from(SOFTWARE_SENSOR_LIMIT);
    let raw = cut.clamp(-limit, limit) as i16;
    Some(match values::held_unit(unit) {
        Unit::Celsius => SoftwareSensorValue::Temperature(Temperature(raw)),
        Unit::Percent => SoftwareSensorValue::Percent(raw),
        Unit::Rpm => SoftwareSensorValue::Rpm(raw),
        Unit::LitrePerHour => SoftwareSensorValue::Flow(raw),
        Unit::Watt => SoftwareSensorValue::Watts(raw),
        _ => SoftwareSensorValue::Number(raw),
    })
}

fn followed_software_sensors(settings: &Settings) -> [bool; SoftwareSensor::COUNT] {
    let mut followed = [false; SoftwareSensor::COUNT];
    for fan in Fan::all() {
        let source = settings.get(Setting::Source(fan));
        if let Some(sensor) = source
            .checked_sub(SOFTWARE_SOURCE_FIRST)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| followed.get_mut(index))
        {
            *sensor = true;
        }
    }
    followed
}

fn renamed_sensors(config: &Config, hardware: &[HostSensorInfo]) -> Option<(Config, bool)> {
    let current: Vec<&str> = hardware.iter().map(|sensor| sensor.id.as_str()).collect();
    let rename = |id: &str| {
        let bare = id.strip_prefix("host/").unwrap_or(id);
        (!current.contains(&bare))
            .then(|| crate::host::renamed(id, &current))
            .flatten()
    };
    let mut changed = config.clone();
    let mut any = false;
    let ids = changed
        .software_sensors
        .iter_mut()
        .flatten()
        .chain(
            changed
                .quadro_feeds
                .iter_mut()
                .flat_map(|set| set.slots.iter_mut().map(|s| &mut s.source)),
        )
        .chain(
            changed
                .logs
                .iter_mut()
                .flat_map(|log| log.values.iter_mut()),
        )
        .chain(
            changed
                .exports
                .iter_mut()
                .flat_map(|export| export.values.iter_mut()),
        );
    for id in ids {
        if let Some(new) = rename(id) {
            *id = new;
            any = true;
        }
    }
    let mut play = serde_json::to_value(&changed.play).unwrap_or_default();
    let play_changed = crate::host::rename_in_json(&mut play, &rename)
        && match serde_json::from_value(play) {
            Ok(play) => {
                changed.play = play;
                true
            }
            Err(_) => false,
        };
    (any || play_changed).then_some((changed, play_changed))
}

fn uses_of(config: &Config, pages: &[&PageValues], id: &str) -> Vec<String> {
    let used = |saved: &str| {
        saved.strip_prefix("host/").unwrap_or(saved) == id
            || crate::host::renamed(saved, &[id]).is_some()
    };
    let mut places = Vec::new();
    for set in &config.quadro_feeds {
        for slot in set.slots.iter().filter(|s| used(&s.source)) {
            let name = crate::readings::Source::quadro(&set.target.serial).name;
            places.push(trf("{0}, software sensor {1}", &[&name, &slot.sensor]));
        }
    }
    for (index, saved) in config.software_sensors.iter().enumerate() {
        if saved.as_deref().is_some_and(used) {
            // i18n: where a value is used, in a line of the event log; {0} is a number
            places.push(trf("Software sensor {0}", &[&(index + 1)]));
        }
    }
    for log in &config.logs {
        if log.values.iter().any(|saved| used(saved)) {
            // i18n: where a value is used, in a line of the event log; {0} is the name of a data log
            places.push(trf("The log {0}", &[&in_quotes(&log.name)]));
        }
    }
    for export in &config.exports {
        if export.values.iter().any(|saved| used(saved)) {
            // i18n: where a value is used, in a line of the event log; {0} is the name of an export
            places.push(trf("The export {0}", &[&in_quotes(&export.name)]));
        }
    }
    let found = std::cell::Cell::new(false);
    let mut play = serde_json::to_value(&config.play).unwrap_or_default();
    crate::host::rename_in_json(&mut play, &|saved| {
        found.set(found.get() || used(saved));
        None
    });
    if found.get() {
        // i18n: where a value is used, in a line of the event log: virtual sensors, output actions or global profiles
        places.push(tr("The automation"));
    }
    for page in pages {
        if page.values.iter().any(|saved| used(saved)) {
            let name = page.name.as_str();
            places.push(if name.is_empty() {
                // i18n: where a value is used, in a line of the event log
                tr("An overview page")
            } else {
                // i18n: where a value is used, in a line of the event log; {0} is the name of an overview page
                trf("The overview page {0}", &[&in_quotes(name)])
            });
        }
    }
    places
}

pub fn offered(
    host: &mut Vec<crate::host::HostSensor>,
    config: &Config,
    pages: &[&PageValues],
) -> Vec<String> {
    let ids: Vec<String> = host.iter().map(|sensor| sensor.id.clone()).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut unlisted = Vec::new();
    host.retain(|sensor| {
        let listed = crate::host::corrected_of(&sensor.id, &ids).is_none()
            || !uses_of(config, pages, &sensor.id).is_empty();
        if !listed {
            unlisted.push(sensor.id.clone());
        }
        listed
    });
    unlisted
}

fn plain_number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn in_quotes(text: &str) -> String {
    format!("{text:?}")
}

fn message_of(action: &Action) -> Option<&str> {
    let message = match action {
        Action::Popup { title, text, .. } | Action::Notification { title, text, .. } => {
            if text.trim().is_empty() { title } else { text }
        }
        Action::Email { subject, text, .. } => {
            if text.trim().is_empty() {
                subject
            } else {
                text
            }
        }
        Action::Log { text } | Action::Journal { text } => text,
        Action::Mqtt { payload, .. } => payload,
        _ => return None,
    };
    Some(message.as_str()).filter(|message| !message.trim().is_empty())
}

fn name_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MOST_NAME_LEN
}

impl Session {
    pub fn new(
        mut config: Config,
        config_path: Option<PathBuf>,
        folders: Folders,
        hardware: Vec<HostSensorInfo>,
        doer: Box<dyn Doer>,
    ) -> Self {
        let mut state = State::load(Some(folders.state.clone()));
        let events = EventLog::of(
            Category::Service,
            &folders.events,
            config.service.log_service,
        );
        let outputs = EventLog::of(
            Category::Outputs,
            &folders.events,
            config.service.log_outputs,
        );
        Self::guard_start(&mut config, config_path.as_deref(), &mut state, &events);
        if let Some((renamed, _)) = renamed_sensors(&config, &hardware) {
            config = renamed;
            // i18n: a line of the event log
            events.note(&tr(
                "Values of USB sensor chips now go by IDs that stay the same across restarts; the settings were brought up to date.",
            ));
            if let Some(path) = &config_path
                && let Err(error) = config.save(path)
            {
                events.note(&trf("Cannot save {0}: {1}", &[&path.display(), &error]));
            }
        }
        let input_values = Self::starting_inputs(&config.play.inputs, &state);
        let start_profile = Self::startup_profile(&config, &state);
        let log_dir = folders.logs.clone();
        if let Ok(entries) = fs::read_dir(&log_dir) {
            let old: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext == "csv"))
                .collect();
            if !old.is_empty() && fs::create_dir_all(log_dir.join("log")).is_ok() {
                for path in old {
                    if let Some(name) = path.file_name() {
                        let _ = fs::rename(&path, log_dir.join("log").join(name));
                    }
                }
            }
        }
        let mut session = Self {
            host_sensors: Self::all_sensors(&hardware, &config),
            quadro_packets: Vec::new(),
            runtime: Runtime::new(&config.play),
            virtual_last: Self::starting_sensors(
                &config.play.sensors,
                &state,
                config.service.running().virtual_sensors,
            ),
            reading: (None, Vec::new()),
            hardware,
            device_problem: None,
            problems_noted: HashSet::new(),
            listening: Listening::default(),
            overrides_held_noted: false,
            sent_software: [false; SoftwareSensor::COUNT],
            not_taken: [0; SoftwareSensor::COUNT],
            not_taken_noted: false,
            old_scale_uses_noted: HashSet::new(),
            page_values: BTreeMap::new(),
            unlisted_old: Vec::new(),
            octo_choice: selection::initial(&config, &state),
            octo_retry: None,
            config,
            config_path,
            newer_settings: None,
            folders,
            device: None,
            octo_changed: None,
            octo_connection: 0,
            octo_clients: HashMap::new(),
            history: VecDeque::new(),
            scales: scales::Scales::default(),
            parked_saves: HashMap::new(),
            held_saves: HashSet::new(),
            logs: logs::Logs::default(),
            prune_at: 0,
            automatic: exports::Automatic::default(),
            input_values,
            active_profile: 0,
            pending_profiles: HashSet::new(),
            start_profile,
            state,
            events,
            outputs,
            doer,
            started: None,
            hotkeys_bound: false,
            rules_met: Vec::new(),
            hold_until: None,
            hold_from_next: false,
            asleep: false,
            woke: false,
            alerts_from: None,
            running_from: None,
            awake_from: None,
            standing_by: false,
            seen: Vec::new(),
            quit: false,
            rediscover: false,
            fresh: false,
            reopen: false,
            restart_pending: None,
            refresh_failures: 0,
            put_backs: VecDeque::new(),
            forget_until: None,
            foreign_noted: None,
            exporting: Vec::new(),
            reads: LogReads::default(),
            web_shown: (Vec::new(), None),
            web_told: None,
            mark: None,
            home_assistant_seen: crate::web::Followed::default(),
            home_assistant_told: None,
            assistant: assistant::Assistant::default(),
            screen: screen::Screen::default(),
            sound: sound::Sound::default(),
        };
        if !session.config.logs.is_empty()
            && let Err(error) = session.configure_logs(None, session.config.logs.clone())
        {
            session.note(&error);
        }
        session.remember_software_units(Instant::now());
        session.note_old_scale_uses();
        if let Some(problem) = session.state_recovery() {
            session.warn_state(&problem.text());
        } else {
            session.note_unexpected_end();
        }
        session
    }

    fn note_unexpected_end(&mut self) {
        let Some(boot) = crate::state::boot_id() else {
            return;
        };
        match self.state.stored.running_boot.as_deref() {
            Some(last) if last == boot => {
                // i18n: a line of the event log and a notification
                let text = tr(
                    "Coldplate's service ended unexpectedly. Fans that follow computer values may have run at their fallback power meanwhile.",
                );
                self.events
                    .note_as(coldplate_ipc::Category::Warning.name(), &text);
                self.doer.notify(&Note {
                    source: "service",
                    // i18n: the title of a notification
                    title: &tr("Coldplate's service ended unexpectedly"),
                    text: &text,
                    category: coldplate_ipc::Category::Warning,
                    marked: false,
                    shown: Shown::Stays,
                });
            }
            Some(_) => {
                let text =
                    // i18n: a line of the event log
                    tr("Coldplate's service was not stopped before the computer last went off.");
                self.events
                    .note_as(coldplate_ipc::Category::Warning.name(), &text);
            }
            None => {}
        }
        self.state.stored.running_boot = Some(boot);
        self.state.touch(Instant::now());
        self.keep_state();
    }

    fn corrected_in_hardware(&self) -> Vec<(HostSensorInfo, HostSensorInfo)> {
        let ids: Vec<&str> = self
            .hardware
            .iter()
            .map(|sensor| sensor.id.as_str())
            .collect();
        self.hardware
            .iter()
            .filter_map(|old| {
                let corrected = crate::host::corrected_of(&old.id, &ids)?;
                let corrected = self.hardware.iter().find(|sensor| sensor.id == corrected)?;
                Some((old.clone(), corrected.clone()))
            })
            .collect()
    }

    fn note_old_scale_uses(&mut self) {
        let pages: Vec<&PageValues> = self.page_values.values().flatten().collect();
        for (old, corrected) in self.corrected_in_hardware() {
            for place in uses_of(&self.config, &pages, &old.id) {
                if self
                    .old_scale_uses_noted
                    .insert((place.clone(), old.id.clone()))
                {
                    let (old_name, corrected_name) =
                        (in_quotes(&old.name), in_quotes(&corrected.name));
                    let names: [&dyn std::fmt::Display; 3] = [&place, &old_name, &corrected_name];
                    let line = if corrected.unit == Unit::LitrePerHour {
                        // i18n: a line of the event log; {0} says where: a software sensor, a log, an export or the automation; {1} and {2} are names of values of the computer
                        trf(
                            "{0} uses {1}, a flow in tenths of l/h read as rpm. {2} is the same flow in l/h; choose that instead.",
                            &names,
                        )
                    } else {
                        // i18n: a line of the event log; {0} says where: a software sensor, a log, an export or the automation; {1} and {2} are names of values of the computer, such as a reservoir volume
                        trf(
                            "{0} uses {1}, read as rpm though it is no speed. {2} is the same reading in its own unit; choose that instead.",
                            &names,
                        )
                    };
                    self.events.note(&line);
                }
            }
        }
    }

    fn unused_old_scale_listed(&self) -> bool {
        let pages: Vec<&PageValues> = self.page_values.values().flatten().collect();
        self.corrected_in_hardware()
            .iter()
            .any(|(old, _)| uses_of(&self.config, &pages, &old.id).is_empty())
    }

    fn old_scale_listing_changes(&self) -> bool {
        let pages: Vec<&PageValues> = self.page_values.values().flatten().collect();
        self.unused_old_scale_listed()
            || self
                .unlisted_old
                .iter()
                .any(|id| !uses_of(&self.config, &pages, id).is_empty())
    }

    fn starting_inputs(inputs: &[InputValue], state: &State) -> Vec<f64> {
        inputs
            .iter()
            .map(|input| {
                let kept = state
                    .stored
                    .inputs
                    .get(&input.id)
                    .copied()
                    .filter(|_| input.restore);
                input.fitted(kept.unwrap_or(input.startup))
            })
            .collect()
    }

    fn starting_sensors(
        sensors: &[VirtualSensor],
        state: &State,
        running: bool,
    ) -> Vec<Option<i64>> {
        sensors
            .iter()
            .map(|sensor| {
                state
                    .stored
                    .kept
                    .get(&sensor.id)
                    .filter(|_| running && sensor.keep && sensor.active)
                    .map(|kept| (kept * 100.0).round() as i64)
            })
            .collect()
    }

    fn all_sensors(hardware: &[HostSensorInfo], config: &Config) -> Vec<HostSensorInfo> {
        let mut all = hardware.to_vec();
        all.extend(state_sensors());
        all.extend(service_sensors());
        all.extend(config.play.inputs.iter().map(|input| HostSensorInfo {
            id: input.host_id(),
            name: input.name.clone(),
            unit: input.unit,
            folder: Vec::new(),
        }));
        all.extend(config.play.sensors.iter().map(|sensor| HostSensorInfo {
            id: sensor.host_id(),
            name: sensor.name.clone(),
            unit: sensor.unit,
            folder: Vec::new(),
        }));
        all
    }

    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    pub fn stop_for(&mut self, why: Stop) -> Vec<Event> {
        self.note(&match why {
            // i18n: a line of the event log
            Stop::Desktop => tr("The desktop asked the service to stop"),
            // i18n: a line of the event log; "Quit Coldplate" is an entry of the tray icon's menu
            Stop::Tray => tr("Quit Coldplate was chosen in the tray menu"),
        });
        self.quit = true;
        vec![Event::Stopping]
    }

    pub fn finish(&mut self, port: Option<&mut dyn Port>) -> Vec<Event> {
        self.screen = screen::Screen::default();
        let mut events = Vec::new();
        if let Some(port) = port {
            self.let_go_of_sound(port);
            match self.save_now(port) {
                Ok(back) => events = back,
                Err(error) => eprintln!("could not tell the OCTO to keep its settings: {error}"),
            }
        }
        self.state.stored.running_boot = None;
        self.state.touch(Instant::now());
        self.keep_state();
        let deadline = Instant::now() + crate::storage::DRAIN;
        self.automatic.flush(deadline, &self.events);
        self.automatic.close();
        self.logs.stop(deadline, &self.events);
        if self.automatic.finish(deadline, &self.events) {
            events.push(self.exports_event());
        }
        while !self.exporting.is_empty() && Instant::now() < deadline {
            events.extend(self.exports_done());
            if !self.exporting.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        events.extend(self.exports_done());
        if !self.exporting.is_empty() {
            let message = crate::storage::late(self.exporting.len());
            self.note(&message);
            for (path, _) in self.exporting.drain(..) {
                events.push(Event::LogExported {
                    path,
                    problem: Some(message.clone()),
                });
            }
        }
        // i18n: a line of the event log
        self.note(&tr("The service stopped"));
        events
    }

    pub fn automation(&self) -> (&GlobalProfiles, u8, &[InputValue], &[f64]) {
        (
            &self.config.play.profiles,
            self.active_profile,
            &self.config.play.inputs,
            &self.input_values,
        )
    }

    pub fn alarming(&self) -> bool {
        self.reading
            .0
            .as_ref()
            .is_some_and(|status| status.alarms_now.any())
    }

    pub fn standing_by(&self) -> bool {
        self.standing_by
    }

    pub(crate) fn before_write(&self) -> &std::path::Path {
        &self.folders.before_write
    }

    pub fn monitor(&self) -> coldplate_ipc::Monitor {
        self.config.service.monitor
    }

    pub fn service_settings(&self) -> &ServiceSettings {
        &self.config.service
    }

    pub fn stand_by(&mut self, on: bool) -> bool {
        if on {
            self.screen = screen::Screen::default();
            self.clear_readings();
        }
        std::mem::replace(&mut self.standing_by, on) != on
    }

    fn running(&self) -> coldplate_ipc::Modules {
        if self.standing_by {
            coldplate_ipc::Modules::NONE
        } else {
            self.config.service.running()
        }
    }

    pub fn start_delay(&self) -> u32 {
        self.config.service.start_delay
    }

    pub fn offer(&mut self, host: &mut Vec<crate::host::HostSensor>) {
        let pages: Vec<&PageValues> = self.page_values.values().flatten().collect();
        self.unlisted_old = offered(host, &self.config, &pages);
    }

    pub fn take_rediscover(&mut self) -> bool {
        std::mem::take(&mut self.rediscover)
    }

    pub fn set_hardware(&mut self, hardware: Vec<HostSensorInfo>) -> Vec<Event> {
        self.replace_hardware(hardware, false)
    }

    pub(crate) fn replace_hardware(
        &mut self,
        hardware: Vec<HostSensorInfo>,
        reset_aquaero: bool,
    ) -> Vec<Event> {
        self.hardware = hardware;
        let mut events = Vec::new();
        self.prune_speed_inputs(&mut events, reset_aquaero);
        if let Some((renamed, play_changed)) = renamed_sensors(&self.config, &self.hardware) {
            match self.commit(renamed) {
                Ok(_) => {
                    self.events.note(&tr(
                        "Values of USB sensor chips now go by IDs that stay the same across restarts; the settings were brought up to date.",
                    ));
                    if play_changed {
                        self.runtime.restart_sensors(&self.config.play);
                        self.runtime.restart_actions(&self.config.play);
                    }
                    events.extend([
                        self.software_sensors_event(),
                        self.logs_event(),
                        self.exports_event(),
                        self.virtual_sensors_event(),
                        self.actions_event(),
                        self.global_profiles_event(),
                        self.overrides_event(),
                    ]);
                }
                Err(message) => self.events.note(&message),
            }
        }
        self.note_old_scale_uses();
        let mut changed = self.remap_sensors(reset_aquaero);
        changed.extend(events);
        changed
    }

    pub fn set_seen(&mut self, seen: Vec<SeenDevice>) -> Vec<Event> {
        if self.seen == seen {
            return Vec::new();
        }
        self.seen = seen;
        let mut events = vec![Event::Devices {
            devices: self.seen.clone(),
        }];
        if self.octo_choice.selected.is_none()
            && !self.octo_choice.needs_choice
            && self
                .seen
                .iter()
                .filter(|d| d.product == coldplate_proto::octo::USB_PRODUCT_ID)
                .count()
                > 1
        {
            self.octo_choice.needs_choice = true;
            events.push(self.service_event());
        }
        events
    }

    pub fn sees(&self, product: u16) -> bool {
        self.seen.iter().any(|device| device.product == product)
    }

    pub fn set_hotkeys_bound(&mut self, bound: bool) -> Vec<Event> {
        if self.hotkeys_bound == bound {
            return Vec::new();
        }
        self.hotkeys_bound = bound;
        vec![self.hotkeys_event()]
    }

    pub fn hotkeys(&self) -> &[Hotkey] {
        &self.config.play.hotkeys
    }

    pub fn note(&self, text: &str) {
        self.events.note(text);
    }

    pub fn kept_newer(&mut self, folder: PathBuf) {
        self.note(&coldplate_ipc::newer_settings_text(&folder));
        self.newer_settings = Some(folder);
    }

    pub fn bring_exports(&mut self, older: &[PathBuf]) {
        let mut moved = false;
        for index in 0..self.config.exports.len() {
            let export = &self.config.exports[index];
            let Some(file) = export
                .file()
                .filter(|_| !export.memory)
                .and_then(|file| taking::brought_along(&file, older, &self.folders.exports))
            else {
                continue;
            };
            // i18n: a line of the event log; {0} is the name of an automatic export, {1} its file
            self.note(&trf(
                "Export {0} now writes to {1}: the folder it wrote to was moved with the settings. A program that reads the file must be pointed at the new one.",
                &[&in_quotes(&export.name), &file.display()],
            ));
            self.config.exports[index].path = file.to_string_lossy().into_owned();
            moved = true;
        }
        if !moved {
            return;
        }
        if let Err(message) = self.save_config(&self.config) {
            self.note(&message);
        }
        self.doer.notify(&Note {
            source: "exports",
            // i18n: the title of a notification
            title: &tr("Automatic exports write to another folder"),
            // i18n: the text of a notification; {0} is a folder
            text: &trf(
                "They now write to {0}: the folder they wrote to was moved with the settings. Programs that read their files must be pointed at the new ones.",
                &[&self.folders.exports.display()],
            ),
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    fn sensors_changed(&mut self) -> Vec<Event> {
        self.remap_sensors(false)
    }

    fn remap_sensors(&mut self, reset_aquaero: bool) -> Vec<Event> {
        let mut new = Self::all_sensors(&self.hardware, &self.config);
        let tail = new
            .split_off(new.len() - self.config.play.inputs.len() - self.config.play.sensors.len());
        self.append_sources(&mut new);
        new.extend(tail);
        let moved = reset_aquaero
            || !new
                .iter()
                .map(|sensor| &sensor.id)
                .eq(self.host_sensors.iter().map(|sensor| &sensor.id));
        if moved {
            let places: Vec<Option<usize>> = new
                .iter()
                .map(|sensor| {
                    if reset_aquaero && sensor.id.starts_with("aquaero/") {
                        return None;
                    }
                    self.host_sensors.iter().position(|old| old.id == sensor.id)
                })
                .collect();
            let remap = |values: &[Option<i64>]| {
                places
                    .iter()
                    .map(|place| place.and_then(|i| values.get(i).copied().flatten()))
                    .collect()
            };
            for sample in &mut self.history {
                sample.host = remap(&sample.host);
            }
            if !self.reading.1.is_empty() {
                self.reading.1 = remap(&self.reading.1);
            }
        }
        self.host_sensors = new;
        let units_changed = self.remember_software_units(Instant::now());
        let mut events = vec![Event::HostSensors {
            sensors: self.host_sensors.clone(),
        }];
        if moved {
            events.push(Event::History {
                samples: self.history.iter().cloned().collect(),
            });
        }
        if units_changed {
            events.push(self.software_sensors_event());
        }
        events
    }

    fn feeding_units(&self) -> Vec<Option<Unit>> {
        values::feeding_unit_all(&self.host_sensors, &self.config.software_sensors)
    }

    fn remember_software_units(&mut self, now: Instant) -> bool {
        let feeding = self.feeding_units();
        let units = &mut self.state.stored.software_units;
        units.resize(SoftwareSensor::COUNT, None);
        let mut changed = false;
        for (kept, unit) in units.iter_mut().zip(feeding) {
            if unit.is_some() && *kept != unit {
                *kept = unit;
                changed = true;
            }
        }
        if changed {
            self.state.touch(now);
        }
        changed
    }

    fn software_units(&self) -> Vec<Option<Unit>> {
        self.feeding_units()
            .into_iter()
            .enumerate()
            .map(|(index, unit)| {
                unit.or_else(|| {
                    self.state
                        .stored
                        .software_units
                        .get(index)
                        .copied()
                        .flatten()
                })
            })
            .collect()
    }

    fn inputs_event(&self) -> Event {
        Event::Inputs {
            inputs: self.config.play.inputs.clone(),
        }
    }

    fn virtual_sensors_event(&self) -> Event {
        Event::VirtualSensors {
            sensors: self.config.play.sensors.clone(),
        }
    }

    fn actions_event(&self) -> Event {
        Event::Actions {
            actions: self.config.play.actions.clone(),
            fired: self.runtime.fired(),
        }
    }

    fn global_profiles_event(&self) -> Event {
        Event::GlobalProfiles {
            profiles: self.config.play.profiles.clone(),
            active: self.active_profile,
            status: self.profile_status(),
        }
    }

    fn profile_status(&self) -> GlobalProfileStatus {
        let disabled = !self.config.service.running().profiles;
        GlobalProfileStatus {
            choosing: !disabled
                && self.active_profile == 0
                && (self.start_profile.is_some() || self.config.play.profiles.automatic),
            waiting_for_octo: !self.pending_profiles.is_empty(),
            disabled,
        }
    }

    fn tell_profile_status(&self, before: GlobalProfileStatus, events: &mut Vec<Event>) {
        if let Some(Event::GlobalProfiles { status, .. }) = events
            .iter_mut()
            .rev()
            .find(|event| matches!(event, Event::GlobalProfiles { .. }))
        {
            *status = self.profile_status();
        } else if before != self.profile_status() {
            events.push(self.global_profiles_event());
        }
    }

    fn hotkeys_event(&self) -> Event {
        Event::Hotkeys {
            hotkeys: self.config.play.hotkeys.clone(),
            bound: self.hotkeys_bound,
        }
    }

    pub(crate) fn service_event(&self) -> Event {
        Event::Service {
            settings: self.config.service.clone(),
            octo: Some(Box::new(self.reviewed_choice())),
            shutdowns: self.state.stored.shutdown_times.clone(),
        }
    }

    fn accounts_event(&self) -> Event {
        Event::Accounts {
            accounts: self.config.accounts.without_passwords(),
        }
    }

    fn exports_event(&self) -> Event {
        Event::Exports {
            exports: self.config.exports.clone(),
            problems: self.automatic.problems(),
        }
    }

    fn commit(&mut self, mut changed: Config) -> Result<Config, String> {
        self.check_change(&mut changed)?;
        self.save_config(&changed)?;
        if changed.accounts.home_assistant != self.config.accounts.home_assistant
            || changed.service.safe_mode
        {
            self.clear_readings();
        }
        let previous = std::mem::replace(&mut self.config, changed);
        self.rediscover |= self.old_scale_listing_changes();
        Ok(previous)
    }

    fn note_failures(&mut self) {
        let shut_in = coldplate_ipc::sandbox::host_closed();
        for failure in self.doer.failures() {
            let category = match failure {
                Failure::Programs => coldplate_ipc::Category::Warning,
                _ => coldplate_ipc::Category::Error,
            };
            let line = match failure {
                Failure::Unit(unit) if shut_in => {
                    // i18n: a line of the event log; {0} is the name of a unit of systemd
                    trf(
                        "The systemd unit {0} did not start: this Flatpak may not start programs outside \
                         its sandbox.",
                        &[&in_quotes(&unit)],
                    )
                }
                Failure::Journal(text) if shut_in => {
                    // i18n: a line of the event log; {0} is the line that was to go into the system's log
                    trf(
                        "Cannot write to the system's log: this Flatpak finds no journal and may not start \
                         programs outside its sandbox. The line was: {0}",
                        &[&text],
                    )
                }
                Failure::Command(command) => {
                    // i18n: a line of the event log; {0} is a command line
                    trf(
                        "The command {0} ended with an error. This Flatpak may not run commands outside its \
                         sandbox, only programs inside it.",
                        &[&in_quotes(&command)],
                    )
                }
                Failure::Programs => tr(
                    "This Flatpak may not look outside its sandbox: checks for a running program see only \
                     Coldplate's own programs.",
                ),
                Failure::Unit(unit) => {
                    // i18n: a line of the event log; {0} is the name of a unit of systemd
                    trf("The systemd unit {0} did not start.", &[&in_quotes(&unit)])
                }
                Failure::Journal(text) => {
                    // i18n: a line of the event log; {0} is the line that was to go into the system's log
                    trf("Cannot write to the system's log: {0}", &[&text])
                }
                Failure::Power(name, what, problem) => {
                    let name = in_quotes(&name);
                    match what {
                        // i18n: a line of the event log; {0} is the name of an output action, {1} what the system said went wrong
                        Power::ShutDown => trf(
                            "Output action {0} could not shut the computer down: {1}",
                            &[&name, &problem],
                        ),
                        // i18n: a line of the event log; {0} is the name of an output action, {1} what the system said went wrong
                        Power::Restart => trf(
                            "Output action {0} could not restart the computer: {1}",
                            &[&name, &problem],
                        ),
                        // i18n: a line of the event log; {0} is the name of an output action, {1} what the system said went wrong
                        Power::Suspend => trf(
                            "Output action {0} could not suspend the computer: {1}",
                            &[&name, &problem],
                        ),
                        // i18n: a line of the event log; {0} is the name of an output action, {1} what the system said went wrong
                        Power::Hibernate => trf(
                            "Output action {0} could not hibernate the computer: {1}",
                            &[&name, &problem],
                        ),
                    }
                }
            };
            self.outputs.note_as(category.name(), &line);
        }
    }

    fn deliveries(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        for delivery in self.doer.delivered() {
            match (delivery.errand, delivery.result) {
                (Errand::Action(_, _), Ok(())) => {}
                (Errand::Action(kind, name), Err(problem)) => {
                    let name = in_quotes(&name);
                    let line = match kind {
                        // i18n: a line of the event log; {0} is the name of an output action, {1} what went wrong
                        AccountKind::Mail => trf(
                            "Output action {0} could not send its e-mail: {1}",
                            &[&name, &problem],
                        ),
                        // i18n: a line of the event log; {0} is the name of an output action, {1} what went wrong
                        AccountKind::Mqtt => trf(
                            "Output action {0} could not publish its message: {1}",
                            &[&name, &problem],
                        ),
                    };
                    self.outputs
                        .note_as(coldplate_ipc::Category::Error.name(), &line);
                }
                (Errand::Test(kind, name), result) => events.push(Event::AccountTest {
                    kind,
                    name,
                    problem: result.err(),
                }),
            }
        }
        events
    }

    fn exports_done(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let mut running = Vec::new();
        for (path, thread) in std::mem::take(&mut self.exporting) {
            if !thread.is_finished() {
                running.push((path, thread));
                continue;
            }
            let problem = match thread.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error.to_string()),
                // i18n: why the readings of a value could not be written to a file
                Err(_) => Some(tr("writing it went wrong")),
            };
            if let Some(problem) = &problem {
                // i18n: a line of the event log; {0} is a file, {1} what went wrong
                self.events.note(&trf(
                    "The readings could not be written to {0}: {1}",
                    &[&crate::portal::outside(&path).display(), problem],
                ));
            }
            events.push(Event::LogExported { path, problem });
        }
        self.exporting = running;
        events
    }

    pub fn log_answers(&mut self) -> Vec<(u64, Event)> {
        self.reads.answers()
    }

    pub fn reads_logs(&self) -> bool {
        self.reads.busy() || !self.exporting.is_empty() || self.logs.busy() || self.automatic.busy()
    }

    pub fn left(&mut self, client: u64) {
        self.octo_clients.remove(&client);
        self.reads.left(client);
        if self.page_values.remove(&client).is_some() {
            self.rediscover |= self.old_scale_listing_changes();
        }
    }

    fn read_log(&mut self, client: u64, log: &str, read: Read, replaces: Option<u32>) -> Outcome {
        if !self.logs.contains(log) {
            return Outcome {
                broadcast: Vec::new(),
                reply: vec![read.of_nothing(), Event::Done],
            };
        };
        if self.reads.full() {
            // i18n: why a chart is not read: too many such requests are waiting
            return Outcome::failed(tr("Too much is being read from the data logs already."));
        }
        let files = match self.logs.read(log) {
            Ok(files) => files,
            Err(message) => return Outcome::failed(message),
        };
        match self.reads.ask(client, files, read, replaces) {
            Ok(()) => Outcome::done(Vec::new()),
            // i18n: {0} is what the system said went wrong
            Err(error) => Outcome::failed(trf("Cannot read the log's data: {0}", &[&error])),
        }
    }

    fn test_account(&mut self, kind: AccountKind, name: &str) -> Outcome {
        let errand = Errand::Test(kind, name.to_string());
        match kind {
            AccountKind::Mail => {
                let Some(account) = self.config.accounts.mail.iter().find(|a| a.name == name)
                else {
                    // i18n: {0} is the name of an account
                    return Outcome::failed(trf(
                        "There is no e-mail account {0}.",
                        &[&in_quotes(name)],
                    ));
                };
                let mail = Mail {
                    to: account.address().to_string(),
                    to_name: account.name_shown().to_string(),
                    // i18n: the subject of the test e-mail of an account; {0} is the name of the account
                    subject: trf("Coldplate e-mail test, {0}", &[&account.name]),
                    // i18n: all the test e-mail of an account says
                    text: tr("E-mail test."),
                };
                self.doer.mail(account, &mail, errand);
            }
            AccountKind::Mqtt => {
                let Some(account) = self.config.accounts.mqtt.iter().find(|a| a.name == name)
                else {
                    // i18n: {0} is the name of an account
                    return Outcome::failed(trf(
                        "There is no MQTT account {0}.",
                        &[&in_quotes(name)],
                    ));
                };
                let message = Message {
                    topic: MQTT_TEST_TOPIC.to_string(),
                    payload: format!("Account Test, {}", account.name),
                    retain: false,
                };
                self.doer.mqtt(account, &message, errand);
            }
        }
        Outcome::done(Vec::new())
    }

    fn readings_of(&self, ids: &[String]) -> Vec<(values::ValueInfo, Option<f64>)> {
        let device = self
            .device
            .as_ref()
            .map(|device| (device.info.serial.as_str(), &device.names));
        let known = values::catalogue(&self.host_sensors, device, &self.config.software_sensors);
        ids.iter()
            .map(|id| {
                let info = known
                    .iter()
                    .find(|info| &info.id == id)
                    .cloned()
                    .unwrap_or_else(|| values::ValueInfo {
                        id: id.clone(),
                        path: Vec::new(),
                        name: id.clone(),
                        title: id.clone(),
                        unit: "",
                        decimals: 2,
                        scale: 100.0,
                    });
                let value = Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                    .and_then(|source| source.read(self.reading.0.as_ref(), &self.reading.1));
                (info, value)
            })
            .collect()
    }

    fn commit_play(&mut self, changed: Config) -> Result<(), String> {
        let previous = self.commit(changed)?;
        let runtime = std::mem::replace(&mut self.runtime, Runtime::new(&self.config.play));
        self.runtime = runtime.carried_over(&previous.play, &self.config.play);
        Ok(())
    }

    fn set_inputs(&mut self, inputs: Vec<InputValue>) -> Outcome {
        if inputs.len() > MOST_OF_A_KIND {
            return Outcome::failed(trn(
                "There can be at most {n} input value.",
                "There can be at most {n} input values.",
                MOST_OF_A_KIND,
                &[],
            ));
        }
        for (index, input) in inputs.iter().enumerate() {
            if !is_id(&input.id) {
                return Outcome::failed(trf(
                    "{0} cannot be the ID of an input value; use letters, digits and dashes.",
                    &[&in_quotes(&input.id)],
                ));
            }
            if inputs[..index].iter().any(|other| other.id == input.id) {
                return Outcome::failed(trf(
                    "Two input values have the ID {0}.",
                    &[&in_quotes(&input.id)],
                ));
            }
            let numbers_ok = input.minimum.is_finite()
                && input.maximum.is_finite()
                && input.startup.is_finite()
                && input.minimum < input.maximum
                && input.decimals <= 4;
            let controls_ok = input.controls.len() <= MOST_CONTROLS
                && input.controls.iter().enumerate().all(|(place, control)| {
                    is_id(&control.id)
                        && name_ok(&control.name)
                        && control.value.is_finite()
                        && !input.controls[..place]
                            .iter()
                            .any(|other| other.id == control.id)
                });
            if !name_ok(&input.name) || !numbers_ok || !controls_ok {
                // i18n: {0} is the name of what is not set up sensibly
                return Outcome::failed(trf(
                    "{0} is not set up sensibly.",
                    &[&in_quotes(&input.name)],
                ));
            }
        }
        let values: Vec<f64> = inputs
            .iter()
            .map(|input| {
                let before = self
                    .config
                    .play
                    .inputs
                    .iter()
                    .position(|other| other.id == input.id)
                    .and_then(|position| self.input_values.get(position).copied());
                input.fitted(before.unwrap_or(input.startup))
            })
            .collect();
        let listed_before: Vec<(String, String, Unit)> = self
            .config
            .play
            .inputs
            .iter()
            .map(|input| (input.id.clone(), input.name.clone(), input.unit))
            .collect();
        let mut changed = self.config.clone();
        changed.play.inputs = inputs;
        if let Err(message) = self.commit_play(changed) {
            return Outcome::failed(message);
        }
        self.input_values = values;
        let listed_now: Vec<(String, String, Unit)> = self
            .config
            .play
            .inputs
            .iter()
            .map(|input| (input.id.clone(), input.name.clone(), input.unit))
            .collect();
        let mut events = if listed_now == listed_before {
            Vec::new()
        } else {
            self.sensors_changed()
        };
        events.push(self.inputs_event());
        Outcome::done(events)
    }

    fn set_input(&mut self, id: &str, value: f64, now: Instant) -> Result<(), String> {
        if !self.running().inputs {
            return Err(tr("The input values are switched off."));
        }
        let position = self
            .config
            .play
            .inputs
            .iter()
            .position(|input| input.id == id)
            .ok_or_else(|| trf("There is no input value {0}.", &[&in_quotes(id)]))?;
        if !value.is_finite() {
            return Err(tr("That is not a number."));
        }
        let input = &self.config.play.inputs[position];
        let fitted = input.fitted(value);
        self.input_values[position] = fitted;
        if input.restore {
            self.state.stored.inputs.insert(input.id.clone(), fitted);
            self.state.touch(now);
        } else if self.state.stored.inputs.remove(&input.id).is_some() {
            self.state.touch(now);
        }
        Ok(())
    }

    fn press_control(&mut self, input: &str, control: &str, now: Instant) -> Result<(), String> {
        if !self.running().inputs {
            return Err(tr("The input values are switched off."));
        }
        let position = self
            .config
            .play
            .inputs
            .iter()
            .position(|known| known.id == input)
            .ok_or_else(|| trf("There is no input value {0}.", &[&in_quotes(input)]))?;
        let known = &self.config.play.inputs[position];
        let pressed = known
            .control(control)
            .filter(|control| control.kind.presses())
            .ok_or_else(|| {
                // i18n: {0} is the name of an input value, {1} the ID of a control
                trf(
                    "{0} has no button or action {1} to press.",
                    &[&in_quotes(&known.name), &in_quotes(control)],
                )
            })?;
        let value = known.pressed(pressed, self.input_values[position]);
        self.set_input(input, value, now)
    }

    fn set_virtual_sensors(&mut self, sensors: Vec<VirtualSensor>) -> Outcome {
        if sensors.len() > MOST_OF_A_KIND {
            return Outcome::failed(trn(
                "There can be at most {n} virtual sensor.",
                "There can be at most {n} virtual sensors.",
                MOST_OF_A_KIND,
                &[],
            ));
        }
        for (index, sensor) in sensors.iter().enumerate() {
            if !is_id(&sensor.id) {
                return Outcome::failed(trf(
                    "{0} cannot be the ID of a virtual sensor; use letters, digits and dashes.",
                    &[&in_quotes(&sensor.id)],
                ));
            }
            if sensors[..index].iter().any(|other| other.id == sensor.id) {
                return Outcome::failed(trf(
                    "Two virtual sensors have the ID {0}.",
                    &[&in_quotes(&sensor.id)],
                ));
            }
            if !name_ok(&sensor.name) {
                return Outcome::failed(trn(
                    "A virtual sensor needs a name of at most {n} character.",
                    "A virtual sensor needs a name of at most {n} characters.",
                    MOST_NAME_LEN,
                    &[],
                ));
            }
            if let Some(problem) = sensor.graph.problem() {
                // i18n: {0} is the name of a thing, {1} what is wrong with it
                return Outcome::failed(trf("{0}: {1}", &[&in_quotes(&sensor.name), &problem]));
            }
        }
        let listed = |sensors: &[VirtualSensor]| -> Vec<(String, String, Unit)> {
            sensors
                .iter()
                .map(|sensor| (sensor.id.clone(), sensor.name.clone(), sensor.unit))
                .collect()
        };
        let listed_before = listed(&self.config.play.sensors);
        let last: Vec<Option<i64>> = sensors
            .iter()
            .map(|sensor| {
                self.config
                    .play
                    .sensors
                    .iter()
                    .position(|other| other.id == sensor.id)
                    .and_then(|position| self.virtual_last.get(position).copied().flatten())
            })
            .collect();
        let mut changed = self.config.clone();
        changed.play.sensors = sensors;
        if let Err(message) = self.commit_play(changed) {
            return Outcome::failed(message);
        }
        self.virtual_last = last;
        let mut events = if listed(&self.config.play.sensors) == listed_before {
            Vec::new()
        } else {
            self.sensors_changed()
        };
        events.push(self.virtual_sensors_event());
        Outcome::done(events)
    }

    fn set_actions(&mut self, actions: Vec<OutputAction>) -> Outcome {
        if actions.len() > MOST_OF_A_KIND {
            return Outcome::failed(trn(
                "There can be at most {n} output action.",
                "There can be at most {n} output actions.",
                MOST_OF_A_KIND,
                &[],
            ));
        }
        for action in &actions {
            if !name_ok(&action.name) {
                return Outcome::failed(trn(
                    "An output action needs a name of at most {n} character.",
                    "An output action needs a name of at most {n} characters.",
                    MOST_NAME_LEN,
                    &[],
                ));
            }
            if let Some(problem) = action.graph.problem() {
                // i18n: {0} is the name of a thing, {1} what is wrong with it
                return Outcome::failed(trf("{0}: {1}", &[&in_quotes(&action.name), &problem]));
            }
            let short = |texts: &[&String]| texts.iter().all(|text| text.len() <= 2000);
            let data_ok = |data: &Vec<String>| {
                data.len() <= coldplate_ipc::play::MOST_DATA
                    && data.iter().all(|id| id.len() <= 300)
            };
            let unit_ok = |unit: &str| {
                unit.len() <= 256
                    && !unit.starts_with('-')
                    && unit
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ":-_.@\\".contains(c))
            };
            let action_ok = match &action.action {
                Action::None => true,
                Action::SwitchProfile { profile } => self.config.play.profiles.has(*profile),
                Action::RunCommand { command } => short(&[command]),
                Action::StartUnit { unit } => unit_ok(unit),
                Action::Sound { sound } => short(&[sound]),
                Action::Popup {
                    title,
                    text,
                    seconds,
                    sound,
                } => short(&[title, text, sound]) && *seconds <= 86_400,
                Action::Notification {
                    title,
                    text,
                    seconds,
                    sound,
                } => short(&[title, text, sound]) && *seconds <= 86_400,
                Action::Log { text } | Action::Journal { text } => short(&[text]),
                Action::SetInput {
                    input,
                    value,
                    control,
                } => short(&[input, control]) && value.is_finite(),
                Action::Computer { .. } => true,
                Action::Email {
                    account,
                    to,
                    to_name,
                    subject,
                    text,
                    data,
                } => short(&[account, to, to_name, subject, text]) && data_ok(data),
                Action::Mqtt {
                    account,
                    topic,
                    payload,
                    data,
                    ..
                } => short(&[account, topic, payload]) && data_ok(data),
            };
            let times_ok =
                action.delay <= 86_400 && action.limit <= 86_400 && action.repeat <= 86_400;
            if !action_ok || !times_ok {
                // i18n: {0} is the name of what is not set up sensibly
                return Outcome::failed(trf(
                    "{0} is not set up sensibly.",
                    &[&in_quotes(&action.name)],
                ));
            }
        }
        let mut changed = self.config.clone();
        changed.play.actions = actions;
        match self.commit_play(changed) {
            Ok(()) => Outcome::done(vec![self.actions_event()]),
            Err(message) => Outcome::failed(message),
        }
    }

    fn deed_ok(deed: &Deed, profiles: &GlobalProfiles, for_hotkey: bool) -> bool {
        match deed {
            Deed::GlobalProfile { profile } => for_hotkey && profiles.has(*profile),
            Deed::DeviceProfile { profile, serial } => {
                !for_hotkey
                    && (1..=PROFILE_COUNT).contains(profile)
                    && (serial.is_empty() || is_id(serial))
            }
            Deed::Press { input, control } => input.len() <= 32 && control.len() <= 32,
            Deed::DesktopPage { page } => page.chars().count() <= MOST_NAME_LEN,
            Deed::ShowPage { page } => {
                !for_hotkey && !page.is_empty() && page.chars().count() <= MOST_NAME_LEN
            }
        }
    }

    fn set_global_profiles(&mut self, profiles: GlobalProfiles) -> Outcome {
        use coldplate_ipc::RuleCondition;
        let count = profiles.profiles.len();
        let profiles_ok = (GlobalProfiles::COUNT..=GlobalProfiles::MOST).contains(&count)
            && profiles.has(profiles.default_profile)
            && profiles.profiles.iter().all(|profile| {
                profile.name.chars().count() <= MOST_NAME_LEN
                    && profile.colour.is_none_or(|colour| colour <= 0xFF_FFFF)
                    && profile.actions.len() <= MOST_DEEDS
                    && profile
                        .actions
                        .iter()
                        .all(|deed| Self::deed_ok(deed, &profiles, false))
            })
            && profiles.rules.len() <= MOST_OF_A_KIND
            && profiles.rules.iter().all(|rule| {
                profiles.has(rule.profile)
                    && rule.conditions.len() <= 16
                    && rule.conditions.iter().all(|condition| match condition {
                        RuleCondition::Compare {
                            value,
                            than,
                            to,
                            delay,
                            band,
                            release,
                            ..
                        } => {
                            value.len() <= 200
                                && than.is_finite()
                                && to.is_finite()
                                && *delay <= 86_400
                                && band.is_finite()
                                && *band >= 0.0
                                && *release <= 86_400
                        }
                        RuleCondition::Process { name, .. } => name.len() <= 200,
                        RuleCondition::Time { from, to, days } => {
                            *from < RuleCondition::DAY && *to <= RuleCondition::DAY && *days < 128
                        }
                        RuleCondition::Interval {
                            total,
                            start,
                            active,
                        } => [total, start, active]
                            .iter()
                            .all(|seconds| **seconds <= RuleCondition::LONGEST_INTERVAL),
                    })
            });
        if !profiles_ok {
            return Outcome::failed(tr("The global profiles are not set up sensibly."));
        }
        if count < self.config.play.profiles.profiles.len() {
            return Outcome::failed(tr(
                "A global profile is taken away on its own, not with others.",
            ));
        }
        let mut changed = self.config.clone();
        changed.play.profiles = profiles;
        match self.commit_play(changed) {
            Ok(()) => {
                self.runtime.start_rounds_over();
                let profiles = &self.config.play.profiles;
                if profiles.has(self.active_profile) {
                    let active = &profiles.profiles[usize::from(self.active_profile) - 1];
                    self.pending_profiles.retain(|target| {
                        active.actions.iter().any(|deed| {
                            matches!(deed, Deed::DeviceProfile { serial, .. } if serial == target)
                        })
                    });
                }
                Outcome::done(vec![self.global_profiles_event()])
            }
            Err(message) => Outcome::failed(message),
        }
    }

    fn remove_global_profile(&mut self, profile: u8, now: Instant) -> Outcome {
        let profiles = &self.config.play.profiles;
        if !profiles.has(profile) {
            return Outcome::failed(trf("There is no global profile {0}.", &[&profile]));
        }
        if usize::from(profile) <= GlobalProfiles::COUNT {
            return Outcome::failed(tr("The first four global profiles stay."));
        }
        let mut changed = self.config.clone();
        changed.play.profiles.remove(profile);
        for hotkey in &mut changed.play.hotkeys {
            hotkey.actions.retain_mut(|deed| match deed {
                Deed::GlobalProfile { profile: loaded } => {
                    match GlobalProfiles::renumbered(*loaded, profile) {
                        Some(number) => {
                            *loaded = number;
                            true
                        }
                        None => false,
                    }
                }
                _ => true,
            });
        }
        for action in &mut changed.play.actions {
            if let Action::SwitchProfile { profile: loaded } = &mut action.action {
                match GlobalProfiles::renumbered(*loaded, profile) {
                    Some(number) => *loaded = number,
                    None => action.action = Action::None,
                }
            }
        }
        if let Err(message) = self.commit_play(changed) {
            return Outcome::failed(message);
        }
        self.active_profile = GlobalProfiles::renumbered(self.active_profile, profile).unwrap_or(0);
        if self.active_profile == 0 {
            self.pending_profiles.clear();
        }
        let chosen = GlobalProfiles::renumbered(self.state.stored.profile, profile).unwrap_or(0);
        if chosen != self.state.stored.profile {
            self.state.stored.profile = chosen;
            self.state.touch(now);
        }
        self.rules_met.clear();
        Outcome::done(vec![
            self.global_profiles_event(),
            self.hotkeys_event(),
            self.actions_event(),
        ])
    }

    fn set_hotkeys(&mut self, mut hotkeys: Vec<Hotkey>) -> Outcome {
        let hotkeys_ok = hotkeys.len() <= MOST_OF_A_KIND
            && hotkeys.iter().all(|hotkey| {
                name_ok(&hotkey.name)
                    && hotkey.keys.len() <= 60
                    && (hotkey.id.is_empty() || is_id(&hotkey.id))
                    && hotkey.actions.len() <= MOST_DEEDS
                    && hotkey.actions.iter().all(|deed| {
                        matches!(deed, Deed::DeviceProfile { .. })
                            || Self::deed_ok(deed, &self.config.play.profiles, true)
                    })
            });
        if !hotkeys_ok {
            return Outcome::failed(tr("The hotkeys are not set up sensibly."));
        }
        let stored = &self.config.play.hotkeys;
        crate::hotkeys::renew_ids(&mut hotkeys, stored);
        if hotkeys
            .iter()
            .any(|hotkey| hotkey.loads_device_profile() && !stored.contains(hotkey))
        {
            // i18n: refused when a hotkey from an old settings file that loads a device profile itself is changed or copied, or such an action is added
            return Outcome::failed(tr(
                "A hotkey cannot be given a device profile action. To change a hotkey that has one, \
                 remove that action first.",
            ));
        }
        for key in &hotkeys {
            if stored
                .iter()
                .any(|old| old.id == key.id && old.name == key.name)
            {
                continue;
            }
            if hotkeys.iter().any(|direct| {
                direct.loads_device_profile() && (key.name == direct.name || key.name == direct.id)
            }) {
                // i18n: {0} is a name that would call an old hotkey by name or by id
                return Outcome::failed(trf(
                    "The name {0} would run a hotkey that loads a device profile. Choose another name.",
                    &[&in_quotes(&key.name)],
                ));
            }
        }
        let reaches = |list: &[Hotkey], direct: &Hotkey| {
            crate::hotkeys::answering(list, &direct.name).is_some_and(|at| list[at].id == direct.id)
        };
        if let Some(direct) = hotkeys.iter().find(|direct| {
            direct.loads_device_profile() && reaches(&hotkeys, direct) && !reaches(stored, direct)
        }) {
            // i18n: {0} is the name of a hotkey from an old settings file that loads a device profile itself; refused when removing, renaming or moving another hotkey would make that name run it
            return Outcome::failed(trf(
                "After this change, the name {0} would run a hotkey that loads a device profile. \
                 Remove that hotkey or its device profile action first.",
                &[&in_quotes(&direct.name)],
            ));
        }
        let mut changed = self.config.clone();
        changed.play.hotkeys = hotkeys;
        match self.commit(changed) {
            Ok(_) => {
                self.hotkeys_bound = false;
                Outcome::done(vec![self.hotkeys_event()])
            }
            Err(message) => Outcome::failed(message),
        }
    }

    fn set_service(&mut self, mut settings: ServiceSettings) -> Outcome {
        settings.octo.clone_from(&self.config.service.octo);
        if !i18n::languages()
            .iter()
            .any(|language| language.code == settings.language)
        {
            settings.language.clear();
        }
        settings.start_delay = settings.start_delay.min(coldplate_ipc::MOST_START_DELAY);
        settings.wake_hold = settings.wake_hold.min(coldplate_ipc::MOST_WAKE_HOLD);
        if settings.web.port < coldplate_ipc::LOWEST_WEB_PORT {
            // i18n: {0} and {1} are the lowest and the highest port number
            return Outcome::failed(trf(
                "The port has to be between {0} and {1}.",
                &[&coldplate_ipc::LOWEST_WEB_PORT, &u16::MAX],
            ));
        }
        let web_changed = settings.web != self.config.service.web;
        let filters = &mut settings.audio.filters;
        let ids: HashSet<u32> = filters.iter().map(|filter| filter.id).collect();
        if filters.len() > MOST_OF_A_KIND
            || ids.len() != filters.len()
            || filters.iter().any(|filter| !name_ok(&filter.name))
        {
            return Outcome::failed(tr("The audio filters are not set up sensibly."));
        }
        filters.iter_mut().for_each(AudioFilter::tidy);
        let monitor_changed = settings.monitor != self.config.service.monitor
            || settings.audio != self.config.service.audio;
        let maintenance_changed = settings.maintenance != self.config.service.maintenance;
        let (before, after) = (self.config.service.running(), settings.running());
        let language_changed = settings.language != self.config.service.language;
        let mut changed = self.config.clone();
        changed.service = settings;
        if changed.service.safe_mode
            && let Some(entry) = self
                .mark
                .as_ref()
                .and_then(|mark| changed.accounts.home_assistant.get_mut(mark))
        {
            entry.access.control = false;
            entry.access.values = false;
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.events.set_on(self.config.service.log_service);
        self.outputs.set_on(self.config.service.log_outputs);
        if language_changed {
            i18n::set_language(i18n::language_for(&self.config.service.language));
        }
        self.rediscover |= monitor_changed || language_changed;
        if maintenance_changed {
            self.events.note(&if self.config.service.maintenance {
                tr("Maintenance mode switched on: the automation is left alone.")
            } else {
                tr("Maintenance mode switched off. Output actions do nothing for another minute.")
            });
            self.hold_from_next = !self.config.service.maintenance;
            if self.config.service.maintenance {
                self.hold_until = None;
            }
        }
        if after.inputs && !before.inputs {
            self.input_values = Self::starting_inputs(&self.config.play.inputs, &self.state);
        }
        if after.virtual_sensors && !before.virtual_sensors {
            self.runtime.restart_sensors(&self.config.play);
        }
        if after.outputs && !before.outputs {
            self.runtime.restart_actions(&self.config.play);
        }
        let mut events = vec![self.service_event()];
        if web_changed {
            if !self.config.service.web.on {
                self.web_shown = (Vec::new(), None);
            }
            events.push(self.web_event());
        }
        Outcome::done(events)
    }

    fn set_accounts(&mut self, accounts: Accounts) -> Outcome {
        let text_ok = |text: &String| text.len() <= 300;
        let accounts_ok = accounts.mail.len() <= 16
            && accounts.mqtt.len() <= 16
            && accounts.mail.iter().all(|account| {
                name_ok(&account.name)
                    && [
                        &account.server,
                        &account.user,
                        &account.password,
                        &account.from,
                        &account.sender_name,
                    ]
                    .into_iter()
                    .all(text_ok)
            })
            && accounts.mqtt.iter().all(|account| {
                name_ok(&account.name)
                    && [&account.server, &account.user, &account.password]
                        .into_iter()
                        .all(text_ok)
            });
        if !accounts_ok {
            return Outcome::failed(tr("The accounts are not set up sensibly."));
        }
        let mut changed = self.config.clone();
        changed.accounts = accounts.keeping_passwords_of(&self.config.accounts);
        match self.commit(changed) {
            Ok(_) => Outcome::done(vec![self.accounts_event()]),
            Err(message) => Outcome::failed(message),
        }
    }

    fn set_logs(&mut self, client: u64, logs: Vec<LogSet>) -> Outcome {
        if logs.len() > MOST_OF_A_KIND {
            return Outcome::failed(trn(
                "There can be at most {n} data log.",
                "There can be at most {n} data logs.",
                MOST_OF_A_KIND,
                &[],
            ));
        }
        for (index, log) in logs.iter().enumerate() {
            if !is_id(&log.id) || logs[..index].iter().any(|other| other.id == log.id) {
                return Outcome::failed(trf(
                    "{0} cannot be the ID of a data log.",
                    &[&in_quotes(&log.id)],
                ));
            }
            if !name_ok(&log.name) {
                return Outcome::failed(trn(
                    "A data log needs a name of at most {n} character.",
                    "A data log needs a name of at most {n} characters.",
                    MOST_NAME_LEN,
                    &[],
                ));
            }
            if !(LOG_INTERVAL.0..=LOG_INTERVAL.1).contains(&log.interval) {
                return Outcome::failed(tr(
                    "The log interval has to be between 1 second and 1 hour.",
                ));
            }
            if log.keep_seconds != 0 && !(LOG_KEEP.0..=LOG_KEEP.1).contains(&log.keep_seconds) {
                return Outcome::failed(tr(
                    "A log keeps its data between 1 hour and 1000 days, or for ever.",
                ));
            }
            if log.values.len() > MOST_VALUES {
                return Outcome::failed(trn(
                    "A log holds at most {n} value.",
                    "A log holds at most {n} values.",
                    MOST_VALUES,
                    &[],
                ));
            }
        }
        match self.configure_logs(Some(client), logs) {
            Ok(()) => Outcome::default(),
            Err(problem) => Outcome::failed(problem),
        }
    }

    fn set_exports(&mut self, exports: Vec<ExportSet>) -> Outcome {
        if exports.len() > MOST_OF_A_KIND {
            return Outcome::failed(trn(
                "There can be at most {n} export.",
                "There can be at most {n} exports.",
                MOST_OF_A_KIND,
                &[],
            ));
        }
        for (index, export) in exports.iter().enumerate() {
            if !is_id(&export.id) || exports[..index].iter().any(|other| other.id == export.id) {
                return Outcome::failed(trf(
                    "{0} cannot be the ID of an export.",
                    &[&in_quotes(&export.id)],
                ));
            }
            if !name_ok(&export.name) || export.path.len() > 1000 {
                // i18n: {0} is the name of what is not set up sensibly
                return Outcome::failed(trf(
                    "{0} is not set up sensibly.",
                    &[&in_quotes(&export.name)],
                ));
            }
            if !(1..=3600).contains(&export.interval) {
                return Outcome::failed(tr(
                    "The export interval has to be between 1 second and 1 hour.",
                ));
            }
            if export.values.len() > MOST_VALUES {
                return Outcome::failed(trn(
                    "An export holds at most {n} value.",
                    "An export holds at most {n} values.",
                    MOST_VALUES,
                    &[],
                ));
            }
        }
        let mut changed = self.config.clone();
        changed.exports = exports;
        match self.commit(changed) {
            Ok(previous) => {
                self.automatic
                    .reconfigure(&previous.exports, &self.config.exports, &self.events);
                Outcome::done(vec![self.exports_event()])
            }
            Err(message) => Outcome::failed(message),
        }
    }

    fn note_unread(&mut self, index: usize, id: &str) {
        let Some(action) = self.config.play.actions.get(index) else {
            return;
        };
        let Action::Computer { what } = action.action else {
            return;
        };
        let name = in_quotes(&action.name);
        let value = self
            .readings_of(&[id.to_string()])
            .first()
            .map(|(info, _)| info.title.clone())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| id.to_string());
        let value = in_quotes(&value);
        let line = match what {
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::ShutDown => trf(
                "Output action {0} would shut the computer down, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::Restart => trf(
                "Output action {0} would restart the computer, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::Suspend => trf(
                "Output action {0} would suspend the computer, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
            // i18n: a line of the event log; {0} is the name of the action, {1} the name of the value it reads
            Power::Hibernate => trf(
                "Output action {0} would hibernate the computer, but {1} has not been read since the service started.",
                &[&name, &value],
            ),
        };
        self.outputs.note(&line);
    }

    fn run_action(
        &mut self,
        index: usize,
        value: f64,
        time: u64,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> (Vec<Event>, Option<String>) {
        let Some(action) = self.config.play.actions.get(index).cloned() else {
            return (Vec::new(), None);
        };
        let filled = |text: &str| {
            text.replace("{value}", &plain_number(value))
                .replace("{name}", &action.name)
        };
        let category = action.category;
        if action.log {
            let name = in_quotes(&action.name);
            let number = plain_number(value);
            let line = match message_of(&action.action) {
                // i18n: a line of the event log; {0} is the name of the action, {1} the
                // i18n: number that set it off, {2} the message the action carries
                Some(message) => trf(
                    "Output action {0} runs ({1}): {2}",
                    &[&name, &number, &filled(message)],
                ),
                // i18n: a line of the event log; {0} is the name of the action, {1} the
                // i18n: number that set it off
                None => trf("Output action {0} runs ({1})", &[&name, &number]),
            };
            self.outputs.note_as(category.name(), &line);
        }
        let mut events = Vec::new();
        let mut refused = None;
        match &action.action {
            Action::None if !action.log => {
                return (events, Some(tr("Choose an action first.")));
            }
            Action::None => {}
            Action::Sound { sound } => self.doer.sound(sound),
            Action::Popup {
                title,
                text,
                seconds,
                sound,
            } => {
                self.doer.notify(&Note {
                    source: &action.name,
                    title: &filled(title),
                    text: &filled(text),
                    category,
                    marked: true,
                    shown: Shown::of(*seconds),
                });
                if !sound.is_empty() {
                    self.doer.sound(sound);
                }
            }
            Action::Notification {
                title,
                text,
                seconds,
                sound,
            } => {
                self.doer.notify(&Note {
                    source: &action.name,
                    title: &filled(title),
                    text: &filled(text),
                    category,
                    marked: false,
                    shown: Shown::of(*seconds),
                });
                if !sound.is_empty() {
                    self.doer.sound(sound);
                }
            }
            Action::Log { text } if !action.log => {
                self.outputs.note_as(category.name(), &filled(text))
            }
            Action::Log { .. } => {}
            Action::Journal { text } => self.doer.journal(&action.name, &filled(text), category),
            Action::SwitchProfile { profile } => {
                match self.switch_global(*profile, Chosen::Hand, port, now) {
                    Ok(changed) => events = changed,
                    Err(message) => {
                        // i18n: a line of the event log; the profile is a global profile, {0} says what went wrong
                        refused = Some(trf("Cannot switch profile: {0}", &[&message]));
                    }
                }
            }
            Action::SetInput {
                input,
                value,
                control,
            } => {
                let set = if control.is_empty() {
                    self.set_input(input, *value, now)
                } else {
                    self.press_control(input, control, now)
                };
                if let Err(message) = set {
                    // i18n: {0} is the name of a thing, {1} what is wrong with it
                    refused = Some(trf("{0}: {1}", &[&in_quotes(&action.name), &message]));
                }
            }
            Action::RunCommand { command } if command.trim().is_empty() => {
                return (events, Some(tr("Enter a command line first.")));
            }
            Action::RunCommand { command } => self.doer.command(&filled(command)),
            Action::StartUnit { unit } if unit.trim().is_empty() => {
                return (events, Some(tr("Enter the name of a systemd unit first.")));
            }
            Action::StartUnit { unit } => self.doer.start_unit(unit.trim()),
            Action::Computer { what } => {
                let shutdown = matches!(what, Power::ShutDown | Power::Restart);
                let guard = shutdown && self.config.service.guard_shutdown;
                if guard && self.state.blocked() {
                    return (
                        events,
                        self.state_recovery().map(|recovery| recovery.text()),
                    );
                }
                let previous = (
                    self.state.stored.shutdowns,
                    self.state.stored.shutdown_times.clone(),
                );
                if shutdown {
                    let times = &mut self.state.stored.shutdown_times;
                    times.push(time);
                    let surplus = times.len().saturating_sub(SHUTDOWN_STREAK as usize);
                    times.drain(..surplus);
                    if guard
                        && self
                            .started
                            .is_some_and(|started| time < started + SHUTDOWN_GUARD)
                    {
                        self.state.stored.shutdowns = self.state.stored.shutdowns.saturating_add(1);
                    }
                    self.state.touch(now);
                }
                if let Err(error) = self.state.save() {
                    if guard {
                        (
                            self.state.stored.shutdowns,
                            self.state.stored.shutdown_times,
                        ) = previous;
                        let line = tr(
                            "Coldplate could not save the shutdown count. The computer will stay on.",
                        );
                        self.warn_state(&line);
                        return (events, Some(line));
                    }
                    self.events
                        // i18n: {0} is what went wrong when saving the service state
                        .note(&trf("Cannot keep the state: {0}", &[&error]));
                }
                if shutdown {
                    events.push(self.service_event());
                }
                let name = in_quotes(&action.name);
                self.outputs.note(&match what {
                    Power::ShutDown => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to shut down", &[&name])
                    }
                    Power::Restart => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to restart", &[&name])
                    }
                    Power::Suspend => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to suspend", &[&name])
                    }
                    Power::Hibernate => {
                        // i18n: a line of the event log; {0} is the name of the action
                        trf("Output action {0} asks the computer to hibernate", &[&name])
                    }
                });
                self.doer.power(*what, &action.name);
            }
            Action::Email {
                account,
                to,
                to_name,
                subject,
                text,
                data,
            } => match self
                .config
                .accounts
                .mail
                .iter()
                .find(|known| &known.name == account)
            {
                Some(account) => {
                    let mut text = filled(text);
                    if !data.is_empty() {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        // i18n: the line in an e-mail of an output action above the values that go with it
                        text.push_str(&tr("Sensors:"));
                        for (info, value) in self.readings_of(data) {
                            text.push_str(&format!("\n{}: {}", info.title, info.text(value)));
                        }
                    }
                    let mail = Mail {
                        to: to.clone(),
                        to_name: to_name.clone(),
                        subject: filled(subject),
                        text,
                    };
                    let errand = Errand::Action(AccountKind::Mail, action.name.clone());
                    self.doer.mail(account, &mail, errand);
                }
                None => {
                    // i18n: {0} is the name of an output action, {1} that of an account
                    refused = Some(trf(
                        "{0}: there is no e-mail account {1}",
                        &[&in_quotes(&action.name), &in_quotes(account)],
                    ));
                }
            },
            Action::Mqtt {
                account,
                topic,
                payload,
                retain,
                form,
                data,
            } => match self
                .config
                .accounts
                .mqtt
                .iter()
                .find(|known| &known.name == account)
            {
                Some(account) => {
                    let text = filled(payload);
                    let payload = match form {
                        Payload::Text => text,
                        Payload::Json => {
                            let data: Vec<Datum> = self
                                .readings_of(data)
                                .into_iter()
                                .map(|(info, value)| Datum {
                                    name: info.title,
                                    id: info.id,
                                    unit: info.unit.to_string(),
                                    value,
                                })
                                .collect();
                            json_payload(&action.name, topic, &action.name, &text, &data)
                        }
                    };
                    let message = Message {
                        topic: topic.clone(),
                        payload,
                        retain: *retain,
                    };
                    let errand = Errand::Action(AccountKind::Mqtt, action.name.clone());
                    self.doer.mqtt(account, &message, errand);
                }
                None => {
                    // i18n: {0} is the name of an output action, {1} that of an account
                    refused = Some(trf(
                        "{0}: there is no MQTT account {1}",
                        &[&in_quotes(&action.name), &in_quotes(account)],
                    ));
                }
            },
        }
        if let Some(line) = &refused {
            self.outputs.note(line);
        }
        (events, refused)
    }

    fn alarm_level(status: &Status) -> i32 {
        if status.alarms_now.any() {
            2
        } else {
            i32::from(status.alarms_seen.any())
        }
    }

    fn overrides_now(&self, read: &dyn Fn(&str) -> Option<f64>) -> [Override; OVERRIDE_CHANNELS] {
        let unit = |id: &str| {
            Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.unit(&self.host_sensors, &self.config.software_sensors))
        };
        let mut overrides = [Override::NONE; OVERRIDE_CHANNELS];
        for (fan, wanted) in overrides.iter_mut().zip(&self.config.play.overrides) {
            let (input, output, scale) = wanted.now(read, &unit);
            let fitted = |value: f64, low: f64, high: f64| {
                if value.is_finite() {
                    value.round().clamp(low, high) as i16
                } else {
                    0
                }
            };
            let offset = |value: f64| {
                fitted(
                    value * 100.0,
                    -Override::OFFSET_LIMIT * 100.0,
                    Override::OFFSET_LIMIT * 100.0,
                )
            };
            *fan = Override {
                input_offset: offset(input),
                output_offset: offset(output),
                output_scale: if scale.is_finite() {
                    fitted(scale * 1000.0, 0.0, Override::SCALE_LIMIT * 1000.0)
                } else {
                    Override::NONE.output_scale
                },
            };
        }
        for strip in &mut overrides[FIRST_STRIP_CHANNEL..] {
            *strip = Override {
                output_scale: strip.output_scale,
                ..Override::NONE
            };
        }
        overrides
    }

    fn overrides_event(&self) -> Event {
        let mut overrides = self.config.play.overrides.clone();
        overrides.resize(OVERRIDE_CHANNELS, FanOverride::default());
        Event::Overrides { overrides }
    }

    fn overrides_refused(&self) -> Option<Outcome> {
        let firmware = self.device.as_ref()?.info.firmware;
        (firmware < OCTO_OVERRIDE_FROM).then(|| {
            // i18n: {0} is the firmware version the OCTO reports, {1} a version number such as 1017
            Outcome::failed(trf(
                "This OCTO reports firmware {0}. Coldplate sends override packets only from firmware {1} on.",
                &[&firmware, &OCTO_OVERRIDE_FROM],
            ))
        })
    }

    fn set_override(&mut self, fan: u8, settings: FanOverride) -> Outcome {
        let Some(fan) = Fan::from_number(usize::from(fan)) else {
            return Outcome::failed(trf("There is no fan {0}.", &[&fan]));
        };
        if !settings.is_none()
            && let Some(refused) = self.overrides_refused()
        {
            return refused;
        }
        let numbers_ok = Override::typed_offset(settings.input_offset).is_some()
            && Override::typed_offset(settings.output_offset).is_some()
            && Override::typed_scale(settings.output_scale).is_some();
        if !numbers_ok || !Self::override_ids_ok(&settings) {
            return Outcome::failed(tr(
                "An input offset is up to 100 K either way, an output offset up to 100 % either \
                 way, and an output scale between 0 and 10.",
            ));
        }
        self.put_override(fan.index(), settings)
    }

    fn override_ids_ok(settings: &FanOverride) -> bool {
        [
            &settings.input_source,
            &settings.output_source,
            &settings.scale_source,
        ]
        .iter()
        .all(|id| id.len() <= 200)
    }

    fn set_strip_override(&mut self, strip: u8, settings: FanOverride) -> Outcome {
        let number = usize::from(strip);
        if !(1..=STRIP_COUNT).contains(&number) {
            return Outcome::failed(trf("There is no strip {0}.", &[&strip]));
        }
        if Override::typed_scale(settings.output_scale).is_none()
            || !Self::override_ids_ok(&settings)
        {
            return Outcome::failed(tr("An output scale is between 0 and 10."));
        }
        if !settings.is_none()
            && let Some(refused) = self.overrides_refused()
        {
            return refused;
        }
        let settings = FanOverride {
            input_offset: 0.0,
            output_offset: 0.0,
            input_source: String::new(),
            output_source: String::new(),
            ..settings
        };
        self.put_override(FIRST_STRIP_CHANNEL + number - 1, settings)
    }

    fn put_override(&mut self, channel: usize, settings: FanOverride) -> Outcome {
        if settings.linked
            && [
                &settings.input_source,
                &settings.output_source,
                &settings.scale_source,
            ]
            .iter()
            .any(|id| !values::can_drive_override(id))
        {
            return Outcome::failed(tr(
                "A raw output or torque reading cannot drive an override.",
            ));
        }
        let mut changed = self.config.clone();
        let length = changed
            .play
            .overrides
            .len()
            .max(channel + 1)
            .max(Fan::COUNT);
        changed
            .play
            .overrides
            .resize(length, FanOverride::default());
        changed.play.overrides[channel] = settings;
        if changed.play.overrides.iter().all(FanOverride::is_none)
            && changed.play.overrides.iter().all(|one| !one.linked)
        {
            changed.play.overrides.clear();
        }
        match self.commit(changed) {
            Ok(_) => Outcome::done(vec![self.overrides_event()]),
            Err(message) => Outcome::failed(message),
        }
    }

    fn link_override(&mut self, fan: u8, parts: [bool; 3]) -> Outcome {
        let Some(fan) = Fan::from_number(usize::from(fan)) else {
            return Outcome::failed(trf("There is no fan {0}.", &[&fan]));
        };
        if parts.contains(&true)
            && let Some(refused) = self.overrides_refused()
        {
            return refused;
        }
        let fan_name = self
            .device
            .as_ref()
            .map(|device| device.names.get(NameSlot::Fan(fan)))
            .filter(|name| !name.trim().is_empty())
            // i18n: what a fan output is called while it has no name
            .unwrap_or_else(|| trf("Fan {0}", &[&fan.number()]));
        let kinds = [
            (
                "input-offset",
                tr_static("Input offset"),
                Unit::Number,
                0,
                100.0,
                0.0,
            ),
            (
                "output-offset",
                tr_static("Output offset"),
                Unit::Percent,
                0,
                100.0,
                0.0,
            ),
            (
                "output-scale",
                tr_static("Output scale"),
                Unit::Number,
                2,
                2.0,
                1.0,
            ),
        ];
        let mut inputs = self.config.play.inputs.clone();
        let mut sources = [String::new(), String::new(), String::new()];
        for (((id, title, unit, decimals, maximum, startup), wanted), source) in
            kinds.into_iter().zip(parts).zip(&mut sources)
        {
            if !wanted {
                continue;
            }
            let id = format!("fan{}-{id}", fan.number());
            if !inputs.iter().any(|input| input.id == id) {
                inputs.push(InputValue {
                    id: id.clone(),
                    name: format!("OCTO.{fan_name}.{title}"),
                    active: true,
                    unit,
                    decimals,
                    minimum: 0.0,
                    maximum,
                    startup,
                    restore: false,
                    controls: vec![InputControl {
                        tray: true,
                        ..InputControl::slider()
                    }],
                    icon: String::new(),
                });
            }
            *source = format!("host/input/{id}");
        }
        let made = self.set_inputs(inputs);
        if made.reply != [Event::Done] {
            return made;
        }
        let mut current = self
            .config
            .play
            .overrides
            .get(fan.index())
            .cloned()
            .unwrap_or_default();
        let was_linked = current.linked;
        current.linked = true;
        let [input, output, scale] = sources;
        for (target, new) in [
            (&mut current.input_source, input),
            (&mut current.output_source, output),
            (&mut current.scale_source, scale),
        ] {
            if !new.is_empty() {
                *target = new;
            } else if !was_linked {
                target.clear();
            }
        }
        let mut outcome = self.set_override(fan.number() as u8, current);
        let mut broadcast = made.broadcast;
        broadcast.append(&mut outcome.broadcast);
        outcome.broadcast = broadcast;
        outcome
    }

    fn link_strip_override(&mut self, strip: u8) -> Outcome {
        let number = usize::from(strip);
        if !(1..=STRIP_COUNT).contains(&number) {
            return Outcome::failed(trf("There is no strip {0}.", &[&strip]));
        }
        if let Some(refused) = self.overrides_refused() {
            return refused;
        }
        let id = format!("strip{number}-output-scale");
        let mut inputs = self.config.play.inputs.clone();
        if !inputs.iter().any(|input| input.id == id) {
            // i18n: one of the two LED strips of a device; {0} is 1 or 2
            let strip_name = trf("Strip {0}", &[&number]);
            inputs.push(InputValue {
                id: id.clone(),
                name: format!("OCTO.{strip_name}.{}", tr("Output scale")),
                active: true,
                unit: Unit::Number,
                decimals: 2,
                minimum: 0.0,
                maximum: 2.0,
                startup: 1.0,
                restore: false,
                controls: vec![InputControl {
                    tray: true,
                    ..InputControl::slider()
                }],
                icon: "sun".to_string(),
            });
        }
        let made = self.set_inputs(inputs);
        if made.reply != [Event::Done] {
            return made;
        }
        let channel = FIRST_STRIP_CHANNEL + number - 1;
        let mut current = self
            .config
            .play
            .overrides
            .get(channel)
            .cloned()
            .unwrap_or_default();
        current.linked = true;
        current.scale_source = format!("host/input/{id}");
        let mut outcome = self.set_strip_override(strip, current);
        let mut broadcast = made.broadcast;
        broadcast.append(&mut outcome.broadcast);
        outcome.broadcast = broadcast;
        outcome
    }

    pub fn waiting(&mut self, reason: &str, kind: ProblemKind) -> Vec<Event> {
        let problem = (reason.to_string(), kind);
        if self.device_problem.as_ref() == Some(&problem) {
            return Vec::new();
        }
        self.device_problem = Some(problem);
        vec![Event::DeviceProblem {
            message: reason.to_string(),
            kind,
        }]
    }

    pub fn note_device_problem(&mut self, not: NotRunning, node: &std::path::Path) {
        let kind = problem_kind(not);
        let noted = (node.to_path_buf(), std::mem::discriminant(&kind));
        if !self.problems_noted.insert(noted) {
            return;
        }
        let reason = coldplate_device::octo::not_running(not);
        // i18n: a line of the event log; {0} is a device node such as /dev/hidraw3, {1} says why Coldplate sends the device nothing
        let line = trf(
            "Coldplate only listens to the OCTO at {0}: {1}.",
            &[&node.display(), &reason],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        let title = match not {
            // i18n: the title of a notification
            NotRunning::UpdateMode => tr("The OCTO reports firmware version 1"),
            NotRunning::NotAVersion(firmware) => {
                // i18n: the title of a notification; {0} is the number the device reports as its firmware version
                trf("The OCTO reports firmware version {0}", &[&firmware])
            }
            // i18n: the title of a notification
            NotRunning::Short { .. } => tr("The OCTO's status report cannot be read"),
            // i18n: the title of a notification
            NotRunning::Silent => tr("The OCTO sends no status reports"),
        };
        self.doer.notify(&Note {
            source: "device-state",
            title: &title,
            // i18n: a notification; {0} says why Coldplate sends the device nothing, as a sentence
            text: &trf(
                "{0}. Coldplate does not control the OCTO's fans or pump: check that they run.",
                &[&upper_first(&reason)],
            ),
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    pub fn take_reopen(&mut self) -> bool {
        std::mem::take(&mut self.reopen)
    }

    pub fn has_device(&self) -> bool {
        self.device.is_some()
    }

    pub fn feeds_software_sensors(&self) -> bool {
        self.config.software_sensors.iter().any(Option::is_some)
            || self.device.as_ref().is_some_and(|device| {
                self.state
                    .stored
                    .held_sensors
                    .contains_key(&device.info.serial)
            })
    }

    fn keep_profiles(
        &self,
        info: &DeviceInfo,
        settings: &Settings,
        names: &Names,
        profiles: &ProfileStore,
    ) -> io::Result<()> {
        if !self.state.holds_settings() && !self.state.stored.alarms_off.contains_key(&info.serial)
        {
            match profiles::keep_baseline(
                &self.folders.baselines,
                &info.serial,
                info.firmware,
                settings.as_report(),
                names.as_report(),
            ) {
                Ok(false) => {}
                // i18n: a line of the event log; {0} is a firmware version number
                Ok(true) => self.events.note(&trf(
                    "Kept a copy of the OCTO's settings and names as found (firmware {0}).",
                    &[&info.firmware],
                )),
                // i18n: a line of the event log; {0} says what went wrong
                Err(error) => self.events.note(&trf(
                    "Cannot keep a copy of the OCTO's settings: {0}",
                    &[&error],
                )),
            }
            for profile in 1..=PROFILE_COUNT {
                if profiles.load(profile)?.is_none() {
                    profiles.save(profile, Self::as_profile(settings, profile).as_report())?;
                }
            }
        }
        Ok(())
    }

    pub fn connected(
        &mut self,
        port: &mut dyn Port,
        info: DeviceInfo,
    ) -> Result<Vec<Event>, DeviceError> {
        if let Look::Not(not) = versions::of_firmware(info.firmware) {
            return Err(DeviceError::NotRunning(not));
        }
        let mut settings = port.read_settings()?;
        let names = port.read_names()?;
        if self
            .state
            .stored
            .checked_alarms_for
            .as_ref()
            .is_some_and(|serial| *serial != info.serial)
        {
            self.state.stored.check_alarms = true;
        }
        let restored = match self.reconcile_alarm(&info.serial, &mut settings, port, None) {
            Ok(written) => written.then(|| settings.checksum()),
            Err(error) => {
                if let Some(record) = self.state.stored.alarms_off.get(&info.serial) {
                    let name = Self::alarm_name(&names, record.alarms.trailing_zeros());
                    self.alarm_left_off(&name, &error);
                }
                None
            }
        };
        let profiles = ProfileStore::new(&self.folders.profiles, &info.serial);
        self.keep_profiles(&info, &settings, &names, &profiles)?;
        self.park_save();
        let (mut written, saved) = match self.device.take() {
            Some(before) if before.info.serial == info.serial => (before.written, before.saved),
            _ => (VecDeque::new(), None),
        };
        if let Some(checksum) = restored {
            written.push_back(checksum);
            if written.len() > WRITTEN_KEPT {
                written.pop_front();
            }
        }
        self.device_problem = None;
        self.problems_noted.clear();
        self.listening = Listening::default();
        self.overrides_held_noted = false;
        self.sent_software = [false; SoftwareSensor::COUNT];
        self.not_taken = [0; SoftwareSensor::COUNT];
        self.not_taken_noted = false;
        self.screen = screen::Screen::default();
        self.sound = sound::Sound::default();
        self.device = Some(Device {
            save_held: self.held_saves.contains(&info.serial),
            info,
            settings,
            names,
            profiles,
            written,
            told: None,
            save_at: None,
            saved,
        });
        self.resume_save();
        self.fresh = true;
        self.reopen = false;
        self.restart_pending = None;
        self.refresh_failures = 0;
        self.mark_named_pumps();
        self.home_assistant_connected();
        self.break_speed_runs();
        self.refresh_scales();
        self.octo_connection += 1;
        for binding in self.octo_clients.values_mut() {
            if *binding == OctoBinding::Waiting {
                *binding = OctoBinding::Seen(self.octo_connection);
            }
        }
        self.octo_changed = Some(Instant::now());
        Ok(self.device_events())
    }

    pub fn disconnected(&mut self) -> Vec<Event> {
        self.park_save();
        self.device = None;
        self.octo_connection += 1;
        self.octo_changed = Some(Instant::now());
        self.screen = screen::Screen::default();
        self.sound = sound::Sound::default();
        self.forget_until = None;
        self.reopen = false;
        self.sent_software = [false; SoftwareSensor::COUNT];
        self.not_taken = [0; SoftwareSensor::COUNT];
        self.break_speed_runs();
        self.refresh_scales();
        vec![
            Event::Device {
                device: None,
                connection: self.octo_connection,
            },
            self.state_event(),
            self.scales_event(),
        ]
    }

    pub fn refresh(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        if self
            .device
            .as_ref()
            .is_none_or(|device| device.save_at.is_some())
            || self.listening.pending()
        {
            return Ok(Vec::new());
        }
        let read = port
            .read_settings()
            .and_then(|settings| Ok((settings, port.read_names()?)));
        let (settings, names) = match read {
            Ok(both) => both,
            Err(error) => {
                self.refresh_failures = self.refresh_failures.saturating_add(1);
                if self.refresh_failures >= REFRESH_TRIES {
                    return Err(error);
                }
                if self.refresh_failures == 1 {
                    // i18n: a line of the event log; {0} says what went wrong
                    self.events.note(&trf(
                        "Reading the OCTO's settings and names failed: {0}. Coldplate tries again; the third failure in a row loses the device.",
                        &[&error],
                    ));
                }
                return Ok(Vec::new());
            }
        };
        self.refresh_failures = 0;
        let Some(device) = self.device.as_mut() else {
            return Ok(Vec::new());
        };
        let mut events = Vec::new();
        let mut differences = 0;
        if settings != device.settings {
            differences = settings.differences(&device.settings).len().max(1);
            device.settings = settings;
            events.push(Event::Settings {
                report: hex::encode(device.settings.as_report()),
            });
            events.push(Self::profiles_event(device));
        }
        if names != device.names {
            device.names = names;
            events.push(Event::Names {
                report: hex::encode(device.names.as_report()),
            });
            events.extend(self.mark_named_pumps());
        }
        let quiet = self
            .foreign_noted
            .is_some_and(|noted| noted.elapsed() < FOREIGN_NOTE_GAP);
        if differences > 0 && !quiet {
            self.foreign_noted = Some(Instant::now());
            // i18n: a line of the event log; {n} is a number of settings
            let mut said = trn(
                "The OCTO holds {n} setting Coldplate did not write; the window shows it now.",
                "The OCTO holds {n} settings Coldplate did not write; the window shows them now.",
                differences,
                &[],
            );
            if let Some(programs) = self.other_writers(port) {
                said = format!("{said} {programs}");
            }
            self.events
                .note_as(coldplate_ipc::Category::Warning.name(), &said);
        }
        self.observe_alarm(&mut events);
        Ok(events)
    }

    pub fn snapshot(&self) -> Vec<Event> {
        let mut events = vec![
            Event::Hello {
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol: coldplate_ipc::PROTOCOL,
                newer_settings: self.newer_settings.clone(),
            },
            Event::HostSensors {
                sensors: self.host_sensors.clone(),
            },
            self.software_sensors_event(),
            self.logs_event(),
            self.exports_event(),
            self.inputs_event(),
            self.virtual_sensors_event(),
            self.actions_event(),
            self.global_profiles_event(),
            Event::Rules {
                met: self.rules_met.clone(),
            },
            self.hotkeys_event(),
            self.overrides_event(),
            self.service_event(),
            self.accounts_event(),
            self.web_event(),
            self.home_assistant_event(),
            Event::Devices {
                devices: self.seen.clone(),
            },
        ];
        events.extend(self.device_events());
        if !self.history.is_empty() {
            events.push(Event::History {
                samples: self.history.iter().cloned().collect(),
            });
        }
        events
    }

    fn device_events(&self) -> Vec<Event> {
        let Some(device) = &self.device else {
            let mut events = vec![
                self.state_event(),
                Event::Device {
                    device: None,
                    connection: self.octo_connection,
                },
                self.scales_event(),
            ];
            if let Some((message, kind)) = &self.device_problem {
                events.push(Event::DeviceProblem {
                    message: message.clone(),
                    kind: *kind,
                });
            }
            return events;
        };
        vec![
            Event::Device {
                connection: self.octo_connection,
                device: Some(device.info.clone()),
            },
            Event::Settings {
                report: hex::encode(device.settings.as_report()),
            },
            Event::Names {
                report: hex::encode(device.names.as_report()),
            },
            Event::OctoSaveHeld {
                held: device.save_held,
            },
            Self::profiles_event(device),
            self.pump_marks_event(),
            self.scales_event(),
            self.screen_event(),
            self.sound_sources_event(),
            self.state_event(),
            self.alarm_event(),
            Event::DeviceChanged {
                notice: self.changed_notice().cloned(),
            },
            self.has_read_event(&device.info.serial),
        ]
        .into_iter()
        .chain(self.description_event())
        .collect()
    }

    fn pump_marks_event(&self) -> Event {
        let marks = self
            .device
            .as_ref()
            .and_then(|device| self.config.pump_marks.get(&device.info.serial));
        Event::PumpMarks {
            marks: (1..=Fan::COUNT as u8)
                .map(|fan| marks.and_then(|marks| marks.get(&fan).copied()))
                .collect(),
        }
    }

    fn changed_notice(&self) -> Option<&ChangedNotice> {
        let device = self.device.as_ref()?;
        self.state
            .stored
            .devices
            .get(&device.info.serial)?
            .notice
            .as_ref()
    }

    fn set_changed_notice(&mut self, notice: Option<ChangedNotice>, now: Instant) -> Vec<Event> {
        let Some(device) = self.device.as_mut() else {
            return Vec::new();
        };
        if notice.is_none() {
            device.told = None;
        }
        let seen = self
            .state
            .stored
            .devices
            .entry(device.info.serial.clone())
            .or_default();
        if seen.notice == notice {
            return Vec::new();
        }
        seen.notice.clone_from(&notice);
        self.state.touch(now);
        vec![Event::DeviceChanged { notice }]
    }

    fn mark_named_pumps(&mut self) -> Vec<Event> {
        let Some(device) = &self.device else {
            return Vec::new();
        };
        let serial = device.info.serial.clone();
        let marks = self.config.pump_marks.get(&serial);
        let named: Vec<u8> = Fan::all()
            .filter(|fan| {
                marks.is_none_or(|marks| !marks.contains_key(&(fan.number() as u8)))
                    && coldplate_ipc::is_pump(None, &device.names.get(NameSlot::Fan(*fan)))
            })
            .map(|fan| fan.number() as u8)
            .collect();
        if named.is_empty() {
            return Vec::new();
        }
        let mut changed = self.config.clone();
        let marks = changed.pump_marks.entry(serial).or_default();
        for fan in named {
            marks.insert(fan, true);
        }
        match self.commit(changed) {
            Ok(_) => vec![self.pump_marks_event()],
            Err(message) => {
                self.events.note(&message);
                Vec::new()
            }
        }
    }

    fn mark_pump(&mut self, fan: u8, pump: Option<bool>) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        if Fan::from_number(usize::from(fan)).is_none() {
            return Outcome::failed(trf("There is no fan {0}.", &[&fan]));
        }
        let serial = device.info.serial.clone();
        let mut changed = self.config.clone();
        let marks = changed.pump_marks.entry(serial.clone()).or_default();
        match pump {
            Some(pump) => marks.insert(fan, pump),
            None => marks.remove(&fan),
        };
        if marks.is_empty() {
            changed.pump_marks.remove(&serial);
        }
        if pump != Some(true)
            && let Err(message) = self.remote_settings(None, None)
        {
            return Outcome::failed(message);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.mark_named_pumps();
        Outcome::done(vec![self.pump_marks_event()])
    }

    fn watch_device(
        &mut self,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Result<Vec<Event>, DeviceError> {
        let Some(device) = &self.device else {
            return Ok(Vec::new());
        };
        let serial = device.info.serial.clone();
        let mut last = self.state.stored.devices.get(&serial).cloned();
        let kept_firmware = last.as_ref().map(|last| last.firmware);
        let Some((seen, keep)) =
            guard::look(&mut last, &mut self.restart_pending, status, &|checksum| {
                device.written.contains(&checksum)
            })
        else {
            return Ok(Vec::new());
        };
        if let Some(device) = self.device.as_mut()
            && let Some(shown) = device
                .written
                .iter()
                .rposition(|checksum| *checksum == status.settings_checksum)
        {
            device.written.drain(..shown);
        }
        let mut events = Vec::new();
        let mut seen = seen;
        if seen.restarted || seen.other_settings {
            events.extend(self.read_again(port)?);
            self.observe_alarm(&mut events);
        }
        if let Some(device) = self.device.as_mut()
            && !seen.restarted
            && seen.other_settings
            && device.written.contains(&device.settings.checksum())
        {
            seen.other_settings = false;
            device.told = None;
        }
        self.watch_save(status.settings_checksum, now);
        if let Some(last) = last {
            self.state.stored.devices.insert(serial, last);
        }
        if keep {
            self.state.touch(now);
        }
        if seen.restarted && !self.fresh {
            self.reopen = true;
        }
        self.fresh = false;
        if seen.restarted {
            // i18n: a line of the event log; {0} is how many times the device has started in its life
            self.events.note(&trf(
                "The OCTO started again (start {0})",
                &[&status.starts],
            ));
        }
        if let Some((from, to)) = seen.firmware_changed {
            // i18n: a line of the event log; {0} and {1} are firmware version numbers
            self.events.note(&trf(
                "The OCTO's firmware changed from {0} to {1}.",
                &[&from, &to],
            ));
        }
        if kept_firmware != Some(status.firmware) && !versions::OCTO.knows(status.firmware) {
            // i18n: a line of the event log; {0} lists firmware version numbers such as "1021", {1} is a firmware version number
            self.events.note(&trf(
                "Coldplate was tested on firmware {0}; this OCTO runs {1}. Its settings layout was checked and fits.",
                &[&versions::OCTO.tested_text(), &status.firmware],
            ));
        }
        if seen.other_settings && !self.state.holds_settings() {
            events.extend(self.compare_with_profile(seen, status, port, now));
        }
        Ok(events)
    }

    fn watch_taken(&mut self, status: &Status) {
        for ((count, sent), shown) in self
            .not_taken
            .iter_mut()
            .zip(self.sent_software)
            .zip(&status.software_sensors)
        {
            *count = if sent && shown.is_none() {
                count.saturating_add(1)
            } else {
                0
            };
        }
        if self.not_taken_noted || self.not_taken.iter().all(|count| *count < NOT_TAKEN_AFTER) {
            return;
        }
        self.not_taken_noted = true;
        let sensors: Vec<String> = (1..=SoftwareSensor::COUNT)
            .zip(self.not_taken)
            .filter(|(_, count)| *count >= NOT_TAKEN_AFTER)
            .map(|(number, _)| number.to_string())
            .collect();
        // i18n: a line of the event log; {0} is a number of status reports, about one a second; {1} lists software sensor numbers such as "1, 4"
        let line = trf(
            "The last {0} status reports of the OCTO show no value for software sensors Coldplate sends values to ({1}). Fans that follow them run at fallback power.",
            &[&NOT_TAKEN_AFTER, &sensors.join(", ")],
        );
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &line);
        self.doer.notify(&Note {
            source: "device-state",
            // i18n: the title of a notification
            title: &tr("The OCTO does not take software sensor values"),
            text: &line,
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
    }

    fn read_again(&mut self, port: &mut dyn Port) -> Result<Vec<Event>, DeviceError> {
        let Some(device) = self.device.as_mut() else {
            return Ok(Vec::new());
        };
        let mut events = Vec::new();
        let settings = port.read_settings()?;
        if settings != device.settings {
            device.settings = settings;
            events.push(Event::Settings {
                report: hex::encode(device.settings.as_report()),
            });
            events.push(Self::profiles_event(device));
        }
        let names = port.read_names()?;
        if names != device.names {
            device.names = names;
            events.push(Event::Names {
                report: hex::encode(device.names.as_report()),
            });
            events.extend(self.mark_named_pumps());
        }
        Ok(events)
    }

    fn compare_with_profile(
        &mut self,
        seen: guard::Seen,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Vec<Event> {
        let restarted = seen.restarted;
        let Some(device) = &self.device else {
            return Vec::new();
        };
        let active = device.settings.get(Setting::ActiveProfile);
        let stored = u8::try_from(active)
            .ok()
            .filter(|profile| (1..=PROFILE_COUNT).contains(profile))
            .and_then(|profile| Some((profile, device.profiles.load(profile).ok().flatten()?)))
            .and_then(|(profile, report)| Some((profile, Settings::from_report(&report).ok()?)));
        let Some((profile, mut stored)) = stored else {
            // i18n: a line of the event log; {0} is the number the device gives as its active profile
            self.events.note(&trf(
                "The OCTO has settings Coldplate did not write, with profile {0}, which Coldplate does \
                 not keep.",
                &[&active],
            ));
            return Vec::new();
        };
        let _ = stored.set(Setting::ActiveProfile, active);
        if stored == device.settings {
            // i18n: a line of the event log; {0} is the number of a device profile
            self.events.note(&trf(
                "The OCTO has settings Coldplate did not write; they are those of profile {0}.",
                &[&profile],
            ));
            return self.set_changed_notice(None, now);
        }
        let serial = device.info.serial.clone();
        match profiles::keep_found(&self.folders.found, &serial, device.settings.as_report()) {
            Ok(None) => {}
            // i18n: a line of the event log; {0} is a file
            Ok(Some(path)) => self.events.note(&trf(
                "Kept a copy of the OCTO's settings as found in {0}.",
                &[&path.display()],
            )),
            // i18n: a line of the event log; {0} says what went wrong
            Err(error) => self.events.note(&trf(
                "Cannot keep a copy of the OCTO's settings: {0}",
                &[&error],
            )),
        }
        let marks = self.config.pump_marks.get(&serial);
        let notice = ChangedNotice {
            restarted,
            profile,
            differences: (stored.differences(&device.settings).len().max(1)) as u32,
            pumps: guard::pump_floors(&device.settings, &stored, &device.names, &|fan| {
                marks.and_then(|marks| marks.get(&fan).copied())
            }),
            firmware: seen.firmware_changed,
        };
        let names = device.names.clone();
        let name = |fan: u8| {
            Fan::from_number(usize::from(fan))
                .map(|fan| names.get(NameSlot::Fan(fan)))
                .unwrap_or_default()
        };
        let waiting = self.changed_notice().is_some();
        let told_already = device
            .told
            .as_ref()
            .is_some_and(|told| notice.pumps.iter().all(|pump| told.contains(pump)));
        if !restarted
            && told_already
            && (waiting || self.config.service.restart == RestartChoice::Nothing)
        {
            return if waiting {
                self.set_changed_notice(Some(notice), now)
            } else {
                Vec::new()
            };
        }
        let mut said = notice.text(&name);
        if let Some(device) = self.device.as_mut() {
            device.told = Some(notice.pumps.clone());
        }
        if let Some(programs) = self.other_writers(port) {
            said = format!("{said} {programs}");
        }
        self.events
            .note_as(coldplate_ipc::Category::Warning.name(), &said);
        let too_often = self.put_back_too_often(now);
        match self.config.service.restart {
            RestartChoice::Nothing => Vec::new(),
            RestartChoice::PutBack if too_often => {
                // i18n: a line of the event log
                self.events.note(&tr(
                    "The OCTO was given other settings again and again; Coldplate asks instead of putting the profile back.",
                ));
                self.ask_about(notice, &said, now)
            }
            RestartChoice::PutBack if self.changed_notice().is_some() => {
                self.ask_about(notice, &said, now)
            }
            RestartChoice::PutBack => {
                self.put_backs.push_back(now);
                let mut events = self.put_profile_back(profile, status, port, now);
                let line = if events.is_empty() {
                    events = self.ask_about(notice, &said, now);
                    // i18n: a line of the event log and a notification; {0} is the number of a device profile
                    trf(
                        "Profile {0} could not be put back on the OCTO.",
                        &[&profile],
                    )
                } else {
                    // i18n: a line of the event log and a notification; {0} is the number of a device profile
                    trf("Profile {0} was put back on the OCTO.", &[&profile])
                };
                self.events.note(&line);
                self.doer.notify(&Note {
                    source: "device-settings",
                    title: &tr("The OCTO had other settings"),
                    text: &format!("{said} {line}"),
                    category: coldplate_ipc::Category::Warning,
                    marked: false,
                    shown: Shown::For(30),
                });
                events
            }
            RestartChoice::Ask => self.ask_about(notice, &said, now),
        }
    }

    fn other_writers(&mut self, port: &mut dyn Port) -> Option<String> {
        let mut programs = crate::host::fan_programs(&self.doer.processes());
        programs.extend(port.holders());
        programs.sort();
        programs.dedup();
        (!programs.is_empty()).then(|| {
            // i18n: added to what the event log and a notification say when the device has settings
            // i18n: Coldplate did not write; {0} is a list of program names, such as "fan2go, liquidctl"
            trf(
                "Programs running now that can change them: {0}.",
                &[&programs.join(", ")],
            )
        })
    }

    fn put_back_too_often(&mut self, now: Instant) -> bool {
        while self
            .put_backs
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) > PUT_BACK_SPAN)
        {
            self.put_backs.pop_front();
        }
        self.put_backs.len() >= PUT_BACK_LIMIT
    }

    fn ask_about(&mut self, notice: ChangedNotice, said: &str, now: Instant) -> Vec<Event> {
        if self.changed_notice().is_some() {
            return self.set_changed_notice(Some(notice), now);
        }
        self.doer.notify(&Note {
            source: "device-settings",
            title: &tr("The OCTO had other settings"),
            // i18n: a notification; {0} is whole sentences on how the device's settings differ from its profile, {1} the profile's number
            text: &trf(
                "{0} Open Coldplate to put profile {1} back or keep them.",
                &[&said, &notice.profile],
            ),
            category: coldplate_ipc::Category::Warning,
            marked: false,
            shown: Shown::Stays,
        });
        self.set_changed_notice(Some(notice), now)
    }

    fn put_profile_back(
        &mut self,
        profile: u8,
        status: &Status,
        port: &mut dyn Port,
        now: Instant,
    ) -> Vec<Event> {
        let back = self.alarms_back(port);
        if self.alarms_pending() {
            return back;
        }
        let Some(device) = self.device.as_mut() else {
            return back;
        };
        let risks = Self::profile_alarms(device, profile, Some(status));
        match Self::load_profile(device, port, profile) {
            Ok(loaded) => {
                let mut events = back;
                events.extend(loaded);
                device.save_at = Some(now + SAVE_DELAY);
                self.warn_profile_alarms(profile, &risks);
                events.extend(self.set_changed_notice(None, now));
                events
            }
            Err(message) => {
                self.events
                    // i18n: a line of the event log; {0} says what went wrong
                    .note(&trf("Cannot write to the OCTO: {0}", &[&message]));
                back
            }
        }
    }

    fn save_config(&self, config: &Config) -> Result<(), String> {
        match &self.config_path {
            Some(path) => config
                .save(path)
                // i18n: {0} is a file, {1} what the system said went wrong
                .map_err(|error| trf("Cannot save {0}: {1}", &[&path.display(), &error])),
            None => Ok(()),
        }
    }

    fn software_sensors_event(&self) -> Event {
        Event::SoftwareSensors {
            quadros: self.config.quadro_feeds.clone(),
            sources: self.config.software_sensors.to_vec(),
            scaling: self.config.software_scaling.to_vec(),
            units: self.software_units(),
        }
    }

    fn description_event(&self) -> Option<Event> {
        let device = self.device.as_ref()?;
        Some(Event::DeviceDescription {
            description: self
                .config
                .descriptions
                .get(&device.info.serial)
                .cloned()
                .unwrap_or_default(),
        })
    }

    fn set_description(&mut self, description: String) -> Outcome {
        let Some(device) = &self.device else {
            return Outcome::failed(tr("No OCTO is connected."));
        };
        let serial = device.info.serial.clone();
        let mut changed = self.config.clone();
        if description.is_empty() {
            changed.descriptions.remove(&serial);
        } else {
            changed.descriptions.insert(serial, description);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        Outcome::done(self.description_event().into_iter().collect())
    }

    fn set_software_scaling(&mut self, sensor: u8, scaling: SensorScaling) -> Outcome {
        let Some(sensor) = SoftwareSensor::from_number(usize::from(sensor)) else {
            return Outcome::failed(trf("There is no software sensor {0}.", &[&sensor]));
        };
        if !scaling.scale.is_finite() || !scaling.offset.is_finite() {
            return Outcome::failed(tr("The scale and the offset have to be numbers."));
        }
        if self.config.software_sensors[sensor.index()].is_none() {
            return Outcome::failed(tr(
                "Choose what feeds the software sensor before its multiplier and offset.",
            ));
        }
        let mut changed = self.config.clone();
        changed.software_scaling[sensor.index()] = scaling;
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        Outcome::done(vec![self.software_sensors_event()])
    }

    fn profiles_event(device: &Device) -> Event {
        let active = device.settings.get(Setting::ActiveProfile);
        let saved = (1..=PROFILE_COUNT)
            .map(|profile| device.profiles.saved_at(profile))
            .collect();
        let device_matches_active = u8::try_from(active)
            .ok()
            .and_then(|profile| device.profiles.load(profile).ok().flatten())
            .and_then(|report| Settings::from_report(&report).ok())
            .is_some_and(|mut stored| {
                stored.set(Setting::ActiveProfile, active).is_ok() && stored == device.settings
            });
        Event::Profiles {
            saved,
            device_matches_active,
            names: (1..=PROFILE_COUNT)
                .map(|profile| device.profiles.name(profile))
                .collect(),
        }
    }

    pub fn handle(
        &mut self,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        self.handle_from(0, request, port, None, now)
    }

    pub(crate) fn octo_changed_since(&self, queued: Instant) -> bool {
        self.octo_changed.is_some_and(|changed| queued <= changed)
    }

    fn targets_octo(&self, request: &Request) -> bool {
        match request {
            Request::SetSpeedScale { key, .. } => key.starts_with("octo/"),
            Request::RunAction { index } => self
                .config
                .play
                .actions
                .get(*index as usize)
                .is_some_and(|action| matches!(action.action, Action::SwitchProfile { .. })),
            Request::SetSettings { .. }
            | Request::ApplyOcto { .. }
            | Request::WriteSettings { .. }
            | Request::SetName { .. }
            | Request::SetSoftwareSensor { .. }
            | Request::SetSoftwareSensorScale { .. }
            | Request::SetDeviceDescription { .. }
            | Request::SaveProfile { .. }
            | Request::SwitchProfile { .. }
            | Request::RenameProfile { .. }
            | Request::CopyFanToProfiles { .. }
            | Request::SetGlobalProfiles { .. }
            | Request::RemoveGlobalProfile { .. }
            | Request::SwitchGlobalProfile { .. }
            | Request::PressHotkey { .. }
            | Request::MarkPump { .. }
            | Request::KeepDeviceSettings
            | Request::ReadState
            | Request::ConfirmState { .. }
            | Request::ResolveAlarm { .. }
            | Request::ForgetAlarms { .. }
            | Request::SetOverride { .. }
            | Request::SetStripOverride { .. }
            | Request::LinkStripOverride { .. }
            | Request::LinkOverride { .. }
            | Request::SetScreenArea { .. }
            | Request::ShareScreen { .. }
            | Request::SetSoundSource { .. }
            | Request::SetSoundInput { .. } => true,
            _ => false,
        }
    }

    fn first_octo(&mut self, client: u64) -> &OctoBinding {
        self.octo_clients
            .entry(client)
            .or_insert(if self.device.is_some() {
                OctoBinding::Seen(self.octo_connection)
            } else {
                OctoBinding::Waiting
            })
    }

    fn use_octo(&mut self, client: u64, connection: u64, serial: Option<&str>) -> Outcome {
        let current = self
            .device
            .as_ref()
            .map(|device| device.info.serial.as_str());
        if connection != self.octo_connection || serial != current {
            if client != 0 {
                self.octo_clients.insert(client, OctoBinding::Refused);
            }
            return Outcome::failed(Self::other_octo());
        }
        if client != 0 {
            self.octo_clients
                .insert(client, OctoBinding::Seen(connection));
        }
        Outcome::done(Vec::new())
    }

    fn other_octo() -> String {
        tr(
            "The OCTO connection changed. Reconnect to the service and check the device before retrying.",
        )
    }

    pub fn handle_from(
        &mut self,
        client: u64,
        request: Request,
        port: Option<&mut dyn Port>,
        queued: Option<Instant>,
        now: Instant,
    ) -> Outcome {
        if self.targets_octo(&request) {
            if queued.is_some_and(|at| self.octo_changed_since(at)) {
                let message = octo_changed_message();
                if client == 0 {
                    self.note(&message);
                }
                return Outcome::failed(message);
            }
            if client != 0 {
                let current = self.octo_connection;
                match self.first_octo(client) {
                    OctoBinding::Waiting => {}
                    OctoBinding::Seen(connection) if *connection == current => {}
                    _ => return Outcome::failed(Self::other_octo()),
                }
            }
        }
        let before = self.profile_status();
        let mut outcome = self.answer_request(client, request, port, now);
        if let Some(event) = self.stop_unused_screen() {
            outcome.broadcast.push(event);
        }
        self.tell_profile_status(before, &mut outcome.broadcast);
        if !self.has_device()
            && outcome.broadcast.iter().any(|e| {
                matches!(
                    e,
                    Event::Overrides { .. }
                        | Event::SoftwareSensors { .. }
                        | Event::GlobalProfiles { .. }
                        | Event::Hotkeys { .. }
                )
            })
            && !outcome
                .broadcast
                .iter()
                .any(|e| matches!(e, Event::Service { .. }))
        {
            outcome.broadcast.push(self.service_event());
        }
        outcome
    }

    fn answer_request(
        &mut self,
        client: u64,
        request: Request,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        let held = port.is_some() && self.listening.pending();
        let port = port.filter(|_| !held);
        match request {
            Request::Subscribe => {
                if client != 0 {
                    self.first_octo(client);
                }
                Outcome {
                    broadcast: Vec::new(),
                    reply: self.snapshot(),
                }
            }
            Request::UseOcto { connection, serial } => {
                self.use_octo(client, connection, serial.as_deref())
            }
            Request::SetLeakshieldFeed { .. } => Outcome::failed(tr("No LEAKSHIELD is available.")),
            Request::ReadAquaeroSettings { .. }
            | Request::SetAquaeroMode { .. }
            | Request::SetAquaeroAssignment { .. }
            | Request::SetAquaeroSharedAssignment { .. }
            | Request::SetAquaeroPreset { .. }
            | Request::SetAquaeroSharedPreset { .. }
            | Request::SetAquaeroSharedTarget { .. }
            | Request::SetAquaeroTarget { .. }
            | Request::SetAquaeroSharedPoint { .. }
            | Request::SetAquaeroSharedPointTemperature { .. }
            | Request::SetAquaeroPointTemperature { .. }
            | Request::SetAquaeroPoint { .. } => Outcome::failed(tr("No aquaero is available.")),
            Request::ReadD5NextSettings { .. }
            | Request::CalibrateD5Next { .. }
            | Request::SetD5NextAlarmLimit { .. }
            | Request::SetD5NextLighting { .. }
            | Request::SetD5NextFan { .. } => Outcome::failed(tr("No D5 NEXT is available.")),
            Request::Farbwerk360Settings { .. } => {
                Outcome::failed(tr("No farbwerk 360 is available."))
            }
            Request::HighFlowSettings { .. } | Request::HighFlowVolume { .. } => {
                Outcome::failed(tr("No high flow NEXT is available."))
            }
            Request::ReadQuadroSettings { .. }
            | Request::ApplyQuadroSettings { .. }
            | Request::ReadQuadroNames { .. }
            | Request::ApplyQuadroNames { .. } => Outcome::failed(tr("No QUADRO is available.")),
            Request::Quit => {
                self.quit = true;
                Outcome::done(Vec::new())
            }
            Request::SetIcon { .. } => Outcome::done(Vec::new()),
            Request::SetPageValues { pages } => {
                if self.page_values.get(&client) != Some(&pages) {
                    self.page_values.insert(client, pages);
                    self.rediscover |= self.old_scale_listing_changes();
                    self.note_old_scale_uses();
                }
                let mut reply = vec![Event::Done];
                if !self.rediscover {
                    reply.push(Event::HostSensors {
                        sensors: self.host_sensors.clone(),
                    });
                }
                Outcome {
                    broadcast: Vec::new(),
                    reply,
                }
            }
            Request::NewWebPassword => self.new_web_password(),
            Request::SetHomeAssistant { settings } => self.set_home_assistant(settings),
            Request::MakeWaterDifference { room, water } => {
                self.make_water_difference(&room, water)
            }
            Request::SupplyHomeAssistantValue { id, reading } => {
                self.supply_reading(id, reading, now)
            }
            Request::ResetHomeAssistantInput { id } => self.reset_remote_input(&id),
            Request::NewHomeAssistantKey => self.new_home_assistant_key(),
            Request::HomeAssistantPairing => self.home_assistant_pairing(),
            Request::SetQuadroFeeds {
                target,
                before,
                after,
            } => self.set_quadro_feeds(target, before, after),
            Request::SetSoftwareSensor { sensor, source } => {
                self.set_software_sensor(sensor, source, port, now)
            }
            Request::SetSoftwareSensorScale {
                sensor,
                scale,
                offset,
            } => self.set_software_scaling(sensor, SensorScaling { scale, offset }),
            Request::SetDeviceDescription { description } => self.set_description(description),
            Request::RenameProfile { profile, name } => {
                let Some(device) = self.device.as_ref() else {
                    return Outcome::failed(tr("No device is connected."));
                };
                if let Err(message) = Self::check_profile(profile) {
                    return Outcome::failed(message);
                }
                match device.profiles.rename(profile, &name) {
                    Ok(()) => Outcome::done(vec![Self::profiles_event(device)]),
                    Err(error) => Outcome::failed(trf("Cannot save the profile: {0}", &[&error])),
                }
            }
            Request::SetInputs { inputs } => self.set_inputs(inputs),
            Request::SetInput { id, value } => match self.set_input(&id, value, now) {
                Ok(()) => Outcome::done(Vec::new()),
                Err(message) => Outcome::failed(message),
            },
            Request::PressControl { input, control } => {
                match self.press_control(&input, &control, now) {
                    Ok(()) => Outcome::done(Vec::new()),
                    Err(message) => Outcome::failed(message),
                }
            }
            Request::SetVirtualSensors { sensors } => self.set_virtual_sensors(sensors),
            Request::SetActions { actions } => self.set_actions(actions),
            Request::PlaySound { sound } => {
                if crate::sounds::NAMES.contains(&crate::sounds::current(&sound)) {
                    self.doer.sound(&sound);
                    Outcome::done(Vec::new())
                } else {
                    Outcome::failed(tr("There is no such sound."))
                }
            }
            Request::RunAction { index } => {
                let index = index as usize;
                if index >= self.config.play.actions.len() {
                    return Outcome::failed(tr("There is no such output action."));
                }
                if !self.running().outputs {
                    return Outcome::failed(tr("The output actions are switched off."));
                }
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs());
                self.runtime.ran(index, time);
                let (mut events, refused) = self.run_action(index, 1.0, time, port, now);
                events.push(self.actions_event());
                match refused {
                    None => Outcome::done(events),
                    Some(message) => Outcome {
                        broadcast: events,
                        ..Outcome::failed(message)
                    },
                }
            }
            Request::TestBlock {
                sensor,
                action,
                block,
            } => {
                let action = action.map(|index| index as usize);
                if self
                    .runtime
                    .test(&self.config.play, sensor.as_deref(), action, block)
                {
                    Outcome::done(Vec::new())
                } else {
                    Outcome::failed(tr("There is no such data source block."))
                }
            }
            Request::SetGlobalProfiles { profiles } => self.set_global_profiles(profiles),
            Request::SwitchGlobalProfile { profile, again } => {
                let chosen = if again { Chosen::Again } else { Chosen::Hand };
                match self.switch_global(profile, chosen, port, now) {
                    Ok(events) => Outcome::done(events),
                    Err(message) => Outcome::failed(message),
                }
            }
            Request::RemoveGlobalProfile { profile } => self.remove_global_profile(profile, now),
            Request::SetHotkeys { hotkeys } => self.set_hotkeys(hotkeys),
            Request::PressHotkey { hotkey } => self.press_hotkey(&hotkey, port, now),
            Request::SetOverride { fan, settings } => self.set_override(fan, settings),
            Request::ReadState => self.recover_state(None, port),
            Request::ConfirmState { recovery } => self.recover_state(Some(recovery), port),
            Request::ResolveAlarm {
                recovery,
                switch_on,
            } => self.resolve_alarm(port, recovery, switch_on),
            Request::ForgetAlarms { alarms, confirmed } => {
                self.forget_alarms(alarms, confirmed, port, held, now)
            }
            Request::CopyFanToProfiles { .. } if self.alarms_pending() => {
                Outcome::failed(self.alarm_blocked())
            }
            Request::CopyFanToProfiles { fan, confirmed } => self.copy_fan(fan, confirmed),
            Request::SetStripOverride { strip, settings } => {
                self.set_strip_override(strip, settings)
            }
            Request::LinkStripOverride { strip } => self.link_strip_override(strip),
            Request::LinkOverride {
                fan,
                input_offset,
                output_offset,
                output_scale,
            } => self.link_override(fan, [input_offset, output_offset, output_scale]),
            Request::BindHotkeys => {
                if self.config.play.hotkeys.is_empty() {
                    Outcome::failed(tr("There are no hotkeys to ask the desktop for."))
                } else {
                    Outcome::done(Vec::new())
                }
            }
            Request::RememberOcto {
                serial,
                replacing,
                connection,
                review,
            } => self.remember_octo(
                serial,
                replacing.as_deref(),
                connection,
                review.as_deref(),
                now,
            ),
            Request::SetService { settings } => self.set_service(settings),
            Request::SetSpeedScale { key, action } => self.set_speed_scale(key, action),
            Request::MarkPump { fan, pump } => self.mark_pump(fan, pump),
            Request::SetScreenArea { led, area } => self.set_screen_area(led, area),
            Request::ShareScreen { on } => self.share_screen(on),
            Request::SetSoundSource { led, source } => self.set_sound_source(led, 0, source),
            Request::SetSoundInput { led, slot, source } => {
                self.set_sound_source(led, slot, source)
            }
            Request::KeepDeviceSettings => {
                if let Err(message) = self.remote_settings(None, None) {
                    return Outcome::failed(message);
                }
                if self.device.is_none() {
                    return Outcome::failed(tr("No OCTO is connected."));
                }
                if self.changed_notice().is_some() {
                    // i18n: a line of the event log
                    self.events.note(&tr(
                        "The OCTO keeps the settings it has, at the user's word.",
                    ));
                    self.cancel_device_profile();
                }
                Outcome::done(self.set_changed_notice(None, now))
            }
            Request::SetAccounts { accounts } => self.set_accounts(accounts),
            Request::TestAccount { kind, name } => self.test_account(kind, &name),
            Request::SetLogs { logs } => self.set_logs(client, logs),
            Request::ClearLog { log } => self.erase(client, log, None),
            Request::DeleteLogData {
                log,
                value,
                from,
                to,
            } => self.erase(client, log, Some((value, from, to))),
            Request::ExportLogData {
                log,
                value,
                from,
                to,
                path,
                format,
                name,
                unit,
                factor,
                offset,
            } => {
                if !self.logs.contains(&log) {
                    return Outcome::failed(tr("There is no such data log."));
                };
                if to < from {
                    return Outcome::failed(tr("That is not a stretch of the log."));
                }
                if !path.is_absolute() {
                    return Outcome::failed(trf(
                        "Cannot write {0}: {1}",
                        &[
                            &path.display(),
                            &tr("the path is not a full one, beginning with /"),
                        ],
                    ));
                }
                if self.exporting.len() >= 2
                    || self.automatic.writing(&path)
                    || self.exporting.iter().any(|(writing, _)| writing == &path)
                {
                    return Outcome::failed(tr(
                        "An export is already writing this file or two exports are running. Try again when one finishes.",
                    ));
                }
                let files = match self.logs.read(&log) {
                    Ok(files) => files,
                    Err(message) => return Outcome::failed(message),
                };
                let file = Exported {
                    name: if name.is_empty() { value.clone() } else { name },
                    log,
                    value,
                    unit,
                    scale: (factor, offset),
                };
                let written = path.clone();
                let thread = std::thread::Builder::new()
                    .name(EXPORT_THREAD.into())
                    .spawn(move || {
                        let files = files
                            .recv()
                            .map_err(|_| io::Error::other(crate::storage::stopped()))?;
                        file.write(&files, from, to, &written, format)
                    });
                match thread {
                    Ok(thread) => {
                        self.exporting.push((path, thread));
                        Outcome::done(Vec::new())
                    }
                    Err(error) => Outcome::failed(trf(
                        "Cannot write {0}: {1}",
                        &[&crate::portal::outside(&path).display(), &error],
                    )),
                }
            }
            Request::DescribeLogValue { query, log, value } => {
                self.read_log(client, &log, Read::Held { query, value }, None)
            }
            Request::SetExports { exports } => self.set_exports(exports),
            Request::QueryLog {
                query,
                log,
                values,
                from,
                to,
                points,
                replaces,
            } => {
                if values.len() > MOST_VALUES || to < from {
                    return Outcome::failed(tr("That is not a stretch of the log."));
                }
                let read = Read::Series {
                    query,
                    values,
                    from,
                    to,
                    points: points as usize,
                };
                self.read_log(client, &log, read, replaces)
            }
            request => {
                if held {
                    // i18n: why a change to the device is refused for now
                    return Outcome::failed(tr(
                        "Not sent: the OCTO's last status report was short or showed firmware below 1000.",
                    ));
                }
                let Some(port) = port else {
                    return Outcome::failed(tr("No device is connected."));
                };
                let back = self.alarms_back(port);
                if self.alarms_pending() {
                    return Outcome {
                        broadcast: back,
                        ..Outcome::failed(self.alarm_blocked())
                    };
                }
                let Some(device) = self.device.as_mut() else {
                    return Outcome::failed(tr("No device is connected."));
                };
                if matches!(request, Request::ApplyOcto { .. } | Request::SetName { .. }) {
                    let mut outcome = self.apply_octo(request, port, now);
                    outcome.broadcast.splice(..0, back);
                    return outcome;
                }
                let before = device.settings.clone();
                let switches = matches!(request, Request::SwitchProfile { .. });
                let replaces = matches!(request, Request::WriteSettings { .. });
                let asked = self
                    .state
                    .stored
                    .devices
                    .get(&device.info.serial)
                    .and_then(|seen| seen.notice.as_ref())
                    .map(|notice| notice.profile);
                let mut warned = None;
                if let Request::SwitchProfile { profile, alarm_now } = request {
                    let risks = Self::profile_alarms(device, profile, self.reading.0.as_ref());
                    let active = device.settings.get(Setting::ActiveProfile) == i32::from(profile);
                    if asked == Some(profile) || alarm_now {
                        warned = Some((profile, risks));
                    } else if !risks.is_empty() && !active {
                        return Outcome {
                            broadcast: back,
                            reply: vec![
                                Event::ProfileAlarms {
                                    profile,
                                    risks: risks.iter().map(ToString::to_string).collect(),
                                },
                                Event::Done,
                            ],
                        };
                    }
                }
                if switches {
                    self.pending_profiles.remove(&device.info.serial);
                    self.pending_profiles.remove("");
                    if let Err(message) = Self::look_before_switching(port, true) {
                        return Outcome {
                            broadcast: back,
                            ..Outcome::failed(message)
                        };
                    }
                }
                let answer = match request {
                    Request::SwitchProfile { profile, .. } if asked == Some(profile) => {
                        Self::load_profile(device, port, profile)
                    }
                    request => self.handle_device_request(request, port),
                };
                match answer {
                    Ok(answered) => {
                        let Some(device) = self.device.as_mut() else {
                            return Outcome::failed(tr("No OCTO is connected."));
                        };
                        let mut events = back;
                        events.extend(answered);
                        let wrote = device.settings != before;
                        if wrote {
                            device.save_at = Some(now + SAVE_DELAY);
                        }
                        if let Some((profile, risks)) = warned.filter(|_| wrote) {
                            self.warn_profile_alarms(profile, &risks);
                        }
                        if replaces {
                            self.cancel_device_profile();
                        }
                        if switches {
                            events.extend(self.set_changed_notice(None, now));
                        }
                        Outcome::done(events)
                    }
                    Err(message) => Outcome {
                        broadcast: back,
                        ..Outcome::failed(message)
                    },
                }
            }
        }
    }

    fn copy_fan(&mut self, fan: u8, confirmed: bool) -> Outcome {
        let Some(device) = self.device.as_ref() else {
            return Outcome::failed(tr("No device is connected."));
        };
        let Some(copied) = Fan::from_number(usize::from(fan)) else {
            // i18n: {0} is a number
            return Outcome::failed(trf("There is no fan output {0}.", &[&fan]));
        };
        let active = device.settings.get(Setting::ActiveProfile);
        let marks = self.config.pump_marks.get(&device.info.serial);
        let (mut profiles, mut skipped, mut lowered, mut copies) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for profile in 1..=PROFILE_COUNT {
            if i32::from(profile) == active {
                continue;
            }
            let before = match device.profiles.load(profile) {
                Ok(Some(report)) => match Settings::from_report(&report) {
                    Ok(before) => before,
                    Err(error) => {
                        return Outcome::failed(trf(
                            "The stored profile is damaged: {0}",
                            &[&error],
                        ));
                    }
                },
                Ok(None) => {
                    skipped.push(profile);
                    continue;
                }
                Err(error) => {
                    return Outcome::failed(trf("Cannot read the profile: {0}", &[&error]));
                }
            };
            let mut after = before.clone();
            for setting in fan_settings(copied) {
                if let Err(error) = after.set(setting, device.settings.get(setting)) {
                    return Outcome::failed(error.to_string());
                }
            }
            for each in Fan::all() {
                if let Some((lowest, kept)) = guard::lowered(&after, &before, each) {
                    let number = each.number() as u8;
                    let mark = marks.and_then(|marks| marks.get(&number)).copied();
                    lowered.push(coldplate_ipc::CopyFloor {
                        profile,
                        fan: number,
                        lowest,
                        kept,
                        pump: coldplate_ipc::is_pump(mark, &device.names.get(NameSlot::Fan(each))),
                    });
                }
            }
            profiles.push(profile);
            copies.push((profile, after));
        }
        if profiles.is_empty() {
            // i18n: an answer to a request to copy a fan's settings into the other device profiles
            return Outcome::failed(tr("No other device profile is stored to copy into."));
        }
        lowered.sort_by_key(|row| (!row.pump, row.profile, row.fan));
        let copy = |stored: bool| Event::FanCopy {
            fan,
            profiles: profiles.clone(),
            lowered: lowered.clone(),
            skipped: skipped.clone(),
            stored,
        };
        if !confirmed {
            return Outcome {
                broadcast: Vec::new(),
                reply: vec![copy(false), Event::Done],
            };
        }
        for (_, after) in &copies {
            if let Err(message) = self.remote_settings(Some(after), None) {
                return Outcome::failed(message);
            }
        }
        for (profile, after) in &copies {
            if let Err(error) = device.profiles.save(*profile, after.as_report()) {
                return Outcome::failed(trf("Cannot save the profile: {0}", &[&error]));
            }
        }
        let listed: Vec<String> = profiles.iter().map(ToString::to_string).collect();
        // i18n: a line of the event log; {0} is the name of a fan output, {1} numbers of device profiles such as "2, 3, 4"
        let line = trf(
            "The settings of {0} were copied into device profiles {1}.",
            &[
                &in_quotes(&device.names.get(NameSlot::Fan(copied))),
                &listed.join(", "),
            ],
        );
        let profiles_event = Self::profiles_event(device);
        let reply = vec![copy(true), Event::Done];
        self.events.note(&line);
        Outcome {
            broadcast: vec![profiles_event],
            reply,
        }
    }

    fn set_software_sensor(
        &mut self,
        sensor: u8,
        source: Option<String>,
        port: Option<&mut dyn Port>,
        now: Instant,
    ) -> Outcome {
        let Some(sensor) = SoftwareSensor::from_number(usize::from(sensor)) else {
            return Outcome::failed(trf("There is no software sensor {0}.", &[&sensor]));
        };
        if let Some(problem) = source.as_deref().and_then(values::feed_problem) {
            return Outcome::failed(problem);
        }
        let host = match &source {
            None => None,
            Some(id) => match self.host_sensors.iter().find(|host| &host.id == id) {
                Some(host) => Some(host.clone()),
                None => {
                    return Outcome::failed(trf(
                        "This machine has no sensor {0}.",
                        &[&in_quotes(id)],
                    ));
                }
            },
        };

        self.remember_software_units(now);
        let mut changed = self.config.clone();
        if source.is_none() {
            changed.software_scaling[sensor.index()] = SensorScaling::NONE;
        }
        changed.software_sensors[sensor.index()] = source;
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.remember_software_units(now);
        let broadcast = vec![self.software_sensors_event()];

        if !self.alarms_pending()
            && let (Some(host), Some(port), Some(device)) = (host, port, self.device.as_ref())
            && !device.save_held
        {
            let name: String = host
                .name
                .chars()
                .filter(|c| (' '..='~').contains(c))
                .take(MAX_NAME_LEN)
                .collect();
            let slot = NameSlot::SoftwareSensor(sensor);
            if device.names.get(slot) != name {
                let mut outcome = self.apply_octo(
                    Request::SetName {
                        slot: slot.to_string(),
                        name,
                    },
                    port,
                    now,
                );
                outcome.broadcast.splice(..0, broadcast);
                return outcome;
            }
        }
        Outcome::done(broadcast)
    }

    pub(crate) fn keep_latest_status(
        &mut self,
        latest: &mut Option<Vec<u8>>,
        report: Vec<u8>,
    ) -> Result<(), DeviceError> {
        if let Some(older) = latest.replace(report) {
            self.hear_status(&older)?;
        }
        Ok(())
    }

    fn hear_status(&mut self, raw: &[u8]) -> Result<bool, DeviceError> {
        let look = versions::look(raw, STATUS_REPORT_ID, FIRMWARE_OFFSET, STATUS_REPORT_LEN);
        match self.listening.hear(look) {
            Some(Err(not)) => Err(DeviceError::NotRunning(not)),
            None => Ok(look == Look::NotAStatus),
            Some(Ok(_)) => Ok(true),
        }
    }

    pub fn sample(
        &mut self,
        time: u64,
        report: Option<&[u8]>,
        measured: Vec<Option<i64>>,
        port: Option<&mut dyn Port>,
    ) -> Result<Vec<Event>, DeviceError> {
        self.quadro_packets.clear();
        let mut port = port;
        let now = Instant::now();
        if let Some(raw) = report
            && !self.hear_status(raw)?
        {
            return Ok(Vec::new());
        }
        if self.started.is_none() {
            self.started = Some(time);
            self.running_from = Some(time);
            self.awake_from = Some(time);
            let hold = self.config.service.wake_hold;
            self.alerts_from = Some(time + u64::from(hold));
            if hold > 0 {
                // i18n: a line of the event log; {0} is a number of seconds
                self.events.note(&trf(
                    "Output actions that alert wait {0} s after the service started.",
                    &[&hold],
                ));
            }
        }
        let status = report.and_then(|report| Status::parse(report).ok());
        self.note_failures();

        let mut host = measured;
        host.resize(self.hardware.len(), None);
        let alarm = status
            .as_ref()
            .map(|status| i64::from(Self::alarm_level(status)) * 100);
        host.push(alarm.filter(|_| self.device.is_some()));
        let profile = self
            .device
            .as_ref()
            .map(|device| i64::from(device.settings.get(Setting::ActiveProfile)) * 100);
        host.push(profile);
        host.push(Some(if self.active_profile == 0 {
            -100
        } else {
            i64::from(self.active_profile) * 100
        }));

        let last = self.history.back().map(|last| last.time);
        let slept = last.is_some_and(|last| time > last + SLEEP_GAP);
        if self.asleep && slept {
            self.asleep = false;
            self.woke = true;
        }
        if let Some(last) = last
            && (slept || time <= last)
        {
            self.clear_readings();
            let follow = |at: u64| (at + time).saturating_sub(last + 1);
            self.alerts_from = self.alerts_from.map(follow);
            self.hold_until = self.hold_until.map(follow);
            if time <= last {
                self.running_from = self.running_from.map(follow);
                self.awake_from = self.awake_from.map(follow);
            }
        }
        if std::mem::take(&mut self.hold_from_next) {
            self.hold_until = Some(time + MAINTENANCE_HOLD);
        }
        if std::mem::take(&mut self.woke) {
            self.alerts_from = Some(time + u64::from(self.config.service.wake_hold));
            self.awake_from = Some(time);
        }
        let seconds_since = |from: Option<u64>| {
            from.map(|from| {
                i64::try_from(time.saturating_sub(from)).unwrap_or(i64::MAX / 100) * 100
            })
        };
        host.push(seconds_since(self.running_from));
        host.push(seconds_since(self.awake_from));
        host.push(Some(if self.device.is_some() { 100 } else { 0 }));
        let running = self.running();

        let reached = self.remote_sample(&mut host, now);
        let unsafe_link = self.assistant.problem.is_some();
        let first_input = host.len();
        let inputs: Vec<Option<i64>> = self
            .config
            .play
            .inputs
            .iter()
            .zip(&self.input_values)
            .map(|(input, value)| input.active.then_some((value * 100.0).round() as i64))
            .collect();
        if running.inputs {
            host.extend(&inputs);
        } else {
            host.extend(inputs.iter().map(|_| None));
        }

        let first_virtual = host.len();
        self.virtual_last
            .resize(self.config.play.sensors.len(), None);
        host.extend(self.virtual_last.iter().copied());
        for (index, sensor) in self.config.play.sensors.iter().enumerate() {
            if reached.blocks(&format!("host/{}", sensor.host_id())) {
                host[first_virtual + index] = None;
            }
        }
        let processes: HashSet<String> =
            if (running.virtual_sensors || running.outputs || running.profiles)
                && Runtime::needs_processes(&self.config.play)
            {
                self.doer.processes()
            } else {
                HashSet::new()
            };
        let mut stored_changed = false;
        for (index, sensor) in self.config.play.sensors.iter().enumerate() {
            let slot = first_virtual + index;
            if !running.virtual_sensors {
                continue;
            }
            if !sensor.active {
                host[slot] = None;
                continue;
            }
            let value = {
                let read = |id: &str| {
                    Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                        .and_then(|source| source.read(status.as_ref(), &host))
                };
                if reached.missing(sensor, &read) {
                    host[slot] = None;
                    continue;
                }
                self.runtime.sensor(
                    index,
                    sensor,
                    &read,
                    &processes,
                    &mut self.state.stored.blocks,
                    &mut stored_changed,
                )
            };
            let hundredths = value
                .map(|value| (value * 100.0).round())
                .filter(|hundredths| hundredths.abs() < VIRTUAL_LIMIT)
                .map(|hundredths| hundredths as i64);
            if let (Some(hundredths), true) = (hundredths, sensor.keep) {
                let kept = hundredths as f64 / 100.0;
                if self.state.stored.kept.get(&sensor.id) != Some(&kept) {
                    self.state.stored.kept.insert(sensor.id.clone(), kept);
                    stored_changed = true;
                }
            }
            host[slot] = hundredths;
        }
        self.virtual_last = host[first_virtual..].to_vec();
        let device_host = if running.virtual_sensors {
            std::borrow::Cow::Borrowed(&host)
        } else {
            let mut frozen = host.clone();
            frozen[first_virtual..].fill(None);
            std::borrow::Cow::Owned(frozen)
        };

        self.prepare_quadro_feeds(&device_host);
        let mut watched = Vec::new();
        if let (Some(port), Some(status)) = (port.as_deref_mut(), status.as_ref()) {
            watched = self.watch_device(status, port, now)?;
            watched.extend(self.watch_forgetting(status, port, now));
        }
        if let (Some(status), true) = (status.as_ref(), port.is_some() && self.device.is_some()) {
            self.watch_taken(status);
        }
        let mut sent = [false; SoftwareSensor::COUNT];
        if let Some(port) = port.as_deref_mut()
            && self.feeds_software_sensors()
        {
            let mut values = self.software_sensor_values(&device_host);
            if unsafe_link {
                for (value, id) in values.iter_mut().zip(&self.config.software_sensors) {
                    if id
                        .as_ref()
                        .is_some_and(|id| reached.blocks(&format!("host/{id}")))
                    {
                        *value = None;
                    }
                }
            }
            if let Some(status) = status.as_ref() {
                self.protect_sensors(&reached, status, now, &mut values);
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "software sensor values, sent with each sample"
            )]
            port.send_software_sensors(&values)?;
            sent = values.map(|value| value.is_some());
        }
        self.sent_software = sent;
        if let (Some(port), Some(status), true) =
            (port.as_deref_mut(), status.as_ref(), self.device.is_some())
        {
            let wanted = {
                let mut seen = std::borrow::Cow::Borrowed(device_host.as_ref());
                if !running.inputs {
                    seen.to_mut()[first_input..first_input + inputs.len()].copy_from_slice(&inputs);
                }
                let read = |id: &str| {
                    if unsafe_link && reached.blocks(id) {
                        return None;
                    }
                    Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                        .and_then(|source| source.read(Some(status), &seen))
                };
                self.overrides_now(&read)
            };
            let held = status.overrides();
            let firmware = self
                .device
                .as_ref()
                .map_or(0, |device| device.info.firmware);
            if wanted != held && firmware < OCTO_OVERRIDE_FROM {
                if !std::mem::replace(&mut self.overrides_held_noted, true) {
                    // i18n: a line of the event log; {0} is the firmware version the OCTO reports, {1} a version number such as 1017
                    self.events.note(&trf(
                        "The OCTO reports firmware {0}; Coldplate sends override packets only from firmware {1} on, so none is sent.",
                        &[&firmware, &OCTO_OVERRIDE_FROM],
                    ));
                }
            } else if wanted != held {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "overrides, sent when they differ from what the OCTO holds"
                )]
                port.send_overrides(&wanted)?;
            }
        }
        let exports_changed = self.record(time, status.as_ref(), &host);

        self.reading = (status.clone(), host.clone());
        let mut events = watched;
        events.extend(self.retry_octo(now));
        events.extend(self.deliveries());
        if exports_changed {
            events.push(self.exports_event());
        }
        let profiles_before = self.profile_status();
        if running.profiles
            && let Some(start) = self.start_profile.take()
            && !self.config.play.profiles.automatic
        {
            match self.switch_global(start, Chosen::Start, lend(&mut port), now) {
                Ok(changed) => events.extend(changed),
                Err(message) => self
                    .events
                    // i18n: a line of the event log; the profile is a global profile, {0} says what went wrong
                    .note(&trf("Cannot switch profile: {0}", &[&message])),
            }
        }
        {
            let read = |id: &str| {
                Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                    .and_then(|source| source.read(status.as_ref(), &host))
            };
            self.runtime.note_reads(&self.config.play, &read);
        }
        if running.outputs {
            let held = self.hold_until.is_some_and(|until| time < until);
            let alerts_wait = self.asleep || self.alerts_from.is_some_and(|from| time < from);
            let due = {
                let read = |id: &str| {
                    Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                        .and_then(|source| source.read(status.as_ref(), &host))
                };
                let mut actions = std::borrow::Cow::Borrowed(self.config.play.actions.as_slice());
                if unsafe_link {
                    for action in actions.to_mut() {
                        if reached.unsafe_action(action) {
                            action.active = false;
                        }
                    }
                }
                self.runtime.actions(
                    &actions,
                    time,
                    &read,
                    &processes,
                    &mut self.state.stored.blocks,
                    &mut stored_changed,
                    held,
                    alerts_wait,
                )
            };
            for (index, id) in due.unread {
                self.note_unread(index, &id);
            }
            let any_ran = !due.run.is_empty();
            for (index, value) in due.run {
                let (ran, _) = self.run_action(index, value, time, lend(&mut port), now);
                events.extend(ran);
            }
            if any_ran {
                events.push(self.actions_event());
            }
        }
        if running.profiles {
            let (wanted, met) = {
                let read = |id: &str| {
                    Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                        .and_then(|source| source.read(status.as_ref(), &host))
                };
                let mut profiles = std::borrow::Cow::Borrowed(&self.config.play.profiles);
                if unsafe_link {
                    for rule in &mut profiles.to_mut().rules {
                        if rule
                            .conditions
                            .iter()
                            .any(|condition| reached.unsafe_condition(condition))
                        {
                            rule.conditions.clear();
                        }
                    }
                }
                self.runtime.profile(
                    &profiles,
                    time,
                    self.doer.clock(),
                    &read,
                    &processes,
                    self.active_profile,
                )
            };
            if met != self.rules_met {
                self.rules_met.clone_from(&met);
                events.push(Event::Rules { met });
            }
            if let Some(profile) = wanted.filter(|profile| *profile != self.active_profile) {
                match self.switch_global(profile, Chosen::Rule, lend(&mut port), now) {
                    Ok(changed) => events.extend(changed),
                    Err(message) => self
                        .events
                        // i18n: a line of the event log; the profile is a global profile, {0} says what went wrong
                        .note(&trf("Cannot switch profile: {0}", &[&message])),
                }
            }
        }
        if running.profiles
            && status.is_some()
            && let Some(port) = port
        {
            events.extend(self.pending_device_profiles(port, now));
        }
        self.tell_profile_status(profiles_before, &mut events);
        if last.is_some_and(|last| time != last.saturating_add(1)) {
            self.break_speed_runs();
        }
        self.sample_scales(status.as_ref(), now, &mut events);
        if let Some(read) = self.mark_read(status.as_ref(), now) {
            events.push(read);
        }
        if stored_changed {
            self.state.touch(now);
        }
        if self.state.stored.shutdowns > 0
            && !self.config.service.maintenance
            && self
                .started
                .is_some_and(|started| time >= started + SHUTDOWN_GUARD)
        {
            self.state.stored.shutdowns = 0;
            self.state.touch(now);
        }
        if let Err(error) = self.state.save_if_due(now) {
            eprintln!("cannot keep the state: {error}");
        }

        let sample = Sample {
            time,
            report: report.map(hex::encode),
            host,
        };
        self.history.push_back(sample.clone());
        while self.history.len() > HISTORY_LEN {
            self.history.pop_front();
        }
        events.insert(0, Event::Sample(sample));
        if !self.config.play.sensors.is_empty() || !self.config.play.actions.is_empty() {
            let (sensors, actions) = self.runtime.block_values();
            events.insert(
                1,
                Event::Blocks {
                    sensors,
                    actions,
                    waiting: if running.outputs {
                        self.runtime.waiting()
                    } else {
                        Vec::new()
                    },
                },
            );
        }
        Ok(events)
    }

    fn record(&mut self, time: u64, status: Option<&Status>, host: &[Option<i64>]) -> bool {
        let read = |id: &String| {
            Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                .and_then(|source| source.read(status, host))
        };
        let prune = time >= self.prune_at || time + PRUNE_INTERVAL < self.prune_at;
        if prune {
            self.prune_at = time + PRUNE_INTERVAL;
        }
        for log in &self.config.logs {
            self.logs.record(time, log, read, prune, &self.events);
        }

        if self.standing_by {
            return false;
        }
        let mut changed = false;
        let mut labels = None;
        for export in self.config.exports.iter().filter(|export| export.active) {
            let Some(target) = self.automatic.due(export, time) else {
                continue;
            };
            let labels = labels.get_or_insert_with(|| self.export_labels());
            let in_use = self
                .exporting
                .iter()
                .any(|(writing, _)| writing == &target.path);
            let snapshot = exports::Snapshot::capture(time, export, labels, read);
            changed |= self.automatic.submit(
                target,
                snapshot,
                in_use,
                &self.folders.exports,
                &self.events,
            );
        }
        changed
    }

    fn export_labels(&self) -> exports::Labels {
        let folder = self.device.as_ref().map(|device| {
            let serial = &device.info.serial;
            let description = self.config.descriptions.get(serial);
            values::device_folder(serial, description.map_or("", String::as_str))
        });
        let device = self
            .device
            .as_ref()
            .zip(folder.as_deref())
            .map(|(device, folder)| (folder, &device.names));
        values::catalogue(&self.host_sensors, device, &self.config.software_sensors)
            .into_iter()
            .rev()
            .map(|info| (info.id, (info.title, info.unit)))
            .collect()
    }

    fn software_sensor_values(
        &self,
        host: &[Option<i64>],
    ) -> [Option<SoftwareSensorValue>; SoftwareSensor::COUNT] {
        let followed = self
            .device
            .as_ref()
            .map(|device| followed_software_sensors(&device.settings))
            .unwrap_or_default();
        let mut values = [None; SoftwareSensor::COUNT];
        for (sensor, value) in values.iter_mut().enumerate() {
            let Some(id) = &self.config.software_sensors[sensor] else {
                continue;
            };
            if !values::can_feed_device(id) {
                continue;
            }
            let Some(index) = self.host_sensors.iter().position(|host| &host.id == id) else {
                continue;
            };
            let Some(hundredths) = host.get(index).copied().flatten() else {
                continue;
            };
            let unit = self.host_sensors[index].unit;
            if followed[sensor] && !values::fed_in_hundredths(unit) {
                continue;
            }
            *value = software_sensor_value(
                hundredths,
                self.host_sensors[index].unit,
                self.config.software_scaling[sensor],
            );
        }
        values
    }

    pub fn going_to_sleep(
        &mut self,
        port: Option<&mut dyn Port>,
    ) -> Result<Vec<Event>, DeviceError> {
        self.clear_readings();
        self.break_speed_runs();
        self.asleep = true;
        let stopped = self.stop_unused_screen();
        if let Some(device) = &mut self.device {
            device.saved = None;
        }
        // i18n: a line of the event log
        self.events.note(&tr("The computer is going to sleep."));
        let result = match port {
            Some(port) => {
                self.let_go_of_sound(port);
                self.save_now(port)
            }
            None => Ok(Vec::new()),
        };
        self.logs.flush(&self.events);
        self.automatic
            .flush(Instant::now() + crate::storage::SLEEP, &self.events);
        result.map(|mut events| {
            events.extend(stopped);
            events
        })
    }

    pub fn woke(&mut self) {
        self.clear_readings();
        self.break_speed_runs();
        self.asleep = false;
        self.woke = true;
        // i18n: a line of the event log; {0} is a number of seconds
        self.events.note(&trf(
            "The computer woke up. Output actions that alert wait {0} s.",
            &[&self.config.service.wake_hold],
        ));
    }

    pub fn keep_state(&mut self) {
        if self.state.blocked() {
            return;
        }
        if !self.state.stored.devices.is_empty() {
            self.state.touch(Instant::now());
        }
        if let Err(error) = self.state.save() {
            eprintln!("cannot keep the state: {error}");
        }
    }
}

struct Exported {
    log: String,
    value: String,
    name: String,
    unit: String,
    scale: (f64, f64),
}

impl Exported {
    fn write(
        &self,
        files: &LogFiles,
        from: u64,
        to: u64,
        path: &std::path::Path,
        format: LogFile,
    ) -> io::Result<()> {
        use std::io::Write as _;
        let mut out = io::BufWriter::new(fs::File::create(path)?);
        let (factor, offset) = self.scale;
        let shown = |reading: f64| {
            let text = format!("{:.3}", reading * factor + offset);
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        match format {
            LogFile::Csv => {
                out.write_all(logfile::csv_heading([self.name.as_str()]).as_bytes())?;
                files.readings(&self.value, from, to, |time, reading| {
                    writeln!(out, "{time},{}", shown(reading))
                })?;
            }
            LogFile::Xml => {
                out.write_all(logfile::xml_begin(from, to).as_bytes())?;
                out.write_all(
                    logfile::xml_series(&self.log, &self.value, &self.name, &self.unit).as_bytes(),
                )?;
                files.readings(&self.value, from, to, |time, reading| {
                    out.write_all(logfile::xml_value(time, shown(reading)).as_bytes())
                })?;
                out.write_all(logfile::XML_SERIES_END.as_bytes())?;
                out.write_all(logfile::XML_END.as_bytes())?;
            }
        }
        out.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use coldplate_ipc::SettingChange;
    use coldplate_ipc::graph::{Block, Graph, Input, Kind, Missing};
    use coldplate_ipc::octo::{Change, Review};
    use coldplate_ipc::{Category, MailAccount, MqttAccount, SoundSource};
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::octo::{
        Effect, FanMode, LedField, NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID,
        SETTINGS_REPORT_LEN, STATUS_REPORT_ID, STATUS_REPORT_LEN, TemperatureSensor,
    };

    use super::alarms::FORGET_WITHIN;
    use super::*;
    use crate::play::Clock;
    use crate::{curve, fans};

    #[derive(Default)]
    struct FakeDoer {
        done: Rc<RefCell<Vec<String>>>,
    }

    impl Doer for FakeDoer {
        fn sound(&mut self, sound: &str) {
            self.done.borrow_mut().push(format!("sound {sound}"));
        }

        fn notify(&mut self, note: &Note) {
            let kind = if note.marked { "message" } else { "notify" };
            let shown = match note.shown {
                Shown::For(seconds) => format!("for {seconds} s"),
                Shown::Stays => "stays".to_string(),
            };
            self.done.borrow_mut().push(format!(
                "{kind} {:?} {shown} from {}: {}: {}",
                note.category, note.source, note.title, note.text
            ));
        }

        fn journal(&mut self, source: &str, text: &str, category: Category) {
            self.done
                .borrow_mut()
                .push(format!("journal {category:?} {source}: {text}"));
        }

        fn start_unit(&mut self, unit: &str) {
            self.done.borrow_mut().push(format!("unit {unit}"));
        }

        fn command(&mut self, command: &str) {
            self.done.borrow_mut().push(format!("command {command}"));
        }

        fn power(&mut self, what: Power, _action: &str) {
            self.done.borrow_mut().push(format!("power {what:?}"));
        }

        fn mail(&mut self, account: &MailAccount, mail: &Mail, _: Errand) {
            self.done
                .borrow_mut()
                .push(format!("mail via {}: {}", account.server, mail.subject));
        }

        fn mqtt(&mut self, account: &MqttAccount, message: &Message, _: Errand) {
            self.done
                .borrow_mut()
                .push(format!("mqtt via {} {}", account.server, message.topic));
        }

        fn processes(&mut self) -> HashSet<String> {
            HashSet::new()
        }

        fn clock(&self) -> Clock {
            Clock {
                seconds: 12 * 3600,
                weekday: 0,
            }
        }
    }

    struct FakePort {
        settings: Settings,
        names: Names,
        log: Vec<String>,
        looked: Vec<String>,
        sent: Vec<[Option<SoftwareSensorValue>; SoftwareSensor::COUNT]>,
        overrides: Vec<[Override; OVERRIDE_CHANNELS]>,
        screen: Vec<[u8; coldplate_proto::octo::SCREEN_PACKET_LEN]>,
        sound: Vec<[[u8; 4]; LedController::COUNT]>,
        fail_lighting: bool,
        fail_writes: bool,
        lose_answers: bool,
        fail_reads: bool,
        fail_saves: bool,
        fail_names: bool,
        lose_names_reply: bool,
        unplug_after_settings: bool,
    }

    impl FakePort {
        fn new() -> Self {
            let mut settings = vec![0u8; SETTINGS_REPORT_LEN];
            settings[0] = SETTINGS_REPORT_ID;
            settings[2] = 2;
            settings[0x65C] = 1;
            seal_report(&mut settings);
            let mut names = vec![0u8; NAMES_REPORT_LEN];
            names[0] = NAMES_REPORT_ID;
            seal_report(&mut names);
            Self {
                settings: Settings::from_report(&settings).unwrap(),
                names: Names::from_report(&names).unwrap(),
                log: Vec::new(),
                looked: Vec::new(),
                sent: Vec::new(),
                overrides: Vec::new(),
                screen: Vec::new(),
                sound: Vec::new(),
                fail_lighting: false,
                fail_writes: false,
                lose_answers: false,
                fail_reads: false,
                fail_saves: false,
                fail_names: false,
                lose_names_reply: false,
                unplug_after_settings: false,
            }
        }
    }

    impl Port for FakePort {
        fn read_settings(&mut self) -> Result<Settings, DeviceError> {
            if self.fail_reads {
                return Err(DeviceError::Io(io::Error::other("the read failed")));
            }
            Ok(self.settings.clone())
        }

        fn write_settings(&mut self, settings: &Settings) -> Result<(), DeviceError> {
            if self.fail_writes {
                self.log.push("refused settings".into());
                return Err(DeviceError::Io(io::Error::other("the write failed")));
            }
            self.settings = settings.clone();
            self.log.push("write settings".into());
            if self.unplug_after_settings {
                self.fail_reads = true;
                self.fail_names = true;
            }
            if self.lose_answers {
                return Err(DeviceError::Io(io::Error::other("the read-back failed")));
            }
            Ok(())
        }

        fn read_names(&mut self) -> Result<Names, DeviceError> {
            self.looked.push("read names".into());
            if self.unplug_after_settings && self.fail_reads {
                return Err(DeviceError::Io(io::Error::other("unplugged")));
            }
            Ok(self.names.clone())
        }

        fn query(&mut self) -> Result<u8, DeviceError> {
            self.looked.push("query".into());
            if self.fail_reads {
                return Err(DeviceError::Io(io::Error::other("the query failed")));
            }
            Ok(self.settings.get(Setting::ActiveProfile) as u8)
        }

        fn write_names(&mut self, names: &Names) -> Result<(), DeviceError> {
            if self.fail_names {
                return Err(DeviceError::Io(io::Error::other("name transfer failed")));
            }
            self.names = names.clone();
            self.log.push("write names".into());
            if self.lose_names_reply {
                return Err(DeviceError::Io(io::Error::other("name read-back failed")));
            }
            Ok(())
        }

        fn save(&mut self) -> Result<(), DeviceError> {
            if self.fail_saves {
                return Err(DeviceError::Io(io::Error::other("the save failed")));
            }
            self.log.push("save".into());
            Ok(())
        }

        fn send_software_sensors(
            &mut self,
            values: &[Option<SoftwareSensorValue>; SoftwareSensor::COUNT],
        ) -> Result<(), DeviceError> {
            self.sent.push(*values);
            Ok(())
        }

        fn send_overrides(
            &mut self,
            overrides: &[Override; OVERRIDE_CHANNELS],
        ) -> Result<(), DeviceError> {
            self.overrides.push(*overrides);
            Ok(())
        }

        fn send_screen(
            &mut self,
            packet: &[u8; coldplate_proto::octo::SCREEN_PACKET_LEN],
            _timeout: std::time::Duration,
        ) -> Result<(), DeviceError> {
            self.screen.push(*packet);
            if self.fail_lighting {
                return Err(DeviceError::Io(io::Error::other("screen stalled")));
            }
            Ok(())
        }
        fn send_sound(
            &mut self,
            levels: &[[u8; 4]; LedController::COUNT],
        ) -> Result<(), DeviceError> {
            self.sound.push(*levels);
            if self.fail_lighting {
                return Err(DeviceError::Io(io::Error::other("sound stalled")));
            }
            Ok(())
        }
    }

    struct Fixture {
        session: Session,
        port: FakePort,
        start: Instant,
        _dir: tempfile::TempDir,
        config_path: PathBuf,
        done: Rc<RefCell<Vec<String>>>,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config/engine.toml");
        let host_sensors = vec![
            HostSensorInfo {
                id: "hwmon/cpu/temp1".into(),
                name: "cpu Tctl".into(),
                unit: Unit::Celsius,
                folder: Vec::new(),
            },
            HostSensorInfo {
                id: "nvidia/gpu0/temperature".into(),
                name: "NVIDIA GeForce RTX 5090 with a long name".into(),
                unit: Unit::Celsius,
                folder: Vec::new(),
            },
            HostSensorInfo {
                id: "cpu/load".into(),
                name: "CPU load".into(),
                unit: Unit::Percent,
                folder: Vec::new(),
            },
            HostSensorInfo {
                id: "hwmon/board/fan1".into(),
                name: "Board fan".into(),
                unit: Unit::Rpm,
                folder: Vec::new(),
            },
        ];
        let done = Rc::new(RefCell::new(Vec::new()));
        let mut session = Session::new(
            Config::default(),
            Some(config_path.clone()),
            Folders::apart(dir.path(), &dir.path().join("data"), dir.path()),
            host_sensors,
            Box::new(FakeDoer {
                done: Rc::clone(&done),
            }),
        );
        let mut port = FakePort::new();
        session
            .connected(
                &mut port,
                DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                },
            )
            .unwrap();
        Fixture {
            session,
            port,
            start: Instant::now(),
            _dir: dir,
            config_path,
            done,
        }
    }

    fn set(name: &str, value: i32) -> Request {
        Request::SetSettings {
            changes: vec![SettingChange {
                name: name.into(),
                value,
            }],
        }
    }

    fn fan8_power(port: &FakePort) -> i32 {
        port.settings
            .get(Setting::PowerPreset(Fan::from_number(8).unwrap()))
    }

    fn seen_device(product: u16, serial: &str, name: &str) -> SeenDevice {
        SeenDevice {
            usb_port: String::new(),
            product,
            serial: serial.into(),
            name: name.into(),
            kind: String::new(),
            supported: true,
            kernel_driver: false,
            hwmon: None,
            unreachable: false,
            reading: String::new(),
            feed_problem: String::new(),
            aquaero_monitor: None,
            aquaero_read_only: false,
            aquaero_source: String::new(),
            aquaero: None,
            quadro_target: None,
            leak_feed: None,
        }
    }

    #[test]
    fn a_leakshield_can_receive_d5_pump_speed_and_flow_but_never_the_fan_or_stale_values() {
        use coldplate_ipc::leakshield::{Sources, Values};
        use coldplate_proto::d5next::{ChannelStatus, Status, USB_PRODUCT_ID};

        let mut f = fixture();
        let serial = "00000-00010";
        f.session
            .seen
            .push(seen_device(USB_PRODUCT_ID, serial, "D5 NEXT"));
        let mut pump = Status {
            pump: ChannelStatus {
                rpm: 2840,
                ..Default::default()
            },
            fan: ChannelStatus {
                rpm: 1820,
                ..Default::default()
            },
            flow_decilitres_per_hour: Some(1245),
            ..Default::default()
        };
        f.session
            .set_hardware(crate::d5next::sensors(serial).collect());
        f.session.reading.1 = crate::d5next::values(Some(&pump)).collect();
        let id = crate::readings::serial_id(serial);
        let mut sources = Sources {
            pump: Some(format!("host/d5next/{id}/pump/speed")),
            flow: Some(format!("host/d5next/{id}/flow")),
        };
        let stale = f.session.leak_inputs(|_, _| false);
        assert!(f.session.leak_values(&sources, &stale).is_err());
        let inputs = f
            .session
            .leak_inputs(|product, s| product == USB_PRODUCT_ID && s == serial);
        assert_eq!(
            f.session.leak_values(&sources, &inputs).unwrap(),
            Values {
                rpm: Some(2840),
                flow: Some(1245)
            }
        );
        let expansion = crate::aquaero::usb_sensors(
            "00000-00003",
            std::iter::once(crate::aquaero::Slot::Temperature(8)),
        );
        f.session
            .set_hardware(expansion.chain(crate::d5next::sensors(serial)).collect());
        assert_eq!(
            f.session.leak_values(&sources, &inputs).unwrap(),
            Values {
                rpm: Some(2840),
                flow: Some(1245)
            }
        );
        f.session
            .set_hardware(crate::d5next::sensors(serial).collect());
        pump.flow_decilitres_per_hour = None;
        f.session.reading.1 = crate::d5next::values(Some(&pump)).collect();
        assert!(f.session.leak_values(&sources, &inputs).is_err());
        sources.flow = None;
        sources.pump = Some(format!("host/d5next/{id}/fan/speed"));
        assert!(f.session.leak_values(&sources, &inputs).is_err());
    }

    #[test]
    fn leakshield_uses_only_the_chosen_aquastream_even_if_another_has_the_same_serial() {
        use coldplate_ipc::leakshield::{Sources, Values};
        use coldplate_proto::{aquastream, aquastream_xt};

        let mut f = fixture();
        let serial = "00014-00000";
        let mut xt = seen_device(aquastream_xt::USB_PRODUCT_ID, serial, "aquastream XT");
        xt.hwmon = Some(coldplate_ipc::LinuxSensors {
            chip: "hwmon/xt".into(),
            usb_problem: String::new(),
            port: String::new(),
        });
        f.session.seen = vec![
            xt,
            seen_device(aquastream::USB_PRODUCT_ID, serial, "aquastream ULTIMATE"),
        ];
        let linux = [("fan1", Unit::Rpm), ("flow1", Unit::LitrePerHour)].map(|(slot, unit)| {
            HostSensorInfo {
                id: format!("hwmon/xt/{slot}"),
                name: slot.into(),
                unit,
                folder: Vec::new(),
            }
        });
        f.session.set_hardware(
            crate::aquastream::sensors(serial)
                .chain(crate::aquastream_xt::sensors(serial))
                .chain(linux)
                .collect(),
        );
        let mut pump = aquastream::Status::default();
        pump.pump.rpm = 4795;
        pump.fan.rpm = 1873;
        pump.flow_decilitres_per_hour = Some(1045);
        let sample = |pump_rpm| {
            let xt = aquastream_xt::Status {
                pump_rpm,
                fan_rpm: Some(1700),
                ..Default::default()
            };
            crate::aquastream::values(Some(&pump))
                .chain(crate::aquastream_xt::values(Some(&xt)))
                .chain([Some(3100 * 100), Some(100 * 100)])
                .collect::<Vec<_>>()
        };
        f.session.reading.1 = sample(Some(3846));
        let id = crate::readings::serial_id(serial);
        let mut sources = Sources {
            pump: Some(format!("host/aquastreamxt/{id}/pump/speed")),
            flow: Some(format!("host/aquastreamultimate/{id}/flow")),
        };
        let inputs = f.session.leak_inputs(|_, s| s == serial);
        assert!(inputs.iter().any(|i| i.id == "host/hwmon/xt/fan1"));
        assert!(!inputs.iter().any(|i| i.id.ends_with("/fan/speed")
            || i.id.ends_with("/flow1")
            || i.id == format!("host/aquastreamxt/{id}/flow")));
        assert_eq!(
            f.session.leak_values(&sources, &inputs).unwrap(),
            Values {
                rpm: Some(3846),
                flow: Some(1045)
            }
        );
        let stale_xt = f
            .session
            .leak_inputs(|product, _| product == aquastream::USB_PRODUCT_ID);
        assert!(f.session.leak_values(&sources, &stale_xt).is_err());
        for rpm in [None, Some(0), Some(999), Some(32767), Some(45_000_000)] {
            f.session.reading.1 = sample(rpm);
            assert!(f.session.leak_values(&sources, &inputs).is_err());
        }
        sources.pump = Some(format!("host/aquastreamultimate/{id}/pump/speed"));
        assert_eq!(
            f.session.leak_values(&sources, &stale_xt).unwrap().rpm,
            Some(4795)
        );
    }

    #[test]
    fn leakshield_stops_when_the_meter_model_changes_even_with_the_same_serial() {
        use coldplate_ipc::leakshield::Sources;
        use coldplate_proto::highflow_usb::{Status, USB_PRODUCT_ID};

        let mut f = fixture();
        let serial = "00016";
        let mut meter = seen_device(USB_PRODUCT_ID, serial, "MPS");
        meter.hwmon = Some(coldplate_ipc::LinuxSensors {
            chip: "hwmon/highflow".into(),
            usb_problem: String::new(),
            port: String::new(),
        });
        f.session.seen = vec![meter];
        let linux = HostSensorInfo {
            id: "hwmon/highflow/flow1".into(),
            name: "Flow".into(),
            unit: Unit::LitrePerHour,
            folder: Vec::new(),
        };
        f.session.set_hardware(
            crate::highflow_usb::sensors(serial)
                .chain([linux])
                .collect(),
        );
        let sample = |flow| {
            crate::highflow_usb::values(Some(&Status {
                flow_decilitres_per_hour: flow,
                ..Default::default()
            }))
            .chain([Some(7000)])
            .collect::<Vec<_>>()
        };
        let mut feed = crate::leakshield::Feeder::default();
        let mut shield = coldplate_proto::leakshield::Status::default();
        let sources = Sources {
            pump: None,
            flow: Some(format!(
                "host/highflow-usb/{}/flow",
                crate::readings::serial_id(serial)
            )),
        };
        f.session.reading.1 = sample(Some(0));
        feed.demo(&f.session, &mut shield, 100);
        let old = feed.state().unwrap().revision;
        assert!(feed.change(&f.session, old, Some(sources.clone())).is_err());
        let linux = Sources {
            pump: None,
            flow: Some("host/hwmon/highflow/flow1".into()),
        };
        assert_eq!(
            f.session
                .leak_values(&linux, &feed.state().unwrap().inputs)
                .unwrap()
                .flow,
            Some(700)
        );
        for name in ["high flow USB / MPS", "mps pressure"] {
            f.session.seen[0].name = name.into();
            let inputs = f.session.leak_inputs(|_, _| true);
            assert!(f.session.leak_values(&linux, &inputs).is_err());
            assert!(f.session.leak_values(&sources, &inputs).is_err());
        }
        f.session.seen[0].name = "mps flow 100".into();
        feed.demo(&f.session, &mut shield, 101);
        let revision = feed.state().unwrap().revision;
        assert_ne!(old, revision);
        for flow in [None, Some(0x7fff), Some(0xffff)] {
            f.session.reading.1 = sample(flow);
            assert!(
                feed.change(&f.session, revision, Some(sources.clone()))
                    .is_err()
            );
        }
        f.session.reading.1 = sample(Some(0));
        feed.change(&f.session, revision, Some(sources)).unwrap();
        feed.demo(&f.session, &mut shield, 102);
        assert_eq!(shield.flow_decilitres_per_hour, Some(0));
        f.session.seen[0].name = "high flow USB".into();
        f.session.reading.1 = sample(Some(5803));
        feed.demo(&f.session, &mut shield, 103);
        assert!(feed.state().unwrap().active.is_none());
        for time in 104..=113 {
            feed.demo(&f.session, &mut shield, time);
        }
        assert_eq!(shield.flow_decilitres_per_hour, Some(0));
    }

    #[test]
    fn a_leakshield_feed_needs_fresh_readings_and_a_new_start_after_sleep() {
        use coldplate_ipc::leakshield::{Sources, Values};

        let mut f = fixture();
        let mut feed = crate::leakshield::Feeder::default();
        let mut shield = coldplate_proto::leakshield::Status {
            firmware: 1018,
            ..Default::default()
        };
        let mut status = Status::parse(&status_report()).unwrap();
        status.serial = (12345, 42);
        status.flow_decilitres_per_hour = 1265;
        f.session.reading.0 = Some(status);
        let sources = Sources {
            flow: Some("octo/flow".into()),
            pump: None,
        };
        feed.demo(&f.session, &mut shield, 100);
        let rev = feed.state().unwrap().revision;
        assert_eq!(shield.flow_decilitres_per_hour, None);
        let bad = Sources {
            pump: Some("host/hwmon/board/fan1".into()),
            ..sources.clone()
        };
        assert!(feed.change(&f.session, rev, Some(bad)).is_err());
        feed.change(&f.session, rev, Some(sources.clone())).unwrap();
        feed.demo(&f.session, &mut shield, 101);
        let sent = feed.state().unwrap().sent.unwrap();
        assert_eq!(
            sent.values,
            Values {
                rpm: None,
                flow: Some(1265)
            }
        );
        assert!(!sent.confirmed);
        assert!(feed.change(&f.session, rev, None).is_err());
        feed.demo(&f.session, &mut shield, 102);
        assert!(feed.state().unwrap().sent.unwrap().confirmed);
        f.session
            .reading
            .0
            .as_mut()
            .unwrap()
            .flow_decilitres_per_hour = 1187;
        for time in 103..=110 {
            feed.demo(&f.session, &mut shield, time);
        }
        assert_eq!(shield.flow_decilitres_per_hour, Some(1265));
        feed.demo(&f.session, &mut shield, 111);
        assert_eq!(shield.flow_decilitres_per_hour, Some(1187));
        f.session.going_to_sleep(None).unwrap();
        feed.demo(&f.session, &mut shield, 112);
        assert!(feed.state().is_none());
        f.session.woke();
        feed.demo(&f.session, &mut shield, 113);
        assert!(feed.state().unwrap().active.is_none());
        assert!(feed.change(&f.session, rev, Some(sources.clone())).is_err());
        let rev = feed.state().unwrap().revision;
        feed.change(&f.session, rev, Some(sources.clone())).unwrap();
        feed.demo(&f.session, &mut shield, 123);
        assert!(feed.state().unwrap().active.is_none());
        let rev = feed.state().unwrap().revision;
        feed.change(&f.session, rev, Some(sources)).unwrap();
        f.session.reading.0 = None;
        feed.demo(&f.session, &mut shield, 124);
        assert!(feed.state().unwrap().active.is_none());
        assert!(feed.state().unwrap().sent.is_none());
    }

    #[test]
    fn quadro_packets_follow_only_the_saved_controller_after_restart_and_drop_missing_values() {
        use coldplate_ipc::quadro::{Feed, Feeds, Target};
        let mut f = fixture();
        let target = Target {
            serial: "00000-00004".into(),
            firmware: 1033,
            profile: Some(1),
            demo: false,
        };
        let other = Target {
            serial: "00000-00005".into(),
            ..target
        };
        let source = Feed {
            sensor: 16,
            source: "hwmon/cpu/temp1".into(),
            thousandths: 500,
            offset_hundredths: 500,
        };
        let mut set = Feeds {
            target: target.clone(),
            slots: Vec::new(),
        };
        let add = set.change(16, Some(source.clone()));
        assert_eq!(
            f.session.handle(add.clone(), None, f.start).reply,
            [Event::Done]
        );
        assert!(matches!(
            f.session.handle(add, None, f.start).reply[..],
            [Event::Failed { .. }]
        ));
        set.slots.push(source);
        f.session.config = Config::load_or_default(&f.config_path).unwrap();
        assert_eq!(f.session.config.quadro_feeds, [set.clone()]);
        let sample = |session: &mut Session, cpu| {
            session
                .sample(100, None, vec![cpu, Some(4000), None, None], None)
                .unwrap();
        };
        sample(&mut f.session, Some(5303));
        let mut expected = coldplate_proto::quadro::SoftwareValues::default();
        expected[15] = Some(Temperature(3151));
        assert_eq!(f.session.quadro_values(&target), Some(&expected));
        assert!(f.session.quadro_values(&other).is_none());
        for wrong in [
            Target {
                profile: Some(2),
                ..target.clone()
            },
            Target {
                firmware: 1034,
                ..target.clone()
            },
            Target {
                demo: true,
                ..target.clone()
            },
        ] {
            assert!(f.session.quadro_values(&wrong).is_none());
        }
        for lost in [None, Some(i64::MAX)] {
            sample(&mut f.session, lost);
            assert_eq!(f.session.quadro_values(&target), Some(&Default::default()));
        }
        f.session.config.service.monitor.quadro = false;
        sample(&mut f.session, Some(5300));
        assert!(f.session.quadro_values(&target).is_none());
        assert_eq!(
            f.session.handle(set.change(16, None), None, f.start).reply,
            [Event::Done]
        );
        assert!(
            Config::load_or_default(&f.config_path)
                .unwrap()
                .quadro_feeds
                .is_empty()
        );
    }

    #[test]
    fn a_setting_change_is_written_and_saved_once_things_are_quiet() {
        let mut f = fixture();
        f.session
            .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
        assert_eq!(fan8_power(&f.port), 500);
        assert_eq!(f.port.log, ["write settings"]);

        f.session
            .tick(
                Some(&mut f.port),
                f.start + SAVE_DELAY - Duration::from_millis(1),
            )
            .unwrap();
        assert_eq!(f.port.log, ["write settings"]);

        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);

        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);
    }

    #[test]
    fn a_pending_save_stays_with_each_octo_across_disconnects() {
        let mut f = fixture();
        let mut other = FakePort::new();
        let second = DeviceInfo {
            serial: "12345-00099".into(),
            ..octo()
        };
        let later = f.start + Duration::from_secs(1);
        f.session
            .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
        f.session.disconnected();
        f.session.connected(&mut other, second.clone()).unwrap();
        f.session
            .handle(set("fan8.power", 700), Some(&mut other), later);
        f.session.disconnected();

        f.session.connected(&mut f.port, octo()).unwrap();
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);
        f.session.disconnected();
        f.session.connected(&mut other, second).unwrap();
        f.session
            .tick(Some(&mut other), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(other.log, ["write settings"]);
        f.session
            .tick(Some(&mut other), later + SAVE_DELAY)
            .unwrap();
        assert_eq!(other.log, ["write settings", "save"]);
    }

    #[test]
    fn identical_reports_from_another_octo_do_not_release_a_save() {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 500));
        f.session.disconnected();
        let mut other = FakePort::new();
        other.settings = f.port.settings.clone();
        other.names = f.port.names.clone();
        let second = DeviceInfo {
            serial: "12345-00099".into(),
            ..octo()
        };
        f.session.connected(&mut other, second).unwrap();
        f.session.save_now(&mut other).unwrap();
        assert!(other.log.is_empty());
        f.session.disconnected();

        f.port
            .names
            .set(NameSlot::Fan(Fan::from_number(8).unwrap()), "Rear")
            .unwrap();
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log, ["write settings"]);
    }

    #[test]
    fn a_save_still_owed_at_a_disconnect_is_dropped_when_the_device_comes_back_changed() {
        let mut f = fixture();
        f.session
            .handle(set("fan8.power", 700), Some(&mut f.port), f.start);
        f.session.disconnected();
        let mut restarted = FakePort::new();
        f.session.connected(&mut restarted, octo()).unwrap();
        f.session
            .tick(Some(&mut restarted), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert!(restarted.log.is_empty(), "{:?}", restarted.log);
    }

    #[test]
    fn a_bad_request_is_refused_and_nothing_reaches_the_device() {
        let mut f = fixture();
        for request in [
            set("fan8.power", 10_001),
            Request::SetSettings {
                changes: vec![
                    SettingChange {
                        name: "fan8.power".into(),
                        value: 500,
                    },
                    SettingChange {
                        name: "fan8.mode".into(),
                        value: 99,
                    },
                ],
            },
            Request::WriteSettings {
                report: "0300".into(),
            },
            Request::SwitchProfile {
                profile: 5,
                alarm_now: false,
            },
        ] {
            let outcome = f
                .session
                .handle(request.clone(), Some(&mut f.port), f.start);
            assert!(
                matches!(outcome.reply.as_slice(), [Event::Failed { .. }]),
                "{request:?} was not refused"
            );
        }
        assert!(f.port.log.is_empty());
        assert_eq!(fan8_power(&f.port), 0);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert!(
            f.port.log.is_empty(),
            "a refused request must not lead to a save"
        );
    }

    fn reviewed(f: &Fixture, change: Change) -> Request {
        Request::ApplyOcto {
            review: Box::new(Review::new(&octo(), &f.port.settings, &f.port.names)),
            change,
        }
    }

    fn import(f: &Fixture, settings: &Settings, names: Option<&Names>) -> Request {
        reviewed(
            f,
            Change::Import {
                settings: hex::encode(settings.as_report()),
                names: names.map(|n| hex::encode(n.as_report())),
                lower: false,
                alarms: Vec::new(),
            },
        )
    }

    fn backup(f: &Fixture) -> (Settings, Names) {
        let mut settings = f.port.settings.clone();
        settings
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 500)
            .unwrap();
        let mut names = f.port.names.clone();
        for (index, slot) in NameSlot::all().into_iter().enumerate() {
            names.set(slot, &format!("Slot {index}")).unwrap();
        }
        (settings, names)
    }

    #[test]
    fn an_import_writes_one_names_report_preserving_the_second_flow_and_unknown_bytes() {
        let mut f = fixture();
        let (settings, mut names) = backup(&f);
        let mut raw = names.as_report().to_vec();
        raw[1] = 119;
        seal_report(&mut raw);
        let incoming = Names::from_report(&raw).unwrap();
        assert_eq!(NameSlot::all().len(), 42);
        let request = import(&f, &settings, Some(&incoming));
        let outcome = handle(&mut f, request);
        assert_eq!(outcome.reply, [Event::Done]);
        names.set(NameSlot::SecondFlow, "").unwrap();
        assert_eq!(f.port.names, names);
        assert_eq!(f.port.settings, settings);
        assert_eq!(f.port.log, ["write settings", "write names", "save"]);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        f.session.save_now(&mut f.port).unwrap();
        let again = import(&f, &settings, Some(&incoming));
        assert_eq!(handle(&mut f, again).reply, [Event::Done]);
        assert_eq!(f.port.log.len(), 3);
    }

    #[test]
    fn neither_report_is_written_for_a_stale_import_or_a_bad_last_name() {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        let mut changes = vec![("fan8".into(), "Rear".into())];
        changes.push(("flow".into(), "x".repeat(MAX_NAME_LEN + 1)));
        let mut invalid = names.as_report().to_vec();
        invalid[3 + 41 * 24] = 1;
        seal_report(&mut invalid);
        let bad = Names::from_report(&invalid).unwrap();
        for request in [
            import(&f, &settings, Some(&bad)),
            reviewed(&f, Change::Rename { changes }),
        ] {
            assert!(matches!(
                handle(&mut f, request).reply.as_slice(),
                [Event::Failed { .. }]
            ));
        }
        let stale = import(&f, &settings, Some(&names));
        f.port.names.set(NameSlot::Flow, "Changed").unwrap();
        let outcome = handle(&mut f, stale);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        assert!(outcome.broadcast.iter().any(|e| matches!(e, Event::Names { report } if report == &hex::encode(f.port.names.as_report()))));
        let mut wrong = import(&f, &settings, Some(&names));
        if let Request::ApplyOcto { review, .. } = &mut wrong {
            review.device.serial.push('1');
        }
        assert!(matches!(
            handle(&mut f, wrong).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn a_bad_setting_or_an_unreviewed_alarm_keeps_both_reports_unchanged() {
        let mut f = fixture();
        let (mut settings, names) = backup(&f);
        let mut bad = settings.as_report().to_vec();
        bad[6..8].copy_from_slice(&1001u16.to_be_bytes());
        seal_report(&mut bad);
        let bad = Settings::from_report(&bad).unwrap();
        settings.set(Setting::SignalOutput, 3).unwrap();
        for candidate in [bad, settings] {
            let request = import(&f, &candidate, Some(&names));
            assert!(matches!(
                handle(&mut f, request).reply.as_slice(),
                [Event::Failed { .. }]
            ));
        }
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn a_restore_rechecks_the_pump_and_its_leader_in_the_service() {
        let mut f = fixture();
        f.port
            .settings
            .set_mode(
                Fan::from_number(7).unwrap(),
                FanMode::Follows(Fan::from_number(8).unwrap()),
            )
            .unwrap();
        f.port
            .names
            .set(NameSlot::Fan(Fan::from_number(7).unwrap()), "Pump")
            .unwrap();
        connect_again(&mut f);
        let (settings, _) = backup(&f);
        let request = reviewed(
            &f,
            Change::Restore {
                settings: hex::encode(settings.as_report()),
                force: false,
                alarm_now: false,
            },
        );
        assert!(matches!(
            handle(&mut f, request).reply.as_slice(),
            [Event::Failed { .. }]
        ));
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn an_import_stops_at_a_refused_or_unconfirmed_settings_write() {
        for refused in [true, false] {
            let mut f = fixture();
            let (settings, names) = backup(&f);
            f.port.fail_writes = refused;
            f.port.lose_answers = !refused;
            let request = import(&f, &settings, Some(&names));
            let outcome = handle(&mut f, request);
            assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
            assert_eq!(f.port.names, FakePort::new().names);
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
                .unwrap();
            f.session.save_now(&mut f.port).unwrap();
            assert_eq!(f.port.log.len(), 1);
            assert_eq!(f.session.device.as_ref().unwrap().save_held, !refused);
        }
    }

    #[test]
    fn after_a_partial_import_only_an_explicit_reviewed_save_goes_out() {
        for failure in 0..4 {
            let mut f = fixture();
            let (settings, names) = backup(&f);
            f.port.unplug_after_settings = failure == 0;
            f.port.fail_names = failure == 1;
            f.port.lose_names_reply = failure == 2;
            f.port.fail_saves = failure == 3;
            let request = import(&f, &settings, Some(&names));
            let outcome = handle(&mut f, request);
            assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
            assert!(
                outcome
                    .broadcast
                    .contains(&Event::OctoSaveHeld { held: true })
            );
            f.port.fail_reads = false;
            f.port.fail_names = false;
            f.port.fail_saves = false;
            f.port.unplug_after_settings = false;
            let count = f.port.log.len();
            connect_again(&mut f);
            assert!(matches!(
                handle(&mut f, set("fan8.power", 600)).reply.as_slice(),
                [Event::Failed { .. }]
            ));
            f.session
                .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
                .unwrap();
            f.session.save_now(&mut f.port).unwrap();
            assert_eq!(f.port.log.len(), count);
            let retry = reviewed(&f, Change::RetrySave);
            assert_eq!(handle(&mut f, retry.clone()).reply, [Event::Done]);
            assert!(matches!(
                handle(&mut f, retry).reply.as_slice(),
                [Event::Failed { .. }]
            ));
            assert_eq!(&f.port.log[count..], ["save"]);
        }
    }

    #[test]
    fn a_names_only_change_saves_the_earlier_settings_once() {
        let mut f = fixture();
        let (settings, names) = backup(&f);
        let just_settings = import(&f, &settings, None);
        assert_eq!(handle(&mut f, just_settings).reply, [Event::Done]);
        assert_eq!(f.port.log, ["write settings"]);
        let just_names = import(&f, &settings, Some(&names));
        assert_eq!(handle(&mut f, just_names).reply, [Event::Done]);
        assert_eq!(f.port.log, ["write settings", "write names", "save"]);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert_eq!(f.port.log.len(), 3);
        handle(
            &mut f,
            Request::SetSoftwareSensor {
                sensor: 1,
                source: Some("cpu/load".into()),
            },
        );
        assert_eq!(&f.port.log[3..], ["write names", "save"]);
    }

    #[test]
    fn a_new_name_is_saved_before_the_request_finishes() {
        let mut f = fixture();
        let request = Request::SetName {
            slot: "fan8".into(),
            name: "Rear fan".into(),
        };
        f.session.handle(request, Some(&mut f.port), f.start);
        assert_eq!(
            f.port
                .names
                .get(NameSlot::Fan(Fan::from_number(8).unwrap())),
            "Rear fan"
        );
        assert_eq!(f.port.log, ["write names", "save"]);

        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["write names", "save"]);
    }

    #[test]
    fn an_output_that_was_a_pump_by_its_name_stays_one_when_it_is_renamed() {
        let mut f = fixture();
        let rename = |f: &mut Fixture, name: &str| {
            let request = Request::SetName {
                slot: "fan8".into(),
                name: name.into(),
            };
            f.session.handle(request, Some(&mut f.port), f.start)
        };
        let marked = |outcome: &Outcome| {
            outcome.broadcast.iter().find_map(|event| match event {
                Event::PumpMarks { marks } => Some(marks[7]),
                _ => None,
            })
        };
        let outcome = rename(&mut f, "Loop pump");
        assert_eq!(marked(&outcome), Some(Some(true)));
        let outcome = rename(&mut f, "Loop");
        assert_eq!(marked(&outcome), None, "the mark stays as it is");
    }

    #[test]
    fn a_failed_query_prevents_manual_and_scheduled_profile_writes() {
        let mut f = fixture();
        f.port.fail_reads = true;
        let profile = if f.port.settings.get(Setting::ActiveProfile) == 1 {
            2
        } else {
            1
        };
        let request = Request::SwitchProfile {
            profile,
            alarm_now: false,
        };
        let outcome = handle(&mut f, request);
        assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
        f.session.config.play.profiles.profiles[0].actions = vec![device_profile(profile)];
        sample_report(&mut f, 1, &status_report());
        assert_eq!(f.port.looked.iter().filter(|s| *s == "query").count(), 2);
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn choosing_the_profile_the_device_is_in_writes_nothing_and_keeps_unsaved_changes() {
        let mut f = fixture();
        let active = u8::try_from(f.port.settings.get(Setting::ActiveProfile)).unwrap();
        f.session
            .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        f.port.log.clear();

        f.session.handle(
            Request::SwitchProfile {
                profile: active,
                alarm_now: false,
            },
            Some(&mut f.port),
            f.start + SAVE_DELAY,
        );
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 3)
            .unwrap();
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        assert_eq!(fan8_power(&f.port), 500);
    }

    fn copy_fan8(f: &mut Fixture, confirmed: bool) -> Outcome {
        handle(f, Request::CopyFanToProfiles { fan: 8, confirmed })
    }

    fn switch_to(f: &mut Fixture, profile: u8) {
        let outcome = handle(
            f,
            Request::SwitchProfile {
                profile,
                alarm_now: false,
            },
        );
        assert!(
            matches!(outcome.reply.as_slice(), [Event::Done]),
            "switch to profile {profile} did not finish"
        );
    }

    #[test]
    fn a_fan_copied_into_the_other_profiles_is_written_at_the_next_switch_and_nothing_else() {
        let mut f = fixture();
        let mut expected = f.port.settings.clone();
        handle(&mut f, set("fan8.power", 700));
        handle(&mut f, set("fan3.power", 400));
        copy_fan8(&mut f, true);

        switch_to(&mut f, 2);
        expected.set(Setting::ActiveProfile, 2).unwrap();
        expected
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 700)
            .unwrap();
        assert_eq!(f.port.settings, expected);
    }

    #[test]
    fn a_copy_that_lowers_a_pump_stores_nothing_unless_confirmed() {
        let mut f = fixture();
        let fan8 = Fan::from_number(8).unwrap();
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        handle(&mut f, set("fan7.mode", i32::from(FanMode::Follows(fan8))));
        handle(&mut f, set("fan8.power", 5000));
        for profile in 2..=4 {
            handle(&mut f, Request::SaveProfile { profile });
        }
        handle(&mut f, set("fan8.power", 2000));

        let outcome = copy_fan8(&mut f, false);
        let Some(Event::FanCopy {
            lowered,
            stored: false,
            ..
        }) = outcome.reply.first()
        else {
            panic!("expected a warning before copying a lower pump speed");
        };
        let first = &lowered[0];
        assert!(first.pump && first.fan == 7, "{lowered:?}");
        assert_eq!((first.lowest, first.kept), (2000, 5000));
        switch_to(&mut f, 2);
        assert_eq!(fan8_power(&f.port), 5000, "nothing was stored");
    }

    fn status_with_alarms(now: u16, seen: u16) -> Vec<u8> {
        let mut report = status_report();
        report[0x137..0x139].copy_from_slice(&now.to_be_bytes());
        report[0x13B..0x13D].copy_from_slice(&seen.to_be_bytes());
        report
    }

    fn alarm_flags(port: &FakePort) -> [u8; 2] {
        let report = port.settings.as_report();
        [report[0x650], report[0x651]]
    }

    const FAN8_ALARM: u16 = 1 << 7;

    fn forget_fan8(f: &mut Fixture, confirmed: bool, now: Instant) -> Outcome {
        let request = Request::ForgetAlarms {
            alarms: FAN8_ALARM,
            confirmed,
        };
        f.session.handle(request, Some(&mut f.port), now)
    }

    fn fan8_alarm_raised_earlier() -> Fixture {
        let mut f = fixture();
        handle(&mut f, set("alarm.fan8", 1));
        f.session.save_now(&mut f.port).unwrap();
        sample_report(&mut f, 1, &status_with_alarms(0, FAN8_ALARM));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
        f.port.log.clear();
        f
    }

    #[test]
    fn forgetting_an_alarm_switches_it_off_unsaved_until_the_mark_is_gone() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        handle(&mut f, set("fan8.power", 500));

        let outcome = forget_fan8(&mut f, false, start);
        assert_eq!(outcome.reply, [Event::Done]);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        assert_eq!(f.port.log, ["write settings", "write settings"]);

        sample_report(&mut f, 3, &status_with_alarms(0, 0));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert_eq!(
            f.port.log,
            ["write settings", "write settings", "write settings", "save"]
        );
        assert_eq!(fan8_power(&f.port), 500);
    }

    #[test]
    fn a_forgotten_alarm_goes_back_on_after_5_s_after_a_lost_device_and_at_a_stop() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        let long_ago = Instant::now()
            .checked_sub(FORGET_WITHIN * 2)
            .unwrap_or(f.start);
        forget_fan8(&mut f, false, long_ago);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "after the time limit");

        forget_fan8(&mut f, false, start);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        f.session.disconnected();
        f.session.connected(&mut f.port, octo()).unwrap();
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "after a lost device");

        handle(&mut f, set("fan8.power", 500));
        forget_fan8(&mut f, false, start);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        f.port.log.clear();
        f.session.finish(Some(&mut f.port));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80], "at a stop");
        assert_eq!(f.port.log, ["write settings", "save"]);
    }

    #[test]
    fn a_forget_whose_read_back_fails_still_switches_the_alarm_back_on() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        f.port.lose_answers = true;
        let outcome = forget_fan8(&mut f, false, start);
        assert!(
            matches!(outcome.reply.first(), Some(Event::Failed { .. })),
            "expected a failure when the alarm could not be read back"
        );
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        f.port.lose_answers = false;
        sample_report(&mut f, 2, &status_with_alarms(0, FAN8_ALARM));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
        assert_eq!(f.port.log, ["write settings", "write settings"]);
    }

    #[test]
    fn a_forgotten_alarm_goes_back_on_after_a_restart_of_the_service_on_its_own_device_only() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        forget_fan8(&mut f, false, start);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        f.session.keep_state();
        let mut session = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        let mut other = FakePort::new();
        let stranger = DeviceInfo {
            serial: "12345-00099".into(),
            ..octo()
        };
        session.connected(&mut other, stranger).unwrap();
        assert!(other.log.is_empty(), "{:?}", other.log);
        session.disconnected();

        f.port.log.clear();
        session.connected(&mut f.port, octo()).unwrap();
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
        assert_eq!(f.port.log, ["write settings"]);
    }

    #[test]
    fn a_forgotten_alarm_is_left_as_found_when_the_settings_changed_meanwhile() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        forget_fan8(&mut f, false, start);
        f.session.keep_state();
        let mut session = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        f.port.settings.set(Setting::SignalOutput, 1).unwrap();
        f.port.log.clear();
        session.connected(&mut f.port, octo()).unwrap();
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
    }

    fn failed_alarm_restore() -> Fixture {
        let mut f = fan8_alarm_raised_earlier();
        handle(&mut f, set("fan8.power", 500));
        let start = f.start;
        forget_fan8(&mut f, false, start);
        f.port.fail_writes = true;
        sample_report(&mut f, 2, &status_with_alarms(0, 0));
        assert_eq!(f.port.log.last().unwrap(), "refused settings");
        f.port.fail_writes = false;
        f.port.log.clear();
        assert!(f.session.alarm_recovery().is_some());
        assert!(f.session.device.as_ref().unwrap().save_at.is_none());
        f
    }

    #[test]
    fn an_alarm_left_off_blocks_settings_names_and_saves_until_verified() {
        let mut f = failed_alarm_restore();
        let due = f.start + SAVE_DELAY * 2;
        for second in 3..13 {
            sample_report(&mut f, second, &status_with_alarms(0, 0));
            f.session.tick(Some(&mut f.port), due).unwrap();
        }
        for request in [
            set("fan8.power", 600),
            Request::SetName {
                slot: "fan8".into(),
                name: "New".into(),
            },
            Request::SwitchProfile {
                profile: 2,
                alarm_now: true,
            },
            Request::SaveProfile { profile: 2 },
            Request::CopyFanToProfiles {
                fan: 8,
                confirmed: true,
            },
        ] {
            assert!(matches!(
                handle(&mut f, request).reply.first(),
                Some(Event::Failed { .. })
            ));
        }
        feed(&mut f, 1, "hwmon/cpu/temp1");
        sample_report(&mut f, 13, &status_report());
        assert!(!f.port.sent.is_empty());
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        f.session.woke();
        f.session.disconnected();
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session.finish(Some(&mut f.port));
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        let state = State::load(Some(f.session.folders.state.clone()));
        assert!(state.stored.alarms_off[&octo().serial].failed);
        f.port
            .settings
            .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
            .unwrap();
        f.session.refresh(&mut f.port).unwrap();
        assert!(!f.session.alarms_pending());
        f.session.tick(Some(&mut f.port), due).unwrap();
        assert_eq!(f.port.log, ["save"]);
    }

    #[test]
    fn a_failed_read_with_an_alarm_off_never_authorises_a_retry_or_save() {
        let mut f = fan8_alarm_raised_earlier();
        handle(&mut f, set("fan8.power", 500));
        let start = f.start;
        forget_fan8(&mut f, false, start);
        f.port.log.clear();
        f.port.fail_reads = true;
        sample_report(&mut f, 2, &status_with_alarms(0, 0));
        f.port.fail_reads = false;
        f.session.refresh(&mut f.port).unwrap();
        sample_report(&mut f, 3, &status_with_alarms(0, 0));
        f.session.save_now(&mut f.port).unwrap();
        assert!(f.session.alarm_recovery().is_some());
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn an_alarm_is_not_switched_off_without_a_durable_record() {
        let mut f = fan8_alarm_raised_earlier();
        fs::create_dir_all(f.session.folders.state.with_extension("json.tmp")).unwrap();
        let start = f.start;
        let answer = forget_fan8(&mut f, false, start);
        assert!(matches!(answer.reply.first(), Some(Event::Failed { .. })));
        assert!(f.port.log.is_empty());
        assert_eq!(alarm_flags(&f.port), [0, 0x80]);
    }

    #[test]
    fn a_lost_reply_on_switching_an_alarm_back_on_needs_only_a_read() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        forget_fan8(&mut f, false, start);
        f.port.lose_answers = true;
        sample_report(&mut f, 2, &status_with_alarms(0, 0));
        assert!(!f.session.alarms_pending());
        assert_eq!(f.port.log, ["write settings", "write settings"]);
        assert_eq!(alarm_flags(&f.port), [0, 0x80]);
    }

    #[test]
    fn only_the_reviewed_alarm_can_be_left_off_or_switched_back_on() {
        for switch_on in [false, true] {
            let mut f = failed_alarm_restore();
            let reviewed = f.session.alarm_recovery().unwrap();
            f.port.settings.set(Setting::SignalOutput, 1).unwrap();
            let stale = handle(
                &mut f,
                Request::ResolveAlarm {
                    recovery: reviewed,
                    switch_on,
                },
            );
            assert!(matches!(stale.reply.first(), Some(Event::Failed { .. })));
            assert!(f.port.log.is_empty());
            let recovery = f.session.alarm_recovery().unwrap();
            let answer = handle(
                &mut f,
                Request::ResolveAlarm {
                    recovery,
                    switch_on,
                },
            );
            assert_eq!(answer.reply, [Event::Done]);
            assert!(!f.session.alarms_pending());
            assert_eq!(f.port.settings.get(Setting::SignalOutput), 1);
            assert_eq!(alarm_flags(&f.port), [0, if switch_on { 0x80 } else { 0 }]);
            f.session.finish(Some(&mut f.port));
            assert_eq!(f.port.log.len(), usize::from(switch_on));
        }
    }

    #[test]
    fn a_failed_record_clear_keeps_an_owed_save_blocked() {
        let mut f = failed_alarm_restore();
        let temporary = f.session.folders.state.with_extension("json.tmp");
        fs::create_dir(&temporary).unwrap();
        f.port
            .settings
            .set(Setting::FanSpeedAlarm(Fan::from_number(8).unwrap()), 1)
            .unwrap();
        f.session.refresh(&mut f.port).unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert!(f.session.alarms_pending());
        assert!(f.port.log.is_empty());
        fs::remove_dir(temporary).unwrap();
        f.session.refresh(&mut f.port).unwrap();
        f.session.save_now(&mut f.port).unwrap();
        assert_eq!(f.port.log, ["save"]);
    }

    #[test]
    fn a_pumps_speed_alarm_is_forgotten_only_when_confirmed() {
        let mut f = fan8_alarm_raised_earlier();
        let start = f.start;
        handle(
            &mut f,
            Request::MarkPump {
                fan: 8,
                pump: Some(true),
            },
        );

        let outcome = forget_fan8(&mut f, false, start);
        assert!(
            matches!(
                outcome.reply.first(),
                Some(Event::ForgetAlarmRisks { alarms, risks }) if *alarms == FAN8_ALARM && risks.len() == 1
            ),
            "expected one warning before forgetting the pump speed alarm"
        );
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
    }

    #[test]
    fn the_flow_alarm_is_forgotten_only_when_confirmed() {
        const FLOW_ALARM: u16 = 1 << 12;
        let mut f = fixture();
        handle(&mut f, set("alarm.flow", 1));
        f.session.save_now(&mut f.port).unwrap();
        sample_report(&mut f, 1, &status_with_alarms(0, FLOW_ALARM));
        let flow_on = |f: &Fixture| f.port.settings.get(Setting::FlowAlarm);
        assert_eq!(flow_on(&f), 1);
        f.port.log.clear();
        let forget = |f: &mut Fixture, confirmed: bool| {
            let request = Request::ForgetAlarms {
                alarms: FLOW_ALARM,
                confirmed,
            };
            f.session.handle(request, Some(&mut f.port), f.start)
        };

        let outcome = forget(&mut f, false);
        assert!(
            matches!(
                outcome.reply.first(),
                Some(Event::ForgetAlarmRisks { alarms, risks }) if *alarms == FLOW_ALARM && risks.len() == 1
            ),
            "expected one warning before forgetting the flow alarm"
        );
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        assert_eq!(flow_on(&f), 1);
    }

    fn status_report() -> Vec<u8> {
        let mut report = vec![0u8; STATUS_REPORT_LEN];
        report[0] = STATUS_REPORT_ID;
        report[FIRMWARE_OFFSET..FIRMWARE_OFFSET + 2].copy_from_slice(&1021u16.to_be_bytes());
        report
    }

    fn feed(f: &mut Fixture, sensor: u8, source: &str) -> Outcome {
        let request = Request::SetSoftwareSensor {
            sensor,
            source: Some(source.into()),
        };
        f.session.handle(request, Some(&mut f.port), f.start)
    }

    #[test]
    fn a_virtual_sensor_on_a_source_set_to_no_value_sends_nothing_while_it_is_missing() {
        let celsius =
            |hundredths: i16| Some(SoftwareSensorValue::Temperature(Temperature(hundredths)));
        for (missing, gone) in [
            (Missing::Fallback, celsius(10_000)),
            (Missing::NoValue, None),
        ] {
            let mut f = fixture();
            let mut source = reading(2, "host/hwmon/cpu/temp1");
            if let Kind::Source {
                missing: mode,
                fallback_seconds,
                ..
            } = &mut source.kind
            {
                *mode = missing;
                *fallback_seconds = 2;
            }
            let sensor = VirtualSensor {
                id: "water".into(),
                name: "Water".into(),
                active: true,
                unit: Unit::Celsius,
                keep: false,
                graph: graph_of(vec![source]),
            };
            handle(
                &mut f,
                Request::SetVirtualSensors {
                    sensors: vec![sensor],
                },
            );
            feed(&mut f, 1, "virtual/water");
            let send = |f: &mut Fixture, time: u64, cpu: Option<i64>| {
                f.session
                    .sample(
                        time,
                        Some(&status_report()),
                        vec![cpu, None, None, None],
                        Some(&mut f.port),
                    )
                    .unwrap();
                f.port.sent.last().unwrap()[0]
            };
            assert_eq!(send(&mut f, 1, None), gone, "{missing:?}");
            assert_eq!(send(&mut f, 2, Some(4550)), celsius(4550), "{missing:?}");
            assert_eq!(send(&mut f, 3, None), celsius(4550), "{missing:?}");
            assert_eq!(send(&mut f, 4, None), gone, "{missing:?}");
        }

        let mut f = fixture();
        let mut source = reading(2, "host/hwmon/cpu/temp1");
        if let Kind::Source { missing, .. } = &mut source.kind {
            *missing = Missing::NoValue;
        }
        let mut rate = Block::new(
            3,
            Kind::Rate {
                rise: 1.0,
                fall: 1.0,
            },
            0.0,
            0.0,
        );
        rate.set_input(0, Input::From { from: 2 });
        let sensor = VirtualSensor {
            id: "water".into(),
            name: "Water".into(),
            active: true,
            unit: Unit::Celsius,
            keep: false,
            graph: graph_of(vec![rate, source]),
        };
        handle(
            &mut f,
            Request::SetVirtualSensors {
                sensors: vec![sensor],
            },
        );
        feed(&mut f, 1, "virtual/water");
        let mut send = |time: u64, cpu: Option<i64>| {
            f.session
                .sample(
                    time,
                    Some(&status_report()),
                    vec![cpu, None, None, None],
                    Some(&mut f.port),
                )
                .unwrap();
            f.port.sent.last().unwrap()[0]
        };
        assert_eq!(send(1, None), None);
        assert_eq!(
            send(2, Some(4000)),
            celsius(4000),
            "taken whole, not from 0"
        );
        assert_eq!(send(3, Some(4500)), celsius(4100));
    }

    #[test]
    fn a_sensor_a_controller_follows_gets_no_value_while_fed_with_no_temperature() {
        let mut f = fixture();
        feed(&mut f, 1, "hwmon/cpu/temp1");
        feed(&mut f, 2, "hwmon/board/fan1");
        feed(&mut f, 3, "cpu/load");
        let host = || vec![Some(4550), Some(4000), Some(1234), Some(90_000)];
        let send = |f: &mut Fixture| {
            f.session
                .sample(1, Some(&status_report()), host(), Some(&mut f.port))
                .unwrap();
            *f.port.sent.last().unwrap()
        };
        let celsius = Some(SoftwareSensorValue::Temperature(Temperature(4550)));
        let rpm = Some(SoftwareSensorValue::Rpm(900));
        let percent = Some(SoftwareSensorValue::Percent(1234));
        assert_eq!(send(&mut f)[..3], [celsius, rpm, percent]);

        f.session
            .handle(set("fan7.source", 6), Some(&mut f.port), f.start);
        assert_eq!(send(&mut f)[..3], [celsius, None, percent]);
    }

    #[test]
    fn software_sensors_get_value_times_scale_plus_offset_as_measured() {
        let scaled = |hundredths: i64, unit: Unit, scale: f64, offset: f64| {
            software_sensor_value(hundredths, unit, SensorScaling { scale, offset }).unwrap()
        };
        let celsius = |raw: i16| SoftwareSensorValue::Temperature(Temperature(raw));
        assert_eq!(scaled(0, Unit::Celsius, 2.0, 25.5), celsius(2550));
        assert_eq!(scaled(0, Unit::Celsius, 1.0, 400.0), celsius(32766));
        assert_eq!(scaled(0, Unit::Celsius, 1.0, -400.0), celsius(-32766));
        assert_eq!(scaled(0, Unit::Celsius, 1.0, 1.235), celsius(123));
        assert_eq!(scaled(29, Unit::Celsius, 1.0, 0.0), celsius(29));
        assert_eq!(scaled(-4525, Unit::Celsius, 1.0, 0.0), celsius(-4525));
        assert_eq!(
            scaled(3538, Unit::Percent, 1.0, 0.0),
            SoftwareSensorValue::Percent(3538)
        );
        assert_eq!(
            scaled(1234, Unit::Watt, 1.0, 0.0),
            SoftwareSensorValue::Watts(12)
        );
        assert_eq!(
            scaled(2600, Unit::Number, 1.0, 0.0),
            SoftwareSensorValue::Number(26)
        );
        let flow = SoftwareSensorValue::Flow;
        assert_eq!(scaled(1234, Unit::LitrePerHour, 1.0, 0.0), flow(123));
        assert_eq!(scaled(1234, Unit::LitrePerMinute, 1.0, 0.0), flow(7404));
        assert_eq!(scaled(1234, Unit::GallonPerHour, 1.0, 0.0), flow(467));
        assert_eq!(scaled(1234, Unit::GallonPerMinute, 1.0, 0.0), flow(28027));
        assert_eq!(scaled(10_000, Unit::Fahrenheit, 1.0, 0.0), celsius(3777));
        assert_eq!(scaled(10_000, Unit::Fahrenheit, 1.0, 12.0), celsius(4444));
        assert_eq!(scaled(30_000, Unit::Kelvin, 1.0, 0.0), celsius(2685));
    }

    #[test]
    fn a_software_sensor_scaled_into_no_number_sends_no_value() {
        let mut f = fixture();
        feed(&mut f, 1, "hwmon/cpu/temp1");
        feed(&mut f, 2, "hwmon/board/fan1");
        feed(&mut f, 3, "cpu/load");
        f.session.config.software_scaling[0] = SensorScaling {
            scale: f64::NAN,
            offset: 0.0,
        };
        f.session.config.software_scaling[1] = SensorScaling {
            scale: 1.0,
            offset: f64::NAN,
        };
        f.session
            .sample(
                1,
                Some(&status_report()),
                vec![Some(0), Some(4000), Some(1234), Some(90_000)],
                Some(&mut f.port),
            )
            .unwrap();
        let percent = Some(SoftwareSensorValue::Percent(1234));
        assert_eq!(f.port.sent.last().unwrap()[..3], [None, None, percent]);
    }

    #[test]
    fn a_kernel_flow_in_tenths_is_sent_as_flow_and_its_rpm_value_stays() {
        let dir = tempfile::tempdir().unwrap();
        let chip = dir.path().join("hwmon0");
        fs::create_dir_all(&chip).unwrap();
        for (file, text) in [
            ("name", "quadro\n"),
            ("fan5_input", "1500\n"),
            ("fan5_label", "Flow speed [dL/h]\n"),
            ("power1_input", "4294967235\n"),
        ] {
            fs::write(chip.join(file), text).unwrap();
        }
        let roots = crate::host::Roots {
            block: dir.path().join("block"),
            net: dir.path().join("net"),
            board: None,
        };
        let sensors = crate::host::discover_in(dir.path(), &roots);
        let sensor = |id: &str| sensors.iter().find(|sensor| sensor.id == id).unwrap();
        let sent = |id: &str| {
            let sensor = sensor(id);
            software_sensor_value(sensor.read().unwrap(), sensor.unit, SensorScaling::NONE).unwrap()
        };
        assert_eq!(sensor("hwmon/quadro/flow5").read().unwrap(), 15_000);
        assert_eq!(sent("hwmon/quadro/flow5"), SoftwareSensorValue::Flow(1500));
        assert!(
            sensor("hwmon/quadro/power1").read().is_err(),
            "an error number read as unsigned feeds nothing"
        );
    }

    #[test]
    fn a_stalled_automatic_export_leaves_sensor_packets_and_the_sleep_save_running() {
        let mut f = fixture();
        feed(&mut f, 1, "hwmon/cpu/temp1");
        let (release, wait) = std::sync::mpsc::channel();
        f.session
            .automatic
            .stall(f.session.folders.exports.clone(), wait);
        let path = f._dir.path().join("panel.json");
        let export = ExportSet {
            path: path.display().to_string(),
            interval: 1,
            values: vec!["host/hwmon/cpu/temp1".into()],
            ..Default::default()
        };
        assert!(
            handle(
                &mut f,
                Request::SetExports {
                    exports: vec![export]
                }
            )
            .reply
            .contains(&Event::Done)
        );
        assert!(
            handle(&mut f, set("fan8.power", 520))
                .reply
                .contains(&Event::Done)
        );
        for second in 1..=4 {
            let before = f.port.sent.len();
            sample_report(
                &mut f,
                second,
                &later(&status_report(), second as u32, None),
            );
            assert_eq!(f.port.sent.len(), before + 1);
            assert_eq!(
                f.port.sent[before][0],
                Some(SoftwareSensorValue::Temperature(Temperature(4000)))
            );
        }
        assert!(f.session.automatic.writing(&path));
        let before = f.port.log.len();
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert_eq!(&f.port.log[before..], ["save"]);
        assert!(!path.exists());
        drop(release);
        f.session.finish(Some(&mut f.port));
    }

    #[test]
    fn stalled_log_writes_leave_the_sensor_packets_and_sleep_save_running() {
        let mut f = fixture();
        feed(&mut f, 1, "hwmon/cpu/temp1");
        let (release, wait) = std::sync::mpsc::channel();
        f.session.logs.stall(wait);
        let log = LogSet {
            interval: 1,
            values: vec!["host/hwmon/cpu/temp1".into()],
            ..Default::default()
        };
        assert!(
            handle(&mut f, Request::SetLogs { logs: vec![log] })
                .reply
                .is_empty()
        );
        assert!(
            handle(&mut f, set("fan8.power", 520))
                .reply
                .contains(&Event::Done)
        );
        for second in 1..=260 {
            let before = f.port.sent.len();
            sample_report(
                &mut f,
                second,
                &later(&status_report(), second as u32, None),
            );
            assert_eq!(f.port.sent.len(), before + 1);
            assert_eq!(
                f.port.sent[before][0],
                Some(SoftwareSensorValue::Temperature(Temperature(4000)))
            );
        }
        assert!(f.session.changing_log(0));
        let before = f.port.log.len();
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert_eq!(&f.port.log[before..], ["save"]);
        drop(release);
        f.session.finish(Some(&mut f.port));
        assert!(
            f.session
                .storage_updates()
                .iter()
                .any(|(_, outcome)| outcome.reply.contains(&Event::Done))
        );
    }

    fn from_client(f: &mut Fixture, client: u64, request: Request) -> Vec<Event> {
        let now = Instant::now();
        f.session
            .handle_from(client, request, Some(&mut f.port), Some(now), now)
            .reply
    }

    #[test]
    fn a_restart_never_gives_one_octos_settings_to_another() {
        let mut f = fixture();
        let first = "10000-00001";
        let other = "10000-00002";
        f.session.disconnected();
        f.session
            .state
            .stored
            .devices
            .insert(first.into(), Default::default());
        assert_eq!(
            selection::initial(&f.session.config, &f.session.state)
                .selected
                .as_deref(),
            Some(first)
        );
        f.session
            .state
            .stored
            .devices
            .insert(other.into(), Default::default());
        f.session.octo_choice = selection::initial(&f.session.config, &f.session.state);
        assert!(f.session.octo_choice().needs_choice);
        f.session.fix_octo(first.into()).unwrap();
        assert!(!f.session.octo_choice().needs_choice);
        assert!(f.session.claim_octo(other).is_err());
        assert!(f.session.claim_octo(first).unwrap().is_none());
        assert!(f.session.config.service.octo.is_none());
        f.session.state.stored.devices.clear();
        f.session.octo_choice = selection::initial(&f.session.config, &f.session.state);
        let mut unknown = Config::default();
        unknown.play.profiles.profiles[0].actions = vec![device_profile(1)];
        assert!(selection::initial(&unknown, &f.session.state).needs_choice);
        unknown.service.octo = Some("00000-00000".into());
        assert!(selection::initial(&unknown, &f.session.state).needs_choice);

        f.session.claim_octo(first).unwrap();
        let mut older = f.session.service_settings().clone();
        older.octo = None;
        assert_eq!(
            handle(&mut f, Request::SetService { settings: older }).reply,
            [Event::Done]
        );
        let config = Config::load(&f.config_path).unwrap();
        assert_eq!(
            selection::initial(&config, &f.session.state)
                .selected
                .as_deref(),
            Some(first)
        );
        assert!(f.session.claim_octo(other).is_err());
        f.session.fix_octo(other.into()).unwrap();
        assert!(f.session.octo_choice().needs_choice);
        assert!(f.session.claim_octo(other).is_err());
        assert_eq!(f.session.service_settings().octo.as_deref(), Some(first));
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn an_unsaved_first_choice_keeps_the_same_octo_and_retries_without_rewriting_automation() {
        let mut f = fixture();
        f.session.disconnected();
        let serial = "10000-00001";
        fs::create_dir_all(&f.config_path).unwrap();
        let automation = f.config_path.with_file_name("automation.json");
        let original = br#"{ "version": 5, "overrides": [] }"#;
        fs::write(&automation, original).unwrap();
        f.session.claim_octo(serial).unwrap();
        assert!(f.session.reviewed_choice().unsaved);
        assert!(f.session.claim_octo("10000-00002").is_err());
        f.session
            .connected(
                &mut f.port,
                DeviceInfo {
                    serial: serial.into(),
                    ..octo()
                },
            )
            .unwrap();
        assert!(f.session.has_device());
        fs::remove_dir(&f.config_path).unwrap();
        assert!(f.session.retry_octo(f.start).is_none());
        assert!(
            f.session
                .retry_octo(Instant::now() + Duration::from_secs(31))
                .is_some()
        );
        assert!(!f.session.reviewed_choice().unsaved);
        assert_eq!(
            Config::load(&f.config_path)
                .unwrap()
                .service
                .octo
                .as_deref(),
            Some(serial)
        );
        assert_eq!(fs::read(&automation).unwrap(), original);
        assert!(!f.config_path.with_file_name("accounts.json").exists());
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn an_octo_replacement_requires_the_reviewed_fan_overrides_and_one_unique_device() {
        let mut f = fixture();
        f.session.disconnected();
        let serial = "10000-00002";
        let target = seen_device(coldplate_proto::octo::USB_PRODUCT_ID, serial, "OCTO");
        let connection = f.session.octo_connection;
        let change = |review| Request::RememberOcto {
            serial: serial.into(),
            replacing: None,
            connection,
            review,
        };
        f.session.config.play.overrides = vec![FanOverride {
            output_scale: 1.1,
            ..Default::default()
        }];
        let old = f.session.reviewed_choice();
        assert_eq!(old.fan_overrides, [1]);
        assert!(old.review.is_some());
        f.session.set_seen(vec![target.clone()]);
        f.session.config.play.overrides[0].output_scale = 1.2;
        for review in [None, old.review] {
            assert!(matches!(
                handle(&mut f, change(review)).reply.first(),
                Some(Event::Failed { .. })
            ));
        }
        let current = f.session.reviewed_choice().review;
        f.session.set_seen(vec![target.clone(), target.clone()]);
        assert!(matches!(
            handle(&mut f, change(current.clone())).reply.first(),
            Some(Event::Failed { .. })
        ));
        f.session.set_seen(vec![target]);
        let path = f.session.folders.state.clone();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "broken").unwrap();
        f.session.state = State::load(Some(path.clone()));
        assert!(matches!(
            handle(&mut f, change(current.clone())).reply.first(),
            Some(Event::Failed { .. })
        ));
        assert!(f.session.octo_choice().selected.is_none());
        fs::write(&path, "{}").unwrap();
        assert!(f.session.state.retry());
        assert_eq!(handle(&mut f, change(current)).reply, [Event::Done]);
        assert_eq!(f.session.octo_choice().selected.as_deref(), Some(serial));
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn replacing_an_absent_octo_expires_waiting_edits_and_untargeted_profile_writes() {
        let mut f = fixture();
        let first = "10000-00001";
        let other = "10000-00002";
        f.session.claim_octo(first).unwrap();
        f.session.set_seen(vec![seen_device(
            coldplate_proto::octo::USB_PRODUCT_ID,
            other,
            "OCTO",
        )]);
        let change = |connection| Request::RememberOcto {
            serial: other.into(),
            replacing: Some(first.into()),
            connection,
            review: None,
        };
        let open = f.session.octo_connection;
        assert!(matches!(
            handle(&mut f, change(open)).reply.first(),
            Some(Event::Failed { .. })
        ));
        f.session.disconnected();
        let connection = f.session.octo_connection;
        f.session
            .pending_profiles
            .extend([String::new(), first.into()]);
        from_client(&mut f, 8, Request::Subscribe);
        assert!(matches!(
            handle(&mut f, change(open)).reply.first(),
            Some(Event::Failed { .. })
        ));
        assert_eq!(handle(&mut f, change(connection)).reply, [Event::Done]);
        assert_eq!(f.session.pending_profiles, HashSet::from([first.into()]));
        assert!(matches!(
            handle(&mut f, change(connection)).reply.first(),
            Some(Event::Failed { .. })
        ));
        assert_eq!(
            Config::load(&f.config_path)
                .unwrap()
                .service
                .octo
                .as_deref(),
            Some(other)
        );
        f.session
            .connected(
                &mut f.port,
                DeviceInfo {
                    serial: other.into(),
                    ..octo()
                },
            )
            .unwrap();
        assert!(matches!(
            from_client(&mut f, 8, set("fan8.power", 500)).first(),
            Some(Event::Failed { .. })
        ));
        assert!(f.port.log.is_empty());
    }

    fn subscribed_octo(f: &mut Fixture, client: u64) -> Request {
        from_client(f, client, Request::Subscribe)
            .into_iter()
            .find_map(|event| {
                if let Event::Device {
                    connection,
                    device: Some(info),
                } = event
                {
                    Some(Request::UseOcto {
                        connection,
                        serial: Some(info.serial),
                    })
                } else {
                    None
                }
            })
            .unwrap()
    }

    #[test]
    fn an_octo_edit_needs_the_connection_seen_by_that_client() {
        for serial in ["12345-00042", "12345-00099"] {
            let mut f = fixture();
            let original = subscribed_octo(&mut f, 1);
            assert_eq!(subscribed_octo(&mut f, 2), original);
            let name = Request::SetName {
                slot: "fan8".into(),
                name: "Rear".into(),
            };
            f.session
                .connected(
                    &mut f.port,
                    DeviceInfo {
                        serial: serial.into(),
                        ..octo()
                    },
                )
                .unwrap();

            let fresh = subscribed_octo(&mut f, 1);
            let wrong = Request::UseOcto {
                connection: f.session.octo_connection,
                serial: Some("12345-00077".into()),
            };
            for request in [name.clone(), original, name.clone(), wrong, name.clone()] {
                assert!(matches!(
                    from_client(&mut f, 1, request).as_slice(),
                    [Event::Failed { .. }]
                ));
            }
            assert_eq!(from_client(&mut f, 1, fresh), [Event::Done]);
            assert!(matches!(
                from_client(&mut f, 2, name.clone()).as_slice(),
                [Event::Failed { .. }]
            ));
            assert!(f.port.log.is_empty());
            assert_eq!(from_client(&mut f, 1, name), [Event::Done]);
            assert_eq!(f.port.log, ["write names", "save"]);
        }
    }

    #[test]
    fn a_client_waiting_for_its_first_octo_can_write_only_to_that_connection() {
        let mut f = fixture();
        f.session.disconnected();
        from_client(&mut f, 1, Request::Subscribe);
        f.session.connected(&mut f.port, octo()).unwrap();
        assert_eq!(
            from_client(&mut f, 1, set("fan8.power", 500)),
            [Event::Done]
        );
        f.session.disconnected();
        f.session.connected(&mut f.port, octo()).unwrap();
        assert!(matches!(
            from_client(&mut f, 1, set("fan8.power", 800)).as_slice(),
            [Event::Failed { .. }]
        ));
        assert_eq!(fan8_power(&f.port), 500);
        assert_eq!(
            from_client(&mut f, 2, set("fan8.power", 800)),
            [Event::Done]
        );
        assert_eq!(fan8_power(&f.port), 800);
    }

    #[test]
    fn queued_edits_expire_even_when_the_same_octo_reopens_with_identical_reports() {
        let mut f = fixture();
        let rename = reviewed(
            &f,
            Change::Rename {
                changes: vec![("fan8".into(), "Rear".into())],
            },
        );
        let queued = f.start;
        f.session.connected(&mut f.port, octo()).unwrap();
        let now = Instant::now();
        for request in [rename.clone(), set("fan8.power", 500)] {
            let refused = f
                .session
                .handle_from(1, request, Some(&mut f.port), Some(queued), now);
            assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
        }
        f.session.tick(Some(&mut f.port), now + SAVE_DELAY).unwrap();
        assert!(f.port.log.is_empty());

        let fresh = now + SAVE_DELAY;
        let done = f
            .session
            .handle_from(1, rename, Some(&mut f.port), Some(fresh), fresh);
        assert!(done.reply.contains(&Event::Done));
        assert_eq!(f.port.log, ["write names", "save"]);
    }

    #[test]
    fn a_queued_sensor_feed_cannot_follow_a_disconnect() {
        let mut f = fixture();
        let feed = Request::SetSoftwareSensor {
            sensor: 1,
            source: Some("hwmon/cpu/temp1".into()),
        };
        f.session.disconnected();
        let refused = f
            .session
            .handle_from(1, feed.clone(), None, Some(f.start), Instant::now());
        assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
        assert!(f.session.config.software_sensors[0].is_none());

        let queued = Instant::now();
        let mut other = FakePort::new();
        let second = DeviceInfo {
            serial: "12345-00099".into(),
            ..octo()
        };
        f.session.connected(&mut other, second).unwrap();
        let now = Instant::now();
        let refused = f
            .session
            .handle_from(1, feed.clone(), Some(&mut other), Some(queued), now);
        assert!(matches!(refused.reply.as_slice(), [Event::Failed { .. }]));
        assert!(f.session.config.software_sensors[0].is_none());
        assert!(other.log.is_empty());

        let done = f
            .session
            .handle_from(1, feed, Some(&mut other), Some(now), now);
        assert!(done.reply.contains(&Event::Done));
        assert_eq!(other.log, ["write names", "save"]);
    }

    #[test]
    fn queued_edits_leave_time_for_software_sensor_packets_and_the_sleep_save() {
        use crate::server::{self, Command};
        use crate::sleep::Sleep;

        let mut f = fixture();
        feed(&mut f, 1, "hwmon/cpu/temp1");
        let (sender, inbox) = server::channel();
        for edit in 1..=42 {
            assert!(sender.send(Command::Request {
                client: 1,
                queued: f.start,
                request: set("fan8.power", 500 + edit),
            }));
        }

        let mut now = f.start;
        let mut last = now;
        let mut due = now;
        let mut longest = Duration::ZERO;
        let mut edits = 0;
        while edits < 42 {
            if now >= due {
                let seconds = (due - f.start).as_secs();
                let report = later(&status_report(), seconds as u32, None);
                let before = f.port.sent.len();
                sample_report(&mut f, seconds + 1, &report);
                assert_eq!(f.port.sent.len(), before + 1);
                assert_eq!(
                    f.port.sent[before][0],
                    Some(SoftwareSensorValue::Temperature(Temperature(4000)))
                );
                longest = longest.max(now - last);
                last = now;
                due += Duration::from_secs(1);
            }
            inbox.batch(now, last, |command| {
                let Command::Request {
                    client,
                    request,
                    queued,
                } = command
                else {
                    panic!()
                };
                let outcome =
                    f.session
                        .handle_from(client, request, Some(&mut f.port), Some(queued), now);
                assert!(outcome.reply.contains(&Event::Done));
                edits += 1;
                assert_eq!(fan8_power(&f.port), 500 + edits);
                now += Duration::from_millis(400);
                Some(now)
            });
            assert!(now - last <= Duration::from_secs(2));
            now += Duration::from_millis(20);
        }
        assert!(f.port.sent.len() >= 17);
        assert!(longest <= Duration::from_secs(2));

        assert!(sender.send(Command::Request {
            client: 1,
            queued: now,
            request: set("fan8.power", 600)
        }));
        assert!(sender.send(Command::Sleep(Sleep::Going(None))));
        inbox.batch(now, last, |command| {
            assert!(matches!(command, Command::Sleep(Sleep::Going(_))));
            f.session.going_to_sleep(Some(&mut f.port)).unwrap();
            Some(now)
        });
        assert_eq!(fan8_power(&f.port), 542);
        assert_eq!(f.port.log.last().unwrap(), "save");
        let (reply, _) = std::sync::mpsc::sync_channel(1);
        assert!(sender.send(Command::Quit {
            client: 1,
            sender: reply,
            submitted: 1
        }));
        inbox.batch(now, last, |command| {
            assert!(matches!(command, Command::Quit { .. }));
            f.session.finish(Some(&mut f.port));
            Some(now)
        });
        assert_eq!(fan8_power(&f.port), 542);
    }

    #[test]
    fn nothing_is_sent_while_no_software_sensor_has_a_source() {
        let mut f = fixture();
        f.session
            .sample(
                1,
                Some(&status_report()),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
        assert!(f.port.sent.is_empty());
    }

    #[test]
    fn going_to_sleep_with_a_save_still_owed_sends_it_at_once() {
        let mut f = fixture();
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert!(f.port.log.is_empty(), "nothing owed, nothing sent");
        f.session.woke();
        f.session
            .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["write settings", "save"], "saved once only");
    }

    #[test]
    fn a_save_that_fails_before_sleep_is_sent_when_the_device_is_back() {
        let mut f = fixture();
        f.session
            .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
        f.port.fail_saves = true;
        assert!(f.session.going_to_sleep(Some(&mut f.port)).is_err());
        f.session.disconnected();
        f.port.fail_saves = false;
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);
    }

    #[test]
    fn a_save_stays_owed_when_the_device_comes_back_but_its_profiles_cannot_be_read() {
        let mut f = fixture();
        f.session
            .handle(set("fan8.power", 500), Some(&mut f.port), f.start);
        f.session.disconnected();
        let profile = f._dir.path().join("data/profiles/12345-00042/profile1.bin");
        fs::remove_file(&profile).unwrap();
        fs::create_dir(&profile).unwrap();
        assert!(f.session.connected(&mut f.port, octo()).is_err());
        fs::remove_dir(&profile).unwrap();
        f.session.connected(&mut f.port, octo()).unwrap();
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["write settings", "save"]);
    }

    fn status_with_water(hundredths: i16) -> Vec<u8> {
        let mut report = status_report();
        report[0x3D..0x3F].copy_from_slice(&hundredths.to_be_bytes());
        for sensor in 1..4 {
            report[0x3D + 2 * sensor..0x3F + 2 * sensor].copy_from_slice(&[0x7F, 0xFF]);
        }
        report
    }

    fn handle(f: &mut Fixture, request: Request) -> Outcome {
        f.session.handle(request, Some(&mut f.port), f.start)
    }

    fn input(id: &str) -> InputValue {
        InputValue {
            id: id.into(),
            name: id.to_uppercase(),
            active: true,
            unit: Unit::Percent,
            decimals: 0,
            minimum: 0.0,
            maximum: 100.0,
            startup: 20.0,
            restore: true,
            controls: vec![InputControl::slider()],
            icon: String::new(),
        }
    }

    fn device_profile(profile: u8) -> Deed {
        Deed::DeviceProfile {
            profile,
            serial: String::new(),
        }
    }

    #[test]
    fn the_start_profile_writes_once_in_either_connection_order() {
        for host_first in [true, false] {
            let mut f = fixture();
            f.session.config.play.profiles.profiles[0].actions = vec![
                device_profile(3),
                Deed::ShowPage {
                    page: "Water".into(),
                },
            ];
            let mut events = Vec::new();
            if host_first {
                f.session.disconnected();
                events.extend(f.session.sample(1, None, vec![None; 4], None).unwrap());
                assert!(f.port.log.is_empty());
                connect_again(&mut f);
            }
            events.extend(sample_report(&mut f, 2, &status_report()));
            assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
            connect_again(&mut f);
            events.extend(sample_report(&mut f, 3, &status_report()));
            assert_eq!(f.port.log, ["write settings"]);
            assert_eq!(
                events
                    .iter()
                    .filter(|event| matches!(event, Event::ShowPage { .. }))
                    .count(),
                1
            );
        }
    }

    fn choose_away(f: &mut Fixture, profile: u8, again: bool) {
        f.session.disconnected();
        let outcome = f.session.handle(
            Request::SwitchGlobalProfile { profile, again },
            None,
            f.start,
        );
        assert_eq!(outcome.reply, [Event::Done]);
    }

    #[test]
    fn only_the_current_choice_reaches_the_matching_octo_when_profiles_resume() {
        let mut f = fixture();
        let mut profiles = GlobalProfiles::default();
        let target = |profile| Deed::DeviceProfile {
            profile,
            serial: octo().serial,
        };
        profiles.profiles[0].actions = vec![device_profile(2)];
        profiles.profiles[1].actions = vec![target(3)];
        f.session.config.play.profiles = profiles.clone();
        choose_away(&mut f, 1, false);
        choose_away(&mut f, 2, false);
        let other = DeviceInfo {
            serial: "99999-00001".into(),
            ..octo()
        };
        f.session.connected(&mut f.port, other).unwrap();
        sample_report(&mut f, 1, &status_report());
        profiles.profiles[1].actions = vec![target(4)];
        assert_eq!(
            handle(&mut f, Request::SetGlobalProfiles { profiles }).reply,
            [Event::Done]
        );
        connect_again(&mut f);
        f.session.config.service.maintenance = true;
        sample_report(&mut f, 2, &status_report());
        f.session.config.service.maintenance = false;
        f.session.config.service.modules.profiles = false;
        sample_report(&mut f, 3, &status_report());
        assert!(f.port.log.is_empty());
        f.session.config.service.modules.profiles = true;
        sample_report(&mut f, 4, &status_report());
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
    }

    #[test]
    fn a_manual_device_choice_stands_until_the_global_profile_is_loaded_again() {
        let mut f = fixture();
        f.session.config.play.profiles.profiles[0].actions = vec![device_profile(3)];
        for again in [false, true] {
            choose_away(&mut f, 1, again);
            connect_again(&mut f);
            if !again {
                handle(
                    &mut f,
                    Request::SwitchProfile {
                        profile: 2,
                        alarm_now: false,
                    },
                );
            }
            sample_report(&mut f, 2, &status_report());
            connect_again(&mut f);
            sample_report(&mut f, 3, &status_report());
            assert_eq!(
                f.port.settings.get(Setting::ActiveProfile),
                if again { 3 } else { 2 }
            );
            assert_eq!(f.port.log, ["write settings"]);
            f.port.log.clear();
        }
    }

    #[test]
    fn the_restart_question_and_the_settings_as_found_come_before_a_waiting_load() {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
        choose_away(&mut f, 2, false);
        f.port
            .settings
            .set(Setting::PowerPreset(Fan::from_number(8).unwrap()), 500)
            .unwrap();
        connect_again(&mut f);
        sample_report(&mut f, 2, &after_restart());
        assert!(f.port.log.is_empty());
        let events = sample_report(&mut f, 3, &later(&after_restart(), 1, None));
        assert!(notice_in(&events).flatten().is_some());
        let found = fs::read_dir(f.session.folders.found.join(octo().serial))
            .unwrap()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(found.path()).unwrap(), f.port.settings.as_report());
        handle(&mut f, Request::KeepDeviceSettings);
        sample_report(&mut f, 4, &later(&after_restart(), 2, None));
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn a_waiting_profile_cannot_write_over_an_unresolved_alarm() {
        let mut f = failed_alarm_restore();
        f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
        choose_away(&mut f, 2, false);
        connect_again(&mut f);
        sample_report(&mut f, 3, &status_report());
        sample_report(&mut f, 4, &status_report());
        assert!(f.session.alarm_recovery().is_some());
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn a_waiting_profile_cannot_replace_a_later_restore_or_import() {
        for restore in [true, false] {
            let mut f = fixture();
            f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
            choose_away(&mut f, 2, false);
            connect_again(&mut f);
            let (settings, _) = backup(&f);
            let request = if restore {
                reviewed(
                    &f,
                    Change::Restore {
                        settings: hex::encode(settings.as_report()),
                        force: false,
                        alarm_now: false,
                    },
                )
            } else {
                import(&f, &settings, None)
            };
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
            sample_report(&mut f, 1, &status_report());
            assert_eq!(f.port.log, ["write settings"]);
            assert_eq!(f.port.settings, settings);
        }
    }

    #[test]
    fn neither_a_removed_profile_nor_a_direct_hotkey_writes_on_connect() {
        let mut f = fixture();
        let profiles = &mut f.session.config.play.profiles.profiles;
        let mut extra = profiles[0].clone();
        extra.actions = vec![device_profile(3)];
        profiles.push(extra);
        choose_away(&mut f, 5, false);
        let removed = f
            .session
            .handle(Request::RemoveGlobalProfile { profile: 5 }, None, f.start);
        assert_eq!(removed.reply, [Event::Done]);
        f.session.config.play.hotkeys.push(Hotkey {
            id: "test".into(),
            name: "Test".into(),
            keys: String::new(),
            actions: vec![device_profile(2)],
        });
        let pressed = f.session.handle(
            Request::PressHotkey {
                hotkey: "test".into(),
            },
            None,
            f.start,
        );
        assert!(matches!(pressed.reply.as_slice(), [Event::Failed { .. }]));
        connect_again(&mut f);
        sample_report(&mut f, 1, &status_report());
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn a_hotkey_keeps_or_drops_a_direct_device_action_but_never_gains_one() {
        fn set(f: &mut Fixture, hotkeys: Vec<Hotkey>) -> Vec<Event> {
            handle(f, Request::SetHotkeys { hotkeys }).reply
        }
        let refused = |reply: Vec<Event>| matches!(reply.as_slice(), [Event::Failed { .. }]);
        let mut f = fixture();
        let old = Hotkey {
            id: "old".into(),
            name: "Old".into(),
            keys: "CTRL+ALT+1".into(),
            actions: vec![
                device_profile(2),
                Deed::DesktopPage {
                    page: String::new(),
                },
            ],
        };
        let mut other = Hotkey {
            id: "other".into(),
            name: "Other".into(),
            keys: "CTRL+ALT+2".into(),
            actions: Vec::new(),
        };
        sample_report(&mut f, 1, &status_report());
        f.session.config.play.hotkeys = vec![old.clone(), other.clone()];
        other.name = "Renamed".into();
        assert_eq!(set(&mut f, vec![old.clone(), other.clone()]), [Event::Done]);
        let kept = [old.clone(), other.clone()];
        assert_eq!(f.session.config.play.hotkeys, kept);
        let mut renamed = old.clone();
        renamed.name = "Changed".into();
        let mut rekeyed = old.clone();
        rekeyed.keys = "CTRL+ALT+9".into();
        let mut swapped = old.clone();
        swapped.actions[0] = device_profile(3);
        let mut reordered = old.clone();
        reordered.actions.reverse();
        let mut gaining = other.clone();
        gaining.actions.push(device_profile(3));
        let mut taking = other.clone();
        taking.actions.clone_from(&old.actions);
        let mut namesake = other.clone();
        namesake.name.clone_from(&old.name);
        let mut alias = other.clone();
        alias.name.clone_from(&old.id);
        for hotkeys in [
            vec![old.clone(), alias],
            vec![renamed, other.clone()],
            vec![old.clone(), namesake],
            vec![rekeyed, other.clone()],
            vec![swapped, other.clone()],
            vec![reordered, other.clone()],
            vec![old.clone(), gaining],
            vec![old.clone(), old.clone(), other.clone()],
            vec![taking],
        ] {
            assert!(refused(set(&mut f, hotkeys)));
            assert_eq!(f.session.config.play.hotkeys, kept);
        }
        let press = || Request::PressHotkey {
            hotkey: "Old".into(),
        };
        assert!(f.port.log.is_empty());
        handle(&mut f, press());
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
        f.port.log.clear();
        let mut dropped = old.clone();
        dropped.actions.remove(0);
        assert_eq!(
            set(&mut f, vec![dropped.clone(), other.clone()]),
            [Event::Done]
        );
        assert_eq!(f.session.config.play.hotkeys, [dropped, other.clone()]);
        assert!(refused(set(&mut f, vec![old.clone(), other.clone()])));
        handle(&mut f, press());
        assert_eq!(set(&mut f, vec![other.clone()]), [Event::Done]);
        assert!(refused(set(&mut f, vec![old, other])));
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn an_edit_never_hands_a_name_to_a_direct_device_action() {
        fn set(f: &mut Fixture, hotkeys: Vec<Hotkey>) -> Vec<Event> {
            handle(f, Request::SetHotkeys { hotkeys }).reply
        }
        fn press(f: &mut Fixture, text: &str) {
            handle(
                f,
                Request::PressHotkey {
                    hotkey: text.into(),
                },
            );
        }
        let hotkey = |id: &str, name: &str, keys: &str, actions: Vec<Deed>| Hotkey {
            id: id.into(),
            name: name.into(),
            keys: keys.into(),
            actions,
        };
        let refused = |reply: Vec<Event>| matches!(reply.as_slice(), [Event::Failed { .. }]);
        let mut f = fixture();
        sample_report(&mut f, 1, &status_report());
        let plain = hotkey("plain", "Dup", "CTRL+ALT+1", Vec::new());
        let direct = hotkey("direct", "Dup", "CTRL+ALT+2", vec![device_profile(2)]);
        let alias = hotkey("hotkey-9", "Other", "CTRL+ALT+3", Vec::new());
        let aliased = hotkey("aliased", "hotkey-9", "CTRL+ALT+4", vec![device_profile(3)]);
        let kept = vec![
            plain.clone(),
            direct.clone(),
            alias.clone(),
            aliased.clone(),
        ];
        f.session.config.play.hotkeys = kept.clone();
        let mut renamed = plain.clone();
        renamed.name = "Renamed".into();
        let mut rekeyed = alias.clone();
        rekeyed.keys = "CTRL+ALT+9".into();
        for hotkeys in [
            vec![direct.clone(), alias.clone(), aliased.clone()],
            vec![renamed, direct.clone(), alias.clone(), aliased.clone()],
            vec![
                direct.clone(),
                plain.clone(),
                alias.clone(),
                aliased.clone(),
            ],
            vec![plain.clone(), direct.clone(), aliased.clone()],
            vec![plain.clone(), direct.clone(), rekeyed, aliased.clone()],
        ] {
            assert!(refused(set(&mut f, hotkeys)));
            assert_eq!(f.session.config.play.hotkeys, kept);
        }
        press(&mut f, "Dup");
        press(&mut f, "hotkey-9");
        assert!(f.port.log.is_empty());
        let mut dropped = direct;
        dropped.actions.clear();
        let without = vec![dropped.clone(), alias.clone(), aliased.clone()];
        assert_eq!(
            set(&mut f, vec![plain, dropped, alias, aliased]),
            [Event::Done]
        );
        assert_eq!(set(&mut f, without), [Event::Done]);
        press(&mut f, "Dup");
        assert!(f.port.log.is_empty());
        let first = hotkey("first", "Twin", "CTRL+ALT+5", vec![device_profile(2)]);
        let second = hotkey("second", "Twin", "CTRL+ALT+6", vec![device_profile(3)]);
        f.session.config.play.hotkeys = vec![first, second.clone()];
        assert!(refused(set(&mut f, vec![second])));
        press(&mut f, "Twin");
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
    }

    #[test]
    fn the_latest_rule_runs_before_a_waiting_device_write() {
        let mut f = fixture();
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[0].actions = vec![device_profile(4)];
        profiles.profiles[1].actions = vec![device_profile(3)];
        profiles.automatic = true;
        profiles.rules = vec![rule_on_load(2)];
        handle(&mut f, Request::SetGlobalProfiles { profiles });
        f.session.disconnected();
        for (time, load) in [(1, None), (2, Some(8000))] {
            f.session
                .sample(time, None, vec![None, None, load, None], None)
                .unwrap();
        }
        assert_eq!(f.session.active_profile, 2);
        connect_again(&mut f);
        sample_report(&mut f, 3, &status_report());
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
    }

    #[test]
    fn a_lost_reply_does_not_repeat_the_profile_write_on_reconnect() {
        let mut f = fixture();
        f.session.config.play.profiles.profiles[1].actions = vec![device_profile(3)];
        choose_away(&mut f, 2, false);
        connect_again(&mut f);
        let original = f.port.settings.clone();
        f.port.lose_answers = true;
        sample_report(&mut f, 1, &status_report());
        f.port.lose_answers = false;
        f.port.settings = original;
        connect_again(&mut f);
        sample_report(&mut f, 2, &status_report());
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 1);
    }

    #[test]
    fn a_global_profile_does_nothing_again_and_writes_only_what_differs() {
        let mut f = fixture();
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[1].actions = vec![device_profile(3)];
        profiles.profiles[2].actions = vec![Deed::DeviceProfile {
            profile: 2,
            serial: "99999-00001".into(),
        }];
        profiles.profiles[3].actions = vec![Deed::DeviceProfile {
            profile: 2,
            serial: "12345-00042".into(),
        }];
        handle(&mut f, Request::SetGlobalProfiles { profiles });
        sample_report(&mut f, 1, &status_report());
        let switch = |f: &mut Fixture, profile: u8, again: bool| {
            handle(f, Request::SwitchGlobalProfile { profile, again })
        };
        f.port.log.clear();
        switch(&mut f, 2, false);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
        assert_eq!(f.port.log, ["write settings"]);
        f.port.log.clear();
        f.port.looked.clear();
        switch(&mut f, 2, false);
        assert!(f.port.log.is_empty());
        switch(&mut f, 2, true);
        assert!(f.port.log.is_empty());
        switch(&mut f, 3, false);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);
        assert!(f.port.log.is_empty());
        assert!(f.port.looked.is_empty(), "{:?}", f.port.looked);
        switch(&mut f, 4, false);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 2);
        assert_eq!(f.port.log, ["write settings"]);
    }

    fn shutting_down(name: &str, graph: Graph) -> OutputAction {
        OutputAction {
            name: name.into(),
            active: true,
            graph,
            action: Action::Computer {
                what: Power::ShutDown,
            },
            category: Category::Information,
            delay: 0,
            limit: 0,
            repeat: 0,
            log: false,
        }
    }

    fn graph_of(blocks: Vec<Block>) -> Graph {
        let mut graph = Graph::empty();
        let first = blocks.first().map_or(0, |block| block.id);
        graph.blocks.extend(blocks);
        graph.blocks[0].set_input(0, Input::From { from: first });
        graph
    }

    fn reading(id: u32, value: &str) -> Block {
        Block::new(
            id,
            Kind::Source {
                value: value.into(),
                fallback_seconds: 10,
                fallback: 100.0,
                test_value: 100.0,
                test_seconds: 2,
                missing: Missing::Fallback,
            },
            0.0,
            0.0,
        )
    }

    fn above_60(id: u32, from: u32) -> Block {
        let mut block = Block::new(id, Kind::Greater, 0.0, 0.0);
        block.set_input(0, Input::From { from });
        block.set_input(1, Input::Fixed(60.0));
        block
    }

    fn restart_for_state(f: &mut Fixture) {
        let mut config = f.session.config.clone();
        config.service.guard_shutdown = true;
        config.play.profiles.profiles[0].actions = vec![device_profile(3)];
        config.play.actions = vec![shutting_down("Power", Graph::empty())];
        f.session = Session::new(
            config,
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            f.session.hardware.clone(),
            Box::new(FakeDoer {
                done: Rc::clone(&f.done),
            }),
        );
        f.session.connected(&mut f.port, octo()).unwrap();
    }

    #[test]
    fn a_damaged_state_survives_restarts_without_a_profile_write_or_shutdown() {
        for bytes in [
            r#"{"shutdowns":3,"devices":"#,
            r#"{"shutdowns":"lost"}"#,
            "[]",
        ] {
            let mut f = fixture();
            let path = f.session.folders.state.clone();
            fs::write(&path, bytes).unwrap();
            for _ in 0..2 {
                restart_for_state(&mut f);
                assert!(f.session.state.blocked());
                feed(&mut f, 1, "hwmon/cpu/temp1");
                sample_report(&mut f, 1, &status_report());
                assert!(!f.port.sent.is_empty());
                let start = f.start;
                assert!(matches!(
                    forget_fan8(&mut f, true, start).reply.first(),
                    Some(Event::Failed { .. })
                ));
                assert!(matches!(
                    handle(&mut f, set("fan8.power", 500)).reply.first(),
                    Some(Event::Failed { .. })
                ));
                let outcome = handle(&mut f, Request::RunAction { index: 0 });
                assert_eq!(
                    outcome.reply,
                    [Event::Failed {
                        message: f.session.state_recovery().unwrap().text(),
                    }]
                );
                f.session
                    .tick(Some(&mut f.port), start + Duration::from_secs(15))
                    .unwrap();
                f.session.finish(Some(&mut f.port));
                assert!(f.port.log.is_empty(), "{:?}", f.port.log);
                assert!(
                    f.done
                        .borrow()
                        .iter()
                        .all(|item| !item.starts_with("power "))
                );
                assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
            }
            fs::write(&path, r#"{"shutdowns":3,"inputs":{"old":4.0}}"#).unwrap();
            assert_eq!(handle(&mut f, Request::ReadState).reply, [Event::Done]);
            assert!(f.session.config.service.maintenance);
            assert_eq!(f.session.state.stored.inputs["old"], 4.0);
            assert!(!f.session.state.blocked());
            assert!(f.port.log.is_empty());
        }
    }

    #[test]
    fn resetting_damaged_state_guards_saves_until_the_live_alarms_are_reviewed() {
        let mut f = fixture();
        let path = f.session.folders.state.clone();
        let lost = b"{\"shutdowns\":3,";
        fs::write(&path, lost).unwrap();
        restart_for_state(&mut f);
        let recovery = f.session.state_recovery().unwrap();
        fs::write(&path, b"{").unwrap();
        assert!(matches!(
            handle(
                &mut f,
                Request::ConfirmState {
                    recovery: recovery.clone()
                }
            )
            .reply
            .first(),
            Some(Event::Failed { .. })
        ));
        fs::write(&path, lost).unwrap();
        assert_eq!(
            handle(&mut f, Request::ConfirmState { recovery }).reply,
            [Event::Done]
        );
        let copy = path.with_added_extension("damaged-1");
        assert_eq!(fs::read(&copy).unwrap(), lost);
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o077, 0);
        f.session.finish(Some(&mut f.port));
        restart_for_state(&mut f);
        sample_report(&mut f, 1, &status_report());
        assert!(matches!(
            handle(&mut f, set("fan8.power", 500)).reply.first(),
            Some(Event::Failed { .. })
        ));
        let recovery = f.session.state_recovery().unwrap();
        let alarm = Setting::FanSpeedAlarm(Fan::from_number(8).unwrap());
        f.port
            .settings
            .set(alarm, 1 - f.port.settings.get(alarm))
            .unwrap();
        assert!(matches!(
            handle(&mut f, Request::ConfirmState { recovery })
                .reply
                .first(),
            Some(Event::Failed { .. })
        ));
        let recovery = f.session.state_recovery().unwrap();
        assert_eq!(
            handle(&mut f, Request::ConfirmState { recovery }).reply,
            [Event::Done]
        );
        assert!(f.port.log.is_empty());
        assert_eq!(handle(&mut f, set("fan8.power", 500)).reply, [Event::Done]);
        assert_eq!(f.port.log, ["write settings"]);

        f.session.disconnected();
        let other = DeviceInfo {
            serial: "10000-00002".into(),
            ..octo()
        };
        f.session.connected(&mut f.port, other).unwrap();
        assert!(f.session.state_recovery().is_some());
        assert!(matches!(
            handle(&mut f, set("fan8.power", 600)).reply.first(),
            Some(Event::Failed { .. })
        ));
        assert_eq!(f.port.log, ["write settings"]);
    }

    #[test]
    fn a_reset_cannot_drop_the_shutdown_record_if_its_copy_fails() {
        let mut f = fixture();
        let path = f.session.folders.state.clone();
        let lost = b"{\"shutdowns\":3,";
        fs::write(&path, lost).unwrap();
        restart_for_state(&mut f);
        for index in 1..=3 {
            fs::create_dir(path.with_added_extension(format!("damaged-{index}"))).unwrap();
        }
        let recovery = f.session.state_recovery().unwrap();
        assert!(matches!(
            handle(&mut f, Request::ConfirmState { recovery })
                .reply
                .first(),
            Some(Event::Failed { .. })
        ));
        f.session.finish(Some(&mut f.port));
        assert_eq!(fs::read(&path).unwrap(), lost);
        assert!(f.session.state.blocked());
    }

    #[test]
    fn an_inaccessible_state_never_becomes_a_fresh_start_on_retry() {
        let mut f = fixture();
        let path = f.session.folders.state.clone();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        restart_for_state(&mut f);
        assert!(f.session.state.save_durable().is_err());
        assert_eq!(
            f.session.state_recovery(),
            Some(coldplate_ipc::state::Recovery::Inaccessible)
        );
        fs::remove_dir(&path).unwrap();
        assert!(matches!(
            handle(&mut f, Request::ReadState).reply.first(),
            Some(Event::Failed { .. })
        ));
        f.session.keep_state();
        assert!(!path.exists());
        fs::write(&path, r#"{"shutdowns":1}"#).unwrap();
        assert_eq!(handle(&mut f, Request::ReadState).reply, [Event::Done]);
        assert_eq!(f.session.state.stored.shutdowns, 1);
    }

    #[test]
    fn a_guarded_power_action_requires_a_durable_count_after_an_earlier_snapshot() {
        for what in [Power::ShutDown, Power::Restart] {
            let mut f = fixture();
            restart_for_state(&mut f);
            f.session.config.play.actions[0].action = Action::Computer { what };
            f.session.started = Some(1);
            let path = f.session.folders.state.clone();
            let temp = path.with_added_extension("tmp");
            fs::create_dir(&temp).unwrap();
            let outcome = handle(&mut f, Request::RunAction { index: 0 });
            assert!(matches!(outcome.reply.as_slice(), [Event::Failed { .. }]));
            assert!(matches!(
                outcome.broadcast.as_slice(),
                [Event::Actions { .. }]
            ));
            assert!(
                f.done
                    .borrow()
                    .iter()
                    .all(|item| !item.starts_with("power "))
            );
            assert_eq!(f.session.state.stored.shutdowns, 0);
            fs::remove_dir(&temp).unwrap();
            f.session.state.stored.shutdowns = 2;
            f.session.state.touch(f.start);
            f.session
                .state
                .save_if_due(f.start + Duration::from_secs(10))
                .unwrap();
            f.session.run_action(0, 1.0, 3, None, f.start);
            assert!(
                f.done
                    .borrow()
                    .iter()
                    .any(|item| item.starts_with("power "))
            );
            let stored = State::load(Some(path));
            assert_eq!(stored.stored.shutdowns, 3);
            assert_eq!(stored.stored.shutdown_times, [3]);
            restart_for_state(&mut f);
            assert!(f.session.config.service.maintenance);
        }
    }

    #[test]
    fn a_shutdown_action_waits_the_alert_delay_after_the_service_starts() {
        for resumed in [10_008, 10_008 - 3600, 10_008 + 3600] {
            let mut f = fixture();
            let always = graph_of(vec![Block::new(2, Kind::Constant { value: 1.0 }, 0.0, 0.0)]);
            handle(
                &mut f,
                Request::SetActions {
                    actions: vec![shutting_down("Always", always)],
                },
            );
            let hold = u64::from(f.session.config.service.wake_hold);
            for second in 0..8 {
                sample_report(&mut f, 10_000 + second, &status_report());
            }
            let due = resumed + hold - 8;
            for time in resumed..due {
                sample_report(&mut f, time, &status_report());
            }
            assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
            sample_report(&mut f, due, &status_report());
            assert_eq!(*f.done.borrow(), ["power ShutDown"]);
        }
    }

    #[test]
    fn after_maintenance_mode_a_shutdown_action_waits_a_minute_whichever_way_the_clock_steps() {
        let water = |f: &mut Fixture, time: u64, hundredths: i16| {
            f.session
                .sample(
                    time,
                    Some(&status_with_water(hundredths)),
                    vec![None; 4],
                    Some(&mut f.port),
                )
                .unwrap();
        };
        for resumed in [20_008, 20_008 - 3600, 20_008 + 3600] {
            for warm_after in [MAINTENANCE_HOLD - 9, MAINTENANCE_HOLD - 8] {
                let mut f = fixture();
                let warm = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
                handle(
                    &mut f,
                    Request::SetActions {
                        actions: vec![shutting_down("Too warm", warm)],
                    },
                );
                for time in 19_970..20_000 {
                    water(&mut f, time, 3400);
                }
                let mut service = f.session.config.service.clone();
                service.maintenance = true;
                handle(
                    &mut f,
                    Request::SetService {
                        settings: service.clone(),
                    },
                );
                service.maintenance = false;
                handle(&mut f, Request::SetService { settings: service });
                for time in 20_000..20_008 {
                    water(&mut f, time, 3400);
                }
                for time in resumed..resumed + warm_after {
                    water(&mut f, time, 3400);
                }
                assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
                water(&mut f, resumed + warm_after, 6500);
                let ran = !f.done.borrow().is_empty();
                assert_eq!(
                    ran,
                    warm_after == MAINTENANCE_HOLD - 8,
                    "{resumed} {warm_after}"
                );
            }
        }
    }

    #[test]
    fn a_shutdown_action_does_not_run_on_a_value_never_read_since_the_service_started() {
        for delay in [0, 20] {
            let mut f = fixture();
            let sensor = VirtualSensor {
                id: "water".into(),
                name: "Water".into(),
                active: true,
                unit: Unit::Celsius,
                keep: false,
                graph: graph_of(vec![reading(2, "octo/sensor1")]),
            };
            handle(
                &mut f,
                Request::SetVirtualSensors {
                    sensors: vec![sensor],
                },
            );
            let direct = graph_of(vec![above_60(3, 2), reading(2, "octo/sensor1")]);
            let through = graph_of(vec![above_60(3, 2), reading(2, "host/virtual/water")]);
            let mut actions = vec![
                shutting_down("Too warm", direct),
                shutting_down("Too warm by the sensor", through),
            ];
            for action in &mut actions {
                action.delay = delay;
            }
            handle(&mut f, Request::SetActions { actions });
            for second in 0..40 {
                f.session
                    .sample(1000 + second, None, vec![None; 4], None)
                    .unwrap();
            }
            assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());

            let water = |f: &mut Fixture, time: u64, hundredths: i16| {
                f.session
                    .sample(
                        time,
                        Some(&status_with_water(hundredths)),
                        vec![None; 4],
                        Some(&mut f.port),
                    )
                    .unwrap();
            };
            let mut first = 1040;
            if delay == 0 {
                water(&mut f, first, 3400);
                assert!(f.done.borrow().is_empty(), "{:?}", f.done.borrow());
                first += 1;
            }
            let due = first + u64::from(delay);
            for time in first..due {
                water(&mut f, time, 6500);
            }
            assert!(f.done.borrow().is_empty(), "{delay}: {:?}", f.done.borrow());
            water(&mut f, due, 6500);
            assert_eq!(*f.done.borrow(), ["power ShutDown", "power ShutDown"]);
        }
    }

    fn rule_on_load(profile: u8) -> coldplate_ipc::AutoRule {
        coldplate_ipc::AutoRule {
            profile,
            conditions: vec![coldplate_ipc::RuleCondition::Compare {
                value: "host/cpu/load".into(),
                test: coldplate_ipc::Compare::Greater,
                than: 50.0,
                to: 0.0,
                delay: 0,
                band: 0.0,
                release: 0,
            }],
        }
    }

    #[test]
    fn at_a_start_the_rules_wait_for_a_value_not_yet_read_before_they_load_a_profile() {
        let start = |f: &mut Fixture| {
            let mut profiles = GlobalProfiles::default();
            profiles.profiles[0].actions = vec![device_profile(4)];
            profiles.profiles[1].actions = vec![device_profile(3)];
            profiles.automatic = true;
            profiles.rules = vec![rule_on_load(2)];
            handle(f, Request::SetGlobalProfiles { profiles });
            f.port.log.clear();
        };
        let load = |percent: Option<i64>| vec![None, None, percent, None];

        let mut f = fixture();
        start(&mut f);
        f.session
            .sample(1000, Some(&status_report()), load(None), Some(&mut f.port))
            .unwrap();
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        f.session
            .sample(
                1001,
                Some(&status_report()),
                load(Some(8000)),
                Some(&mut f.port),
            )
            .unwrap();
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 3);

        let mut f = fixture();
        start(&mut f);
        for second in 0..10 {
            f.session
                .sample(
                    1000 + second,
                    Some(&status_report()),
                    load(None),
                    Some(&mut f.port),
                )
                .unwrap();
        }
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        f.session
            .sample(1010, Some(&status_report()), load(None), Some(&mut f.port))
            .unwrap();
        assert_eq!(f.port.log, ["write settings"]);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), 4);
    }

    fn status_holding(overrides: &[Override; OVERRIDE_CHANNELS]) -> Vec<u8> {
        let mut report = status_with_water(3400);
        for (index, one) in overrides.iter().enumerate() {
            let at = 0xE5 + 8 * index;
            report[at..at + 2].copy_from_slice(&one.input_offset.to_be_bytes());
            report[at + 2..at + 4].copy_from_slice(&one.output_offset.to_be_bytes());
            report[at + 4..at + 6].copy_from_slice(&one.output_scale.to_be_bytes());
        }
        report
    }

    #[test]
    fn a_refused_override_is_never_sent_even_after_a_restart() {
        for blocked in ["engine.toml", "accounts.json"] {
            let mut f = fixture();
            let path = f.config_path.with_file_name(blocked);
            let automation = f.config_path.with_file_name("automation.json");
            let original = b"{ \"version\": 5, \"overrides\": [] }\n";
            fs::create_dir_all(&path).unwrap();
            fs::write(&automation, original).unwrap();
            let reply = handle(
                &mut f,
                Request::SetOverride {
                    fan: 8,
                    settings: FanOverride {
                        input_offset: 1.5,
                        ..FanOverride::default()
                    },
                },
            );
            assert!(matches!(&reply.reply[..], [Event::Failed { .. }]));
            assert_eq!(fs::read(&automation).unwrap(), original);
            let neutral = status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
            sample_report(&mut f, 1, &neutral);
            assert!(f.port.overrides.is_empty());
            fs::remove_dir(&path).unwrap();

            f.session = Session::new(
                Config::load_or_default(&f.config_path).unwrap(),
                Some(f.config_path.clone()),
                f.session.folders.clone(),
                f.session.hardware.clone(),
                Box::new(FakeDoer {
                    done: Rc::clone(&f.done),
                }),
            );
            f.session.connected(&mut f.port, octo()).unwrap();
            sample_report(&mut f, 2, &neutral);
            assert!(f.port.overrides.is_empty());
        }
    }

    #[test]
    fn an_override_is_sent_when_the_device_holds_something_else() {
        let mut f = fixture();
        let neutral = [Override::NONE; OVERRIDE_CHANNELS];
        let sample = |f: &mut Fixture, time: u64, held: &[Override; OVERRIDE_CHANNELS]| {
            f.session
                .sample(
                    time,
                    Some(&status_holding(held)),
                    vec![Some(6550); 4],
                    Some(&mut f.port),
                )
                .unwrap();
        };
        sample(&mut f, 1, &neutral);
        assert!(f.port.overrides.is_empty());

        let settings = FanOverride {
            input_offset: 1.5,
            output_offset: -10.0,
            output_scale: 1.2,
            ..FanOverride::default()
        };
        handle(&mut f, Request::SetOverride { fan: 8, settings });
        sample(&mut f, 2, &neutral);
        let mut wanted = neutral;
        wanted[7] = Override {
            input_offset: 150,
            output_offset: -1000,
            output_scale: 1200,
        };
        assert_eq!(f.port.overrides, [wanted]);
        sample(&mut f, 3, &wanted);
        assert_eq!(f.port.overrides.len(), 1);
        sample(&mut f, 4, &neutral);
        assert_eq!(f.port.overrides.len(), 2);

        handle(
            &mut f,
            Request::SetOverride {
                fan: 8,
                settings: FanOverride::default(),
            },
        );
        sample(&mut f, 5, &wanted);
        assert_eq!(f.port.overrides.last(), Some(&neutral));

        for settings in [
            FanOverride {
                output_scale: -1.0,
                ..FanOverride::default()
            },
            FanOverride {
                input_offset: f64::NAN,
                ..FanOverride::default()
            },
        ] {
            let refused = handle(&mut f, Request::SetOverride { fan: 8, settings });
            assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
        }
    }

    fn wanting_an_override_on_fan_8(firmware: u16) -> Fixture {
        let mut f = fixture();
        let settings = FanOverride {
            input_offset: 1.5,
            ..FanOverride::default()
        };
        handle(&mut f, Request::SetOverride { fan: 8, settings });
        f.session.device.as_mut().unwrap().info.firmware = firmware;
        let neutral = status_holding(&[Override::NONE; OVERRIDE_CHANNELS]);
        for time in 1..=3 {
            f.session
                .sample(time, Some(&neutral), vec![None; 4], Some(&mut f.port))
                .unwrap();
        }
        f
    }

    #[test]
    fn no_override_packet_goes_to_an_octo_below_firmware_1017() {
        let f = wanting_an_override_on_fan_8(1016);
        assert!(f.port.overrides.is_empty());
        let f = wanting_an_override_on_fan_8(1017);
        assert_eq!(f.port.overrides.len(), 3);
    }

    fn with_firmware(firmware: u16) -> Vec<u8> {
        let mut report = before_restart();
        report[FIRMWARE_OFFSET..FIRMWARE_OFFSET + 2].copy_from_slice(&firmware.to_be_bytes());
        report
    }

    fn fed_and_overridden(f: &mut Fixture) {
        feed(f, 1, "hwmon/cpu/temp1");
        let settings = FanOverride {
            input_offset: 1.5,
            ..FanOverride::default()
        };
        handle(f, Request::SetOverride { fan: 8, settings });
        f.port.log.clear();
        f.port.sent.clear();
        f.port.overrides.clear();
    }

    #[test]
    fn buffered_reports_feed_once_and_still_check_each_firmware() {
        let mut f = fixture();
        fed_and_overridden(&mut f);
        let mut latest = None;
        let fresh = later(&before_restart(), 2, None);
        for report in [before_restart(), with_firmware(1), fresh.clone()] {
            f.session.keep_latest_status(&mut latest, report).unwrap();
        }
        assert_eq!(latest.as_ref(), Some(&fresh));
        sample_report(&mut f, 1, &latest.take().unwrap());
        assert_eq!(f.port.sent.len(), 1);
        for _ in 0..3 {
            f.session
                .keep_latest_status(&mut latest, with_firmware(1))
                .unwrap();
        }
        let result = f.session.keep_latest_status(&mut latest, fresh);
        assert!(matches!(result, Err(DeviceError::NotRunning(_))));
        assert_eq!(f.port.sent.len(), 1);
    }

    #[test]
    fn two_status_reports_without_a_running_firmware_send_nothing_and_a_third_lets_go() {
        let mut f = fixture();
        fed_and_overridden(&mut f);
        let odd = with_firmware(1);
        sample_report(&mut f, 1, &odd);
        sample_report(&mut f, 2, &with_firmware(0));
        assert!(f.port.log.is_empty());
        assert!(f.port.sent.is_empty());
        assert!(f.port.overrides.is_empty());
        let third = f
            .session
            .sample(3, Some(&odd), Vec::new(), Some(&mut f.port));
        assert!(matches!(third, Err(DeviceError::NotRunning(_))));
        assert!(f.port.sent.is_empty() && f.port.overrides.is_empty());
        sample_report(&mut f, 4, &before_restart());
        assert!(!f.port.sent.is_empty());
    }

    #[test]
    fn after_one_odd_status_report_no_save_or_setting_goes_out_until_a_running_one() {
        let mut f = fixture();
        handle(&mut f, set("fan8.power", 500));
        f.port.log.clear();
        sample_report(&mut f, 1, &with_firmware(1));
        let due = f.start + SAVE_DELAY;
        f.session.tick(Some(&mut f.port), due).unwrap();
        f.session
            .handle(set("fan8.power", 600), Some(&mut f.port), due);
        f.session.save_now(&mut f.port).unwrap();
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert!(f.port.log.is_empty());
        assert_eq!(fan8_power(&f.port), 500);
        sample_report(&mut f, 2, &before_restart());
        f.session.tick(Some(&mut f.port), due).unwrap();
        assert_eq!(f.port.log, ["save"]);
    }

    #[test]
    fn a_device_whose_query_shows_no_running_firmware_is_not_touched() {
        let mut f = fixture();
        for firmware in [1, 999] {
            let mut port = FakePort::new();
            let info = DeviceInfo { firmware, ..octo() };
            let connected = f.session.connected(&mut port, info);
            assert!(matches!(connected, Err(DeviceError::NotRunning(_))));
            assert!(port.log.is_empty() && port.looked.is_empty());
            assert!(port.sent.is_empty() && port.overrides.is_empty());
        }
    }

    #[test]
    fn a_strip_override_scales_its_brightness_as_recorded() {
        let mut f = fixture();
        let neutral = [Override::NONE; OVERRIDE_CHANNELS];
        let sample = |f: &mut Fixture, time: u64, held: &[Override; OVERRIDE_CHANNELS]| {
            f.session
                .sample(
                    time,
                    Some(&status_holding(held)),
                    vec![Some(6550); 4],
                    Some(&mut f.port),
                )
                .unwrap();
        };
        let mut wanted = neutral;
        let settings = FanOverride {
            input_offset: 5.0,
            output_offset: 5.0,
            output_scale: 0.5,
            ..FanOverride::default()
        };
        handle(&mut f, Request::SetStripOverride { strip: 2, settings });
        sample(&mut f, 1, &neutral);
        wanted[9].output_scale = 500;
        assert_eq!(f.port.overrides.last(), Some(&wanted));

        let refused = handle(
            &mut f,
            Request::SetStripOverride {
                strip: 0,
                settings: FanOverride::default(),
            },
        );
        assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
    }

    #[test]
    fn an_override_from_a_percentage_scales_by_its_share() {
        let mut f = fixture();
        let mut level = input("inv");
        level.decimals = 1;
        handle(
            &mut f,
            Request::SetInputs {
                inputs: vec![level],
            },
        );
        handle(
            &mut f,
            Request::SetInput {
                id: "inv".into(),
                value: 20.8,
            },
        );
        let settings = FanOverride {
            linked: true,
            input_source: "host/input/inv".into(),
            output_source: "host/input/inv".into(),
            scale_source: "host/input/inv".into(),
            ..FanOverride::default()
        };
        handle(&mut f, Request::SetOverride { fan: 8, settings });
        let strip = FanOverride {
            linked: true,
            scale_source: "host/input/inv".into(),
            ..FanOverride::default()
        };
        handle(
            &mut f,
            Request::SetStripOverride {
                strip: 1,
                settings: strip,
            },
        );
        let neutral = [Override::NONE; OVERRIDE_CHANNELS];
        f.session
            .sample(
                1,
                Some(&status_holding(&neutral)),
                vec![Some(6550); 4],
                Some(&mut f.port),
            )
            .unwrap();
        let sent = f.port.overrides.last().expect("the override was sent");
        assert_eq!(
            sent[7],
            Override {
                input_offset: 2080,
                output_offset: 2080,
                output_scale: 208
            }
        );
        assert_eq!(
            sent[8],
            Override {
                output_scale: 208,
                ..Override::NONE
            }
        );
    }

    #[test]
    fn raw_outputs_cannot_change_an_octo_override() {
        for settings in [
            FanOverride {
                linked: true,
                input_source: "host/aquaero/aux/led3".into(),
                output_source: "host/aquaero-usb/abc/aux/power2".into(),
                scale_source: "host/aquaero/aux/relay".into(),
                ..FanOverride::default()
            },
            FanOverride {
                linked: true,
                scale_source: "host/aquastreamultimate/abc/fan/torque-raw".into(),
                ..FanOverride::default()
            },
            FanOverride {
                linked: true,
                scale_source: "host/aquastreamultimate/abc/fan/output-raw".into(),
                ..FanOverride::default()
            },
        ] {
            let mut f = fixture();
            for request in [
                Request::SetOverride {
                    fan: 8,
                    settings: settings.clone(),
                },
                Request::SetStripOverride {
                    strip: 1,
                    settings: settings.clone(),
                },
            ] {
                let refused = handle(&mut f, request);
                assert!(matches!(&refused.reply[..], [Event::Failed { .. }]));
            }
            assert!(f.session.config.play.overrides.is_empty());
            f.session.config.play.overrides = vec![settings; OVERRIDE_CHANNELS];
            let held = f
                .session
                .overrides_now(&|id| Some(if id.ends_with("relay") { 0.0 } else { 5882.0 }));
            assert_eq!(held, [Override::NONE; OVERRIDE_CHANNELS]);
        }
    }

    #[test]
    fn a_linked_override_is_held_to_the_typed_ranges() {
        let mut f = fixture();
        let mut big = input("big");
        big.unit = Unit::Number;
        big.minimum = -1000.0;
        big.maximum = 1000.0;
        handle(&mut f, Request::SetInputs { inputs: vec![big] });
        let settings = FanOverride {
            linked: true,
            input_source: "host/input/big".into(),
            output_source: "host/input/big".into(),
            scale_source: "host/input/big".into(),
            ..FanOverride::default()
        };
        handle(&mut f, Request::SetOverride { fan: 8, settings });
        let strip = FanOverride {
            linked: true,
            scale_source: "host/input/big".into(),
            ..FanOverride::default()
        };
        handle(
            &mut f,
            Request::SetStripOverride {
                strip: 1,
                settings: strip,
            },
        );
        let neutral = [Override::NONE; OVERRIDE_CHANNELS];
        for (time, value, offset, scale) in [(1, 500.0, 10_000, 10_000), (2, -500.0, -10_000, 0)] {
            handle(
                &mut f,
                Request::SetInput {
                    id: "big".into(),
                    value,
                },
            );
            f.session
                .sample(
                    time,
                    Some(&status_holding(&neutral)),
                    vec![Some(6550); 4],
                    Some(&mut f.port),
                )
                .unwrap();
            let sent = f.port.overrides.last().expect("the override was sent");
            assert_eq!(
                sent[7],
                Override {
                    input_offset: offset,
                    output_offset: offset,
                    output_scale: scale
                }
            );
            assert_eq!(
                sent[8],
                Override {
                    output_scale: scale,
                    ..Override::NONE
                }
            );
        }
    }

    fn recorded(text: &str) -> Vec<u8> {
        let digits: String = text.lines().filter(|line| !line.starts_with('#')).collect();
        (0..digits.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
            .collect()
    }

    fn before_restart() -> Vec<u8> {
        recorded(include_str!(
            "../../coldplate-proto/testdata/status-firmware-1021.hex"
        ))
    }

    fn after_restart() -> Vec<u8> {
        recorded(include_str!(
            "../../coldplate-proto/testdata/status-after-restart.hex"
        ))
    }

    fn later(report: &[u8], seconds: u32, checksum: Option<u16>) -> Vec<u8> {
        let mut report = report.to_vec();
        let uptime = u32::from_be_bytes(report[0x14..0x18].try_into().unwrap()) + 10 * seconds;
        report[0x14..0x18].copy_from_slice(&uptime.to_be_bytes());
        if let Some(checksum) = checksum {
            report[0x0F..0x11].copy_from_slice(&checksum.to_be_bytes());
        }
        report
    }

    fn sample_report(f: &mut Fixture, time: u64, report: &[u8]) -> Vec<Event> {
        f.session
            .sample(time, Some(report), vec![Some(4000); 4], Some(&mut f.port))
            .unwrap()
    }

    fn sample_change(f: &mut Fixture, time: u64, report: &[u8]) -> Vec<Event> {
        let held = sample_report(f, time, report);
        assert_eq!(notice_in(&held), None, "one report is not enough");
        sample_report(f, time, &later(report, 1, None))
    }

    fn remote_fixture() -> Fixture {
        let mut f = fixture();
        f.session.set_mark(Some("demo".into()));
        let mut settings = coldplate_ipc::HomeAssistantSwitches {
            on: true,
            ..Default::default()
        };
        settings.access.control = true;
        settings.access.values = true;
        settings
            .access
            .sources
            .push(coldplate_ipc::assistant::RemoteValue {
                id: "room".into(),
                name: "Room".into(),
                unit: Unit::Celsius,
                min_hundredths: -2000,
                max_hundredths: 6000,
                age: 10,
            });
        assert_eq!(
            handle(&mut f, Request::SetHomeAssistant { settings }).reply,
            vec![Event::Done]
        );
        f
    }

    fn assistant_command(f: &mut Fixture, command: serde_json::Value) -> serde_json::Value {
        let (_, reply) = f.session.apply_home_assistant(
            serde_json::from_value(command).unwrap(),
            Some(&mut f.port),
            f.start,
        );
        serde_json::from_str(&reply).unwrap()
    }

    #[test]
    fn a_remote_reading_expires_through_two_virtual_sensors_even_with_fallbacks() {
        let mut f = remote_fixture();
        let sensors = [("one", "host/remote/room"), ("two", "host/virtual/one")]
            .map(|(id, source)| VirtualSensor {
                id: id.into(),
                name: id.into(),
                active: true,
                unit: Unit::Celsius,
                keep: true,
                graph: graph_of(vec![reading(2, source)]),
            })
            .to_vec();
        assert_eq!(
            handle(&mut f, Request::SetVirtualSensors { sensors }).reply,
            vec![Event::Done]
        );
        assert_eq!(feed(&mut f, 1, "virtual/two").reply, vec![Event::Done]);
        let packet = |f: &mut Fixture, time| {
            f.session
                .sample(time, Some(&status_report()), vec![], Some(&mut f.port))
                .unwrap();
            f.port.sent.last().unwrap()[0]
        };
        let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
        for invalid in [
            serde_json::json!({"value":23,"unit":"percent"}),
            serde_json::json!({"value":1000,"unit":"celsius"}),
        ] {
            let mut bad = value.clone();
            bad["values"]["host/remote/room"] = invalid;
            assert_eq!(assistant_command(&mut f, bad)["ok"], false);
        }
        assert_eq!(assistant_command(&mut f, value.clone())["ok"], true);
        assert_eq!(assistant_command(&mut f, value.clone())["ok"], false);
        assert_eq!(
            packet(&mut f, 1),
            Some(SoftwareSensorValue::Temperature(Temperature(2150)))
        );
        f.session.woke();
        assert_eq!(packet(&mut f, 2), None);
        f.start += Duration::from_secs(2);
        assert_eq!(assistant_command(&mut f, value.clone())["ok"], true);
        assert_eq!(packet(&mut f, 20), None);
        f.start -= Duration::from_secs(20);
        f.session.assistant.last.clear();
        assert_eq!(assistant_command(&mut f, value)["ok"], true);
        assert_eq!(packet(&mut f, 21), None);
    }

    #[test]
    fn no_remote_software_sensor_can_drive_a_pump_or_a_fan_it_follows() {
        let mut f = remote_fixture();
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        let fan = Fan::from_number(3).unwrap();
        assert_eq!(feed(&mut f, 1, "remote/room").reply, vec![Event::Done]);
        let mut report = f.port.settings.clone();
        report.set_mode(pump(), FanMode::Follows(fan)).unwrap();
        report.set_mode(fan, FanMode::Curve).unwrap();
        report
            .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
            .unwrap();
        report.set(Setting::HoldMinimumPower(fan), 1).unwrap();
        report.set(Setting::MinimumPower(fan), 3000).unwrap();
        report.set(Setting::MaximumPower(fan), 10000).unwrap();
        report.set(Setting::FallbackPower(fan), 10000).unwrap();
        let before = f.port.settings.clone();
        let outcome = handle(
            &mut f,
            Request::WriteSettings {
                report: hex::encode(report.as_report()),
            },
        );
        assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
        assert_eq!(before, f.port.settings);
    }

    #[test]
    fn an_external_change_cannot_pass_a_remote_temperature_to_a_pump_even_after_unbinding() {
        let mut f = remote_fixture();
        assert_eq!(feed(&mut f, 1, "remote/room").reply, vec![Event::Done]);
        let fan = Fan::from_number(8).unwrap();
        let mut report = f.port.settings.clone();
        report.set_mode(fan, FanMode::Curve).unwrap();
        report
            .set(Setting::Source(fan), SOFTWARE_SOURCE_FIRST)
            .unwrap();
        report.set(Setting::MaximumPower(fan), 10000).unwrap();
        report.set(Setting::FallbackPower(fan), 0).unwrap();
        for point in coldplate_proto::octo::CurvePoint::all() {
            let n = point.index() as i32;
            report
                .set(Setting::CurveTemperature(fan, point), 2000 + 100 * n)
                .unwrap();
            report
                .set(Setting::CurvePower(fan, point), 1000 + 600 * n)
                .unwrap();
        }
        let take = |f: &mut Fixture, time| {
            f.session
                .sample(time, Some(&status_report()), vec![], Some(&mut f.port))
                .unwrap();
            f.port.sent.last().unwrap()[0]
        };
        let set = |f: &mut Fixture, s: &Settings| {
            f.port.settings = s.clone();
            f.session.device.as_mut().unwrap().settings = s.clone();
        };
        let holding = Some(SoftwareSensorValue::Temperature(Temperature(3500)));
        let value = serde_json::json!({"do":"feed-value","seen":1,"values":{"host/remote/room":{"value":21.5,"unit":"celsius"}}});
        assert_eq!(assistant_command(&mut f, value.clone())["ok"], true);
        set(&mut f, &report);
        assert_eq!(take(&mut f, 1), holding);
        assert_eq!(assistant_command(&mut f, value)["ok"], false);
        assert_eq!(
            handle(
                &mut f,
                Request::MarkPump {
                    fan: 8,
                    pump: Some(true)
                }
            )
            .reply,
            vec![Event::Done]
        );
        assert_eq!(take(&mut f, 2), holding);
        assert_eq!(
            handle(
                &mut f,
                Request::SetHomeAssistant {
                    settings: Default::default()
                }
            )
            .reply,
            vec![Event::Done]
        );
        assert_eq!(
            handle(
                &mut f,
                Request::SetSoftwareSensor {
                    sensor: 1,
                    source: None
                }
            )
            .reply,
            vec![Event::Done]
        );
        f.session.config.service.safe_mode = true;
        assert_eq!(take(&mut f, 3), holding);
        let other = Fan::from_number(3).unwrap();
        report.set_mode(other, FanMode::TargetTemperature).unwrap();
        report
            .set(Setting::Source(other), SOFTWARE_SOURCE_FIRST)
            .unwrap();
        report.set(Setting::FactorP(other), 1000).unwrap();
        set(&mut f, &report);
        assert_eq!(take(&mut f, 4), None);
        report.set_mode(other, FanMode::PowerPreset).unwrap();
        set(&mut f, &report);
        assert_eq!(take(&mut f, 5), holding);
        report.set_mode(fan, FanMode::PowerPreset).unwrap();
        set(&mut f, &report);
        assert_eq!(take(&mut f, 6), None);
        assert!(!f.session.feeds_software_sensors());
    }

    #[test]
    fn a_remote_profile_cannot_change_a_pump_or_an_alarm_or_keep_the_start_profile() {
        let mut f = remote_fixture();
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        handle(&mut f, Request::SaveProfile { profile: 1 });
        let mut target = f.port.settings.clone();
        let fan = Fan::from_number(8).unwrap();
        target.set(Setting::PowerPreset(fan), 2500).unwrap();
        let store = |f: &Fixture, report: &Settings| {
            f.session
                .device
                .as_ref()
                .unwrap()
                .profiles
                .save(2, report.as_report())
                .unwrap()
        };
        store(&f, &target);
        let mut profiles = GlobalProfiles::default();
        profiles.profiles[1].actions = vec![device_profile(2)];
        handle(&mut f, Request::SetGlobalProfiles { profiles });
        let mark = f
            .session
            .config
            .accounts
            .home_assistant
            .get_mut("demo")
            .unwrap();
        mark.access.profiles.insert(2);
        let load = |f: &mut Fixture| {
            assistant_command(
                f,
                serde_json::json!({"do":"load-profile","seen":1,"profile":2}),
            )
        };
        let before = f.port.settings.clone();
        assert_eq!(load(&mut f)["code"], "not-settled");
        f.session
            .sample(1, Some(&status_report()), vec![], Some(&mut f.port))
            .unwrap();
        f.session.reading.0 = Status::parse(&status_with_alarms(1, 1)).ok();
        assert_eq!(load(&mut f)["code"], "not-settled");
        f.session.reading.0 = Status::parse(&status_report()).ok();
        for setting in [Setting::PowerPreset(pump()), Setting::FanSpeedAlarm(fan)] {
            let mut bad = target.clone();
            bad.set(setting, 1).unwrap();
            store(&f, &bad);
            assert_eq!(load(&mut f)["ok"], false);
            assert_eq!(f.port.settings, before);
        }
        store(&f, &target);
        let start = f.session.state.stored.profile;
        let result = load(&mut f);
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(f.session.state.stored.profile, start);
        assert_eq!(fan8_power(&f.port), 2500);
    }

    fn pump() -> Fan {
        Fan::from_number(7).unwrap()
    }

    fn pump_kept_in_profile_1(f: &mut Fixture) -> Settings {
        handle(
            f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        preset_kept_in_profile_1(f)
    }

    fn preset_kept_in_profile_1(f: &mut Fixture) -> Settings {
        handle(f, set("fan7.mode", 0));
        handle(f, set("fan7.power", 3000));
        handle(f, Request::SaveProfile { profile: 1 });
        let mut older = f.port.settings.clone();
        let fan = pump();
        older.set_mode(fan, FanMode::Curve).unwrap();
        older.set(Setting::MinimumPower(fan), 300).unwrap();
        older.set(Setting::MaximumPower(fan), 10_000).unwrap();
        older.set(Setting::FallbackPower(fan), 10_000).unwrap();
        for point in coldplate_proto::octo::CurvePoint::all() {
            let at = point.index() as i32;
            older
                .set(Setting::CurvePower(fan, point), 500 + 8500 * at / 15)
                .unwrap();
        }
        older
    }

    fn notice_in(events: &[Event]) -> Option<Option<ChangedNotice>> {
        events.iter().find_map(|event| match event {
            Event::DeviceChanged { notice } => Some(notice.clone()),
            _ => None,
        })
    }

    #[test]
    fn a_device_that_started_again_with_other_settings_than_its_profile_is_asked_about() {
        let mut f = fixture();
        let older = pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        sample_report(&mut f, 2, &later(&before_restart(), 1, None));
        assert!(f.done.borrow().is_empty());

        f.port.settings = older;
        let writes = f.port.log.len();
        let events = sample_change(&mut f, 3, &after_restart());
        assert_eq!(f.port.log.len(), writes);
        let notice = notice_in(&events).flatten().expect("the user is asked");
        assert!(notice.restarted);
        assert_eq!(notice.profile, 1);
        assert_eq!(
            notice.pumps,
            [coldplate_ipc::PumpFloor {
                fan: 7,
                lowest: 0,
                kept: 3000,
            }]
        );
        let done = f.done.borrow().clone();
        assert_eq!(done.len(), 1, "{done:?}");
        let events = sample_report(&mut f, 4, &later(&after_restart(), 1, None));
        assert_eq!(notice_in(&events), None);
        assert_eq!(f.done.borrow().len(), 1);

        let outcome = handle(
            &mut f,
            Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
            },
        );
        assert_eq!(outcome.reply, [Event::Done]);
        assert_eq!(notice_in(&outcome.broadcast), Some(None));
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
        assert_eq!(f.port.settings.mode(pump()), FanMode::PowerPreset);
    }

    fn connect_again(f: &mut Fixture) -> Vec<Event> {
        f.session.disconnected();
        f.session
            .connected(
                &mut f.port,
                DeviceInfo {
                    name: "OCTO".into(),
                    serial: "12345-00042".into(),
                    firmware: 1021,
                    hardware: 1000,
                },
            )
            .unwrap()
    }

    fn pump_marks_in(events: &[Event]) -> Option<Vec<Option<bool>>> {
        events.iter().find_map(|event| match event {
            Event::PumpMarks { marks } => Some(marks.clone()),
            _ => None,
        })
    }

    #[test]
    fn a_pump_known_by_its_name_stays_one_when_the_device_comes_back_with_other_names() {
        let mut f = fixture();
        f.port
            .names
            .set(NameSlot::Fan(pump()), "Loop pump")
            .unwrap();
        connect_again(&mut f);
        let older = preset_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());

        f.port.settings = older;
        f.port.names.set(NameSlot::Fan(pump()), "Fan 7").unwrap();
        let fan = |number| Fan::from_number(number).unwrap();
        f.port.names.set(NameSlot::Fan(fan(5)), "Pump 2").unwrap();
        let events = sample_change(&mut f, 2, &after_restart());
        let notice = notice_in(&events).flatten().expect("the user is asked");
        assert_eq!(
            notice.pumps,
            [coldplate_ipc::PumpFloor {
                fan: 7,
                lowest: 0,
                kept: 3000,
            }]
        );
        assert_eq!(pump_marks_in(&events).unwrap()[4], Some(true));

        f.session.device.as_mut().unwrap().save_at = None;
        f.port.names.set(NameSlot::Fan(fan(3)), "Pump 3").unwrap();
        let events = f.session.refresh(&mut f.port).unwrap();
        assert_eq!(pump_marks_in(&events).unwrap()[2], Some(true));
    }

    #[test]
    fn an_output_switched_off_as_a_pump_stays_off_when_the_device_is_opened_again() {
        let mut f = fixture();
        f.port.names.set(NameSlot::Fan(pump()), "Pump").unwrap();
        connect_again(&mut f);
        handle(
            &mut f,
            Request::MarkPump {
                fan: 7,
                pump: Some(false),
            },
        );

        let outcome = handle(&mut f, Request::MarkPump { fan: 7, pump: None });
        assert_eq!(pump_marks_in(&outcome.broadcast).unwrap()[6], Some(true));
    }

    #[test]
    fn a_restart_puts_no_profile_back_when_the_choice_is_nothing() {
        let mut f = fixture();
        let mut service = f.session.config.service.clone();
        service.restart = RestartChoice::Nothing;
        handle(&mut f, Request::SetService { settings: service });
        let older = pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        f.port.settings = older.clone();
        sample_change(&mut f, 2, &after_restart());
        assert_eq!(f.port.settings, older);
    }

    fn stored(f: &Fixture, profile: u8) -> Settings {
        let device = f.session.device.as_ref().unwrap();
        Settings::from_report(&device.profiles.load(profile).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn a_change_not_saved_by_hand_comes_back_when_the_device_starts_with_older_settings() {
        let mut f = fixture();
        let first = f.port.settings.clone();
        handle(
            &mut f,
            Request::SetName {
                slot: "fan7".into(),
                name: "Pump".into(),
            },
        );
        handle(&mut f, set("fan7.mode", 0));
        handle(&mut f, set("fan7.power", 3000));
        assert_eq!(stored(&f, 1), f.port.settings);
        sample_report(&mut f, 1, &before_restart());
        sample_report(&mut f, 2, &later(&before_restart(), 1, None));

        f.port.settings = first;
        let events = sample_change(&mut f, 3, &after_restart());
        let notice = notice_in(&events).flatten().expect("the user is asked");
        assert_eq!(notice.profile, 1);
        assert_eq!(
            notice.pumps,
            [coldplate_ipc::PumpFloor {
                fan: 7,
                lowest: 0,
                kept: 3000,
            }]
        );
        let outcome = handle(
            &mut f,
            Request::SwitchProfile {
                profile: 1,
                alarm_now: false,
            },
        );
        assert_eq!(outcome.reply, [Event::Done]);
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    }

    #[test]
    fn a_change_goes_into_the_active_profile_only_while_the_device_holds_it() {
        let mut f = fixture();
        let fan8 = Setting::PowerPreset(Fan::from_number(8).unwrap());
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan8.power", 500));
        let in_2 = stored(&f, 2);
        assert_eq!(stored(&f, 1).get(fan8), 500);
        assert_eq!(in_2.get(fan8), 0);

        handle(&mut f, set("profile", 3));
        assert_eq!(stored(&f, 1).get(fan8), 500);
        assert_eq!(stored(&f, 3).get(fan8), 0);
        handle(&mut f, set("fan8.power", 600));
        assert_eq!(
            stored(&f, 3).get(fan8),
            0,
            "profile 3 was not on the device"
        );

        handle(
            &mut f,
            Request::SwitchProfile {
                profile: 2,
                alarm_now: false,
            },
        );
        assert_eq!(stored(&f, 2), in_2);
        let mut theirs = f.port.settings.clone();
        theirs.set(Setting::PowerPreset(pump()), 2000).unwrap();
        f.port.settings = theirs.clone();
        sample_change(
            &mut f,
            2,
            &later(&before_restart(), 2, Some(theirs.checksum())),
        );
        handle(&mut f, set("fan8.power", 700));
        assert_eq!(fan8_power(&f.port), 700);
        assert_eq!(stored(&f, 2), in_2, "settings from elsewhere stay out");
    }

    #[test]
    fn an_import_goes_into_the_active_profile_and_a_forgotten_alarm_stays_on_in_it() {
        let mut f = fan8_alarm_raised_earlier();
        let (settings, names) = backup(&f);
        let request = import(&f, &settings, Some(&names));
        assert_eq!(handle(&mut f, request).reply, [Event::Done]);
        assert_eq!(stored(&f, 1), settings);

        let start = f.start;
        forget_fan8(&mut f, false, start);
        assert_eq!(alarm_flags(&f.port), [0x00, 0x00]);
        assert_eq!(stored(&f, 1), settings);
        handle(&mut f, set("fan8.power", 900));
        assert_eq!(alarm_flags(&f.port), [0x00, 0x80]);
        assert_eq!(stored(&f, 1), f.port.settings);
    }

    #[test]
    fn a_profile_put_back_is_written_even_when_it_acts_on_the_signal_output_at_once() {
        let mut f = fixture();
        let mut service = f.session.config.service.clone();
        service.restart = RestartChoice::PutBack;
        handle(&mut f, Request::SetService { settings: service });
        handle(&mut f, set("alarm.signal-output", 1));
        handle(&mut f, set("alarm.flow.limit", 1000));
        handle(&mut f, set("alarm.flow", 1));
        let mut older = preset_kept_in_profile_1(&mut f);
        older.set(Setting::FlowAlarm, 0).unwrap();
        sample_report(&mut f, 1, &before_restart());
        f.port.settings = older;
        sample_change(&mut f, 2, &after_restart());
        assert_eq!(f.port.settings.get(Setting::FlowAlarm), 1);
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
    }

    fn octo() -> DeviceInfo {
        DeviceInfo {
            name: "OCTO".into(),
            serial: "12345-00042".into(),
            firmware: 1021,
            hardware: 1000,
        }
    }

    fn listening(f: &mut Fixture, effects: &[(usize, Effect)]) {
        let mut service = f.session.config.service.clone();
        service.audio.enabled = true;
        handle(f, Request::SetService { settings: service });
        let settings = &mut f.session.device.as_mut().unwrap().settings;
        for (number, effect) in effects {
            let controller = LedController::from_number(*number).unwrap();
            settings
                .set(Setting::Led(controller, LedField::LedCount), 15)
                .unwrap();
            settings
                .set(
                    Setting::Led(controller, LedField::Effect),
                    i32::from(effect.code()),
                )
                .unwrap();
        }
    }

    fn heard(left: f64, right: f64, both: f64) -> crate::audio::Frame {
        let peak = |decibels: f64| 10f64.powf(decibels / 20.0);
        crate::audio::Frame {
            left: peak(left),
            right: peak(right),
            both: peak(both),
            bands: [-120.0; 24],
        }
    }

    fn send_sound_at(f: &mut Fixture, frame: &crate::audio::Frame, millis: u64) {
        let now = f.start + Duration::from_millis(millis);
        f.session.send_sound(Some((frame, now)), &mut f.port, now);
    }

    #[test]
    fn each_sound_controller_gets_the_level_of_its_source_in_its_slot_every_32_ms() {
        let mut f = fixture();
        listening(
            &mut f,
            &[
                (1, Effect::SoundBars),
                (2, Effect::SoundFlash),
                (3, Effect::RotatingRainbow),
                (4, Effect::SoundSlider),
                (12, Effect::SoundShift),
            ],
        );
        for (led, source) in [
            (2, SoundSource::Left),
            (4, SoundSource::None),
            (12, SoundSource::Right),
        ] {
            let outcome = handle(&mut f, Request::SetSoundSource { led, source });
            assert_eq!(outcome.reply, [Event::Done]);
        }
        let frame = heard(-5.2034, -12.474, -11.224);
        send_sound_at(&mut f, &frame, 0);
        send_sound_at(&mut f, &frame, 20);
        send_sound_at(&mut f, &frame, 32);
        assert_eq!(f.port.sound.len(), 2);
        for packet in &f.port.sound {
            assert_eq!(packet[0], [191, 0, 0, 0]);
            assert!(packet[1][0] > 0);
            assert_eq!(packet[1][1..], [0; 3]);
            assert_eq!(packet[2..11], [[0; 4]; 9]);
            assert!(packet[11][0] > 0);
            assert_eq!(packet[11][1..], [184, 0, 0]);
        }

        let saved = Config::load_or_default(&f.config_path).unwrap();
        assert_eq!(saved.sound_sources, f.session.config.sound_sources);

        let old = std::fs::read_to_string(&f.config_path).unwrap();
        let legacy = old.replace(r#"["left", "none", "none", "none"]"#, r#""left""#);
        assert_ne!(old, legacy);
        std::fs::write(&f.config_path, legacy).unwrap();
        f.session.config = Config::load_or_default(&f.config_path).unwrap();
        send_sound_at(&mut f, &frame, 64);
        assert_eq!(f.port.sound[2][1][1..], [0; 3]);
        assert!(f.port.sound[2][1][0] > 0);
    }

    #[test]
    fn sound_inputs_follow_the_recorded_order_and_hidden_ones_cannot_leak_into_shift_or_bars() {
        let mut f = fixture();
        listening(
            &mut f,
            &[
                (1, Effect::SoundFlash),
                (2, Effect::SoundSlider),
                (3, Effect::SoundShift),
            ],
        );
        use SoundSource::{Filter, Left, Right};
        for (led, slot, source) in [
            (1, 0, Left),
            (1, 1, Right),
            (1, 2, Filter(10)),
            (1, 3, Filter(12)),
            (2, 0, Filter(12)),
            (2, 1, Filter(10)),
            (2, 2, Right),
            (2, 3, Left),
            (3, 0, Right),
            (3, 2, Left),
        ] {
            let outcome = handle(&mut f, Request::SetSoundInput { led, slot, source });
            assert_eq!(outcome.reply, [Event::Done]);
        }
        let saved = Config::load_or_default(&f.config_path).unwrap();
        assert_eq!(saved.sound_sources, f.session.config.sound_sources);
        let mut frame = heard(-5.2034, -200.0, -11.224);
        frame.bands[0] = -11.5;
        for n in 0..=100 {
            send_sound_at(&mut f, &frame, 32 * n);
        }
        let first = f.port.sound.first().unwrap();
        assert_eq!(first[0][2], 255);
        assert_eq!(first[1][1], 255);
        let last = f.port.sound.last().unwrap();
        assert_eq!(
            last[..3],
            [[255, 0, 0, 0], [0, 0, 0, 255], [0, 0, 255, 225]]
        );

        listening(&mut f, &[(1, Effect::SoundShift)]);
        frame.right = frame.left;
        send_sound_at(&mut f, &frame, 3232);
        assert_eq!(f.port.sound.last().unwrap()[0], [255, 225, 0, 214]);
        for slot in [1, 3, 255] {
            let outcome = handle(
                &mut f,
                Request::SetSoundInput {
                    led: 1,
                    slot,
                    source: Right,
                },
            );
            assert!(matches!(&outcome.reply[..], [Event::Failed { .. }]));
        }
        listening(&mut f, &[(1, Effect::SoundBars)]);
        send_sound_at(&mut f, &frame, 3264);
        assert_eq!(f.port.sound.last().unwrap()[0], [225, 0, 0, 0]);
    }

    #[test]
    fn silence_sends_49_zero_packets_then_one_every_620_ms_until_sound_returns() {
        let mut f = fixture();
        listening(&mut f, &[(1, Effect::SoundBars)]);
        let loud = heard(-5.2034, -5.2034, -5.2034);
        let silent = heard(-200.0, -200.0, -200.0);
        send_sound_at(&mut f, &loud, 0);
        for packet in 1..=49 {
            send_sound_at(&mut f, &silent, packet * 32);
        }
        send_sound_at(&mut f, &silent, 50 * 32);
        send_sound_at(&mut f, &silent, 49 * 32 + 619);
        assert_eq!(f.port.sound.len(), 50);
        send_sound_at(&mut f, &silent, 49 * 32 + 620);
        assert_eq!(f.port.sound.len(), 51);
        assert!(
            f.port.sound[1..]
                .iter()
                .all(|levels| *levels == [[0; 4]; 12])
        );

        send_sound_at(&mut f, &loud, 49 * 32 + 700);
        assert_eq!(f.port.sound.len(), 52);
        assert_eq!(f.port.sound[51][0][0], 225);
    }

    #[test]
    fn a_failed_sound_packet_waits_before_retrying_and_does_not_prevent_a_save_at_sleep() {
        let mut f = fixture();
        listening(&mut f, &[(1, Effect::SoundBars)]);
        let loud = heard(-5.2034, -5.2034, -5.2034);
        f.port.fail_lighting = true;
        send_sound_at(&mut f, &loud, 0);
        send_sound_at(&mut f, &loud, 4999);
        assert_eq!(f.port.sound.len(), 1);
        assert_eq!(
            f.session.sound_due(),
            Some(f.start + Duration::from_secs(5))
        );
        f.port.fail_lighting = false;
        send_sound_at(&mut f, &loud, 5000);
        assert_eq!(f.port.sound.len(), 2);
        assert_eq!(f.port.sound[1][0][0], 225);
        f.port.fail_lighting = true;
        handle(&mut f, set("fan8.power", 500));
        f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert_eq!(f.port.sound[2], [[0; 4]; LedController::COUNT]);
        assert_eq!(f.port.log, ["write settings", "save"]);
    }

    #[test]
    fn an_import_restore_or_profile_can_select_screen_lighting_but_cannot_start_its_packets() {
        for restore in [false, true] {
            let mut f = fixture();
            let led = LedController::from_number(1).unwrap();
            let mut settings = f.port.settings.clone();
            settings
                .set(Setting::Led(led, LedField::LedCount), 15)
                .unwrap();
            settings
                .set(
                    Setting::Led(led, LedField::Effect),
                    i32::from(Effect::Ambient.code()),
                )
                .unwrap();
            let request = if restore {
                reviewed(
                    &f,
                    Change::Restore {
                        settings: hex::encode(settings.as_report()),
                        force: false,
                        alarm_now: false,
                    },
                )
            } else {
                import(&f, &settings, None)
            };
            assert_eq!(handle(&mut f, request).reply, [Event::Done]);
            assert_eq!(f.port.settings, settings);
            assert!(f.session.screen_due().is_none());
            assert_eq!(
                handle(&mut f, Request::ShareScreen { on: true }).reply,
                [Event::Done]
            );
            assert!(f.session.screen_due().is_some());
            switch_to(&mut f, 2);
            assert!(f.session.screen_due().is_none());
            switch_to(&mut f, 1);
            assert_eq!(f.port.settings, settings);
            assert!(f.session.screen_due().is_none());
            assert!(f.port.screen.is_empty());
        }
    }

    #[test]
    fn screen_packets_require_sharing_and_stop_after_a_rejected_packet_or_sleep() {
        let mut f = fixture();
        listening(&mut f, &[(1, Effect::Ambient), (7, Effect::Ambient)]);
        let now = Instant::now() + Duration::from_secs(2);
        f.session.send_screen(&mut f.port, now);
        assert!(f.port.screen.is_empty());
        handle(&mut f, Request::ShareScreen { on: true });
        let white = vec![255; 240 * 80 * 3];
        f.session.screen.frame(240, 80, &white);
        for step in 0..20 {
            let at = now + Duration::from_millis(32 * step);
            f.session.send_screen(&mut f.port, at);
            f.session
                .send_screen(&mut f.port, at + Duration::from_millis(31));
        }
        assert_eq!(f.port.screen.len(), 40);
        assert!(
            f.port.screen[..2]
                .iter()
                .all(|frame| frame[4..] == [0; 360])
        );
        assert_eq!(&f.port.screen[38][..8], &[11, 0, 15, 0, 0, 216, 254, 160]);
        assert_eq!(f.port.screen[39][1], 6);
        f.port.fail_lighting = true;
        f.session
            .send_screen(&mut f.port, now + Duration::from_secs(1));
        f.session
            .send_screen(&mut f.port, now + Duration::from_secs(2));
        assert_eq!(f.port.screen.len(), 41);
        assert!(f.session.has_device());
        assert!(f.session.screen_due().is_none());
        handle(&mut f, Request::ShareScreen { on: true });
        let events = f.session.going_to_sleep(Some(&mut f.port)).unwrap();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::ScreenLighting { sharing: false, .. }))
        );
        f.session.woke();
        assert!(f.session.screen_due().is_none());
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn screen_area_maps_an_edge_in_reverse_and_never_writes_settings() {
        let mut f = fixture();
        listening(&mut f, &[(1, Effect::Ambient)]);
        let area = coldplate_ipc::ScreenArea {
            reverse: true,
            brightness: 500,
            ..Default::default()
        };
        handle(&mut f, Request::SetScreenArea { led: 1, area });
        handle(&mut f, Request::ShareScreen { on: true });
        let mut pixels = vec![0; 120 * 80 * 3];
        for row in pixels.as_chunks_mut::<360>().0.iter_mut().take(8) {
            row[..24].fill(255);
        }
        let now = Instant::now() + Duration::from_secs(2);
        f.session.screen.frame(120, 80, &pixels);
        for step in 0..20 {
            f.session
                .send_screen(&mut f.port, now + Duration::from_millis(step * 32));
        }
        let last = f.port.screen.last().unwrap();
        assert_eq!(&last[4..60], &[0; 56]);
        assert_eq!(&last[60..64], &[0, 54, 58, 46]);
        listening(&mut f, &[(1, Effect::SoundBars)]);
        f.session
            .send_screen(&mut f.port, now + Duration::from_secs(1));
        assert!(f.session.screen_due().is_none());
        assert_eq!(f.port.screen.len(), 20);
        assert!(f.port.log.is_empty());
    }

    #[test]
    fn sound_heard_too_long_ago_sends_silence() {
        let mut f = fixture();
        listening(&mut f, &[(1, Effect::SoundBars)]);
        let loud = heard(-5.2034, -5.2034, -5.2034);
        let then = f.start;
        let now = then + Duration::from_millis(300);
        f.session.send_sound(Some((&loud, then)), &mut f.port, now);
        assert_eq!(f.port.sound, [[[0; 4]; LedController::COUNT]]);
    }

    #[test]
    fn letting_go_of_sound_sends_one_zero_packet_and_none_without_a_sound_effect() {
        let mut f = fixture();
        let loud = heard(-5.2034, -5.2034, -5.2034);
        listening(&mut f, &[(1, Effect::RotatingRainbow)]);
        send_sound_at(&mut f, &loud, 0);
        assert!(f.port.sound.is_empty());

        listening(&mut f, &[(1, Effect::SoundBars)]);
        send_sound_at(&mut f, &loud, 0);
        let mut service = f.session.config.service.clone();
        service.audio.enabled = false;
        handle(&mut f, Request::SetService { settings: service });
        send_sound_at(&mut f, &loud, 32);
        send_sound_at(&mut f, &loud, 64);
        assert_eq!(f.port.sound.len(), 2);
        assert_eq!(f.port.sound[1], [[0; 4]; LedController::COUNT]);

        listening(&mut f, &[(1, Effect::SoundBars)]);
        send_sound_at(&mut f, &loud, 96);
        f.session.finish(Some(&mut f.port));
        assert_eq!(f.port.sound.len(), 4);
        assert_eq!(f.port.sound[3], [[0; 4]; LedController::COUNT]);
    }

    #[test]
    fn a_profile_put_back_is_kept_when_the_device_is_opened_afresh() {
        let mut f = fixture();
        let mut service = f.session.config.service.clone();
        service.restart = RestartChoice::PutBack;
        handle(&mut f, Request::SetService { settings: service });
        let older = pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        f.session
            .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
            .unwrap();
        f.port.settings = older;
        sample_change(&mut f, 2, &after_restart());
        assert_eq!(f.port.settings.get(Setting::PowerPreset(pump())), 3000);
        assert!(f.session.take_reopen());
        let put_back = f.port.settings.checksum();
        f.session.connected(&mut f.port, octo()).unwrap();
        f.port.log.clear();
        f.session
            .tick(Some(&mut f.port), Instant::now() + SAVE_DELAY)
            .unwrap();
        assert_eq!(f.port.log, ["save"]);
        let events = sample_report(&mut f, 3, &later(&after_restart(), 1, Some(put_back)));
        assert_eq!(notice_in(&events), None);
    }

    #[test]
    fn a_restart_whose_settings_cannot_be_read_is_seen_once_the_device_is_back() {
        let mut f = fixture();
        let older = pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        f.port.settings = older;
        f.port.fail_reads = true;
        sample_report(&mut f, 2, &after_restart());
        let failed = f.session.sample(
            2,
            Some(&later(&after_restart(), 1, None)),
            vec![Some(4000); 4],
            Some(&mut f.port),
        );
        assert!(failed.is_err());
        f.session.disconnected();
        f.port.fail_reads = false;
        f.session.connected(&mut f.port, octo()).unwrap();
        let events = sample_change(&mut f, 3, &later(&after_restart(), 2, None));
        let notice = notice_in(&events).flatten().expect("the user is asked");
        assert!(notice.restarted);
    }

    #[test]
    fn a_profile_is_put_back_three_times_in_ten_minutes_and_then_asked_about() {
        let mut f = fixture();
        let mut service = f.session.config.service.clone();
        service.restart = RestartChoice::PutBack;
        handle(&mut f, Request::SetService { settings: service });
        pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        for round in 1..=4u32 {
            let mut theirs = f.port.settings.clone();
            theirs
                .set(Setting::PowerPreset(pump()), 1000 + 100 * round as i32)
                .unwrap();
            f.port.settings = theirs.clone();
            let events = sample_change(
                &mut f,
                u64::from(round) + 1,
                &later(&before_restart(), 2 * round, Some(theirs.checksum())),
            );
            if round <= 3 {
                assert_eq!(
                    f.port.settings.get(Setting::PowerPreset(pump())),
                    3000,
                    "round {round}"
                );
            } else {
                assert_eq!(f.port.settings, theirs, "not written a fourth time");
                assert!(notice_in(&events).flatten().is_some(), "the user is asked");
            }
        }

        for at in &mut f.session.put_backs {
            *at -= PUT_BACK_SPAN + Duration::from_secs(1);
        }
        let round = 5u32;
        let mut theirs = f.port.settings.clone();
        theirs
            .set(Setting::PowerPreset(pump()), 1000 + 100 * round as i32)
            .unwrap();
        f.port.settings = theirs.clone();
        let events = sample_change(
            &mut f,
            u64::from(round) + 1,
            &later(&before_restart(), 2 * round, Some(theirs.checksum())),
        );
        assert_eq!(f.port.settings, theirs, "round {round}: not written");
        assert!(notice_in(&events).flatten().is_some(), "round {round}");
    }

    #[test]
    fn settings_with_the_checksum_of_an_older_write_of_coldplates_are_not_taken_for_its_own() {
        let mut f = fixture();
        sample_report(&mut f, 1, &before_restart());
        handle(&mut f, set("fan8.power", 4200));
        let first = f.port.settings.clone();
        handle(&mut f, set("fan8.power", 4300));
        let second = f.port.settings.checksum();
        let events = sample_report(&mut f, 2, &later(&before_restart(), 1, Some(second)));
        assert_eq!(notice_in(&events), None);
        f.port.settings = first.clone();
        let events = sample_change(
            &mut f,
            3,
            &later(&before_restart(), 2, Some(first.checksum())),
        );
        assert!(notice_in(&events).flatten().is_some());
    }

    #[test]
    fn a_device_seen_before_the_service_stopped_is_watched_across_its_restart() {
        let mut f = fixture();
        let older = pump_kept_in_profile_1(&mut f);
        sample_report(&mut f, 1, &before_restart());
        f.session.keep_state();
        let mut session = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        f.port.settings = older;
        let info = DeviceInfo {
            name: "OCTO".into(),
            serial: "12345-00042".into(),
            firmware: 1021,
            hardware: 1000,
        };
        session.connected(&mut f.port, info.clone()).unwrap();
        let held = session
            .sample(2, Some(&after_restart()), Vec::new(), Some(&mut f.port))
            .unwrap();
        assert_eq!(notice_in(&held), None, "one report is not enough");
        let events = session
            .sample(
                2,
                Some(&later(&after_restart(), 1, None)),
                Vec::new(),
                Some(&mut f.port),
            )
            .unwrap();
        assert!(notice_in(&events).flatten().is_some());
        assert!(!session.take_reopen());
        session.keep_state();
        let mut again = Session::new(
            Config::default(),
            Some(f.config_path.clone()),
            f.session.folders.clone(),
            Vec::new(),
            Box::new(FakeDoer::default()),
        );
        let events = again.connected(&mut f.port, info).unwrap();
        assert!(notice_in(&events).flatten().is_some());
    }

    fn ask(f: &mut Fixture, ask: Ask) -> Asked {
        f.session.asked(ask, Some(&mut f.port), f.start)
    }

    fn web_set(name: &str, value: i32, alarm_now: bool) -> Ask {
        Ask::Set {
            name: name.into(),
            value,
            alarm_now,
        }
    }

    #[test]
    fn a_web_edit_queued_before_reconnect_never_reaches_the_new_connection() {
        use crate::web::{Web, WebRequest};

        let web = Web::none();
        for serial in ["12345-00042", "12345-00099"] {
            let mut f = fixture();
            let edit = Ask::Fan {
                fan: 8,
                key: "power".into(),
                value: 500,
            };
            let queued = Instant::now();
            let pending = WebRequest::Page(edit.clone(), queued);
            f.session.disconnected();
            let mut port = FakePort::new();
            let info = DeviceInfo {
                serial: serial.into(),
                ..octo()
            };
            f.session.connected(&mut port, info).unwrap();

            let now = Instant::now();
            let (_, reply) = web.answer_request(&mut f.session, pending, Some(&mut port), now);
            let refused: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(refused["ok"], false, "{reply}");
            assert!(refused["error"].is_string(), "{reply}");
            let fresh = now + SAVE_DELAY;
            f.session.tick(Some(&mut port), fresh).unwrap();
            assert!(port.log.is_empty(), "{:?}", port.log);

            let (_, reply) = web.answer_request(
                &mut f.session,
                WebRequest::Page(edit, fresh),
                Some(&mut port),
                fresh,
            );
            let accepted: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert_eq!(accepted["ok"], true, "{reply}");
            assert_eq!(port.log, ["write settings"]);
            assert_eq!(fan8_power(&port), 500);
        }
    }

    #[test]
    fn the_web_page_writes_a_fan_setting_and_a_curve_point_as_the_window_does() {
        let mut f = fixture();
        let fan = Fan::from_number(8).unwrap();
        let power = Ask::Fan {
            fan: 8,
            key: "power".into(),
            value: 500,
        };
        ask(&mut f, power);
        assert_eq!(fan8_power(&f.port), 500);

        let before = fans::curve_of(&f.port.settings, fan);
        let point = Ask::CurvePoint {
            fan: 8,
            point: 0,
            temperature: 99_999,
            power: 99_999,
        };
        let asked = ask(&mut f, point);
        let after = fans::curve_of(&f.port.settings, fan);
        let at = asked.point.unwrap();
        assert_eq!(after[at], (curve::HIGHEST, 10_000));
        assert!(after.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        assert_eq!(after.len(), before.len());
    }

    #[test]
    fn the_web_page_is_refused_what_is_not_on_its_pages_and_nothing_reaches_the_device() {
        let mut f = fixture();
        for asking in [
            web_set("alarm.signal-output", 1, true),
            web_set("alarm.sensor1.limit", 100, true),
            web_set("fan8.power", 500, true),
            web_set("profile", 2, true),
            Ask::CurvePoint {
                fan: 8,
                point: 16,
                temperature: 3000,
                power: 5000,
            },
            Ask::PutBack,
        ] {
            let asked = ask(&mut f, asking.clone());
            assert!(
                matches!(asked.outcome.reply.as_slice(), [Event::Failed { .. }]),
                "{asking:?} was not refused"
            );
        }
        assert!(f.port.log.is_empty(), "{:?}", f.port.log);
        f.session
            .tick(Some(&mut f.port), f.start + SAVE_DELAY * 2)
            .unwrap();
        assert!(
            f.port.log.is_empty(),
            "a refused ask must not lead to a save"
        );
    }

    #[test]
    fn a_web_change_that_would_raise_an_alarm_at_once_waits_for_the_answer() {
        let mut f = fixture();
        let sensor = TemperatureSensor::from_number(2).unwrap();
        let offset = Setting::TemperatureOffset(sensor);
        handle(&mut f, set("alarm.signal-output", 1));
        handle(&mut f, set("alarm.sensor2.limit", 3500));
        handle(&mut f, set("alarm.sensor2", 1));
        let mut report = status_report();
        report[0x3F..0x41].copy_from_slice(&3000_i16.to_be_bytes());
        sample_report(&mut f, 1, &report);
        let writes = f.port.log.len();

        ask(&mut f, web_set("sensor2.offset", 1000, false));
        assert_eq!(f.port.log.len(), writes, "{:?}", f.port.log);
        assert_eq!(f.port.settings.get(offset), 0);

        ask(&mut f, web_set("sensor2.offset", 1000, true));
        assert_eq!(f.port.settings.get(offset), 1000);
    }

    #[test]
    fn a_web_profile_switch_that_would_act_on_the_signal_output_waits_for_the_answer() {
        let mut f = fixture();
        let active = f.port.settings.get(Setting::ActiveProfile);
        let other: u8 = if active == 2 { 3 } else { 2 };
        handle(&mut f, set("alarm.signal-output", 1));
        handle(&mut f, set("alarm.sensor2", 1));
        handle(&mut f, Request::SaveProfile { profile: other });
        handle(&mut f, set("alarm.sensor2", 0));
        let mut report = status_report();
        report[0x3F..0x41].copy_from_slice(&0x7FFFu16.to_be_bytes());
        sample_report(&mut f, 1, &report);
        let writes = f.port.log.len();

        let switch = |alarm_now| Ask::SwitchProfile {
            profile: other,
            alarm_now,
        };
        ask(&mut f, switch(false));
        assert_eq!(f.port.log.len(), writes, "{:?}", f.port.log);
        assert_eq!(f.port.settings.get(Setting::ActiveProfile), active);

        ask(&mut f, switch(true));
        assert_eq!(
            f.port.settings.get(Setting::ActiveProfile),
            i32::from(other)
        );
    }
}
