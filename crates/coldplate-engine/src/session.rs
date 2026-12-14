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
mod tests;
