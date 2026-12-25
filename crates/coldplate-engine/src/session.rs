use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::{fs, io};

pub use coldplate_device::octo::Error as DeviceError;
use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::play::is_id;
use coldplate_ipc::values::{self, STATE_PREFIX, Source};
use coldplate_ipc::{
    AccountKind, Action, Deed, DeviceInfo, Event, ExportSet, GlobalProfileStatus, GlobalProfiles,
    HostSensorInfo, Hotkey, InputValue, LOG_INTERVAL, LOG_KEEP, LogSet, PageValues, Power,
    ProblemKind, PumpFloor, Sample, SeenDevice, ServiceSettings, Unit, VirtualSensor, hex, taking,
};
use coldplate_proto::octo::{
    FIRST_STRIP_CHANNEL, Fan, LedController, NameSlot, Names, OVERRIDE_CHANNELS, Override, Setting,
    Settings, SoftwareSensor, SoftwareSensorValue, Status, Temperature,
};
use coldplate_proto::versions::NotRunning;

use self::connection::OctoChecks;
use crate::config::Config;
use crate::desktop::Stop;
use crate::effects::{Doer, Errand, Failure, Note, Shown};
use crate::events::{Category, EventLog};
use crate::guard;
use crate::logread::{LogReads, Read};
use crate::play::Runtime;
use crate::profiles::{PROFILE_COUNT, ProfileStore};
use crate::state::State;

mod actions;
mod alarms;
mod apply;
mod asks;
mod assistant;
mod connection;
mod exports;
mod feeds;
mod logs;
mod loops;
mod overrides;
mod profiles;
mod recovery;
mod remote;
mod requests;
mod sampling;
mod saves;
mod scales;
mod scheduling;
mod screen;
mod selection;
mod sound;
mod undo;
mod writes;

pub use asks::{Ask, Asked};

pub const EXPORT_THREAD: &str = "coldplate-export";
pub const LOG_READ_THREAD: &str = "coldplate-log-read";
const MOST_VALUES: usize = 256;
const MOST_OF_A_KIND: usize = 64;
const MOST_NAME_LEN: usize = 60;
const MOST_CONTROLS: usize = 16;
const MOST_DEEDS: usize = 16;
const SHUTDOWN_GUARD: u64 = 600;
const SHUTDOWN_STREAK: u32 = 3;
pub(crate) const SLEEP_GAP: u64 = 5;
const WRITTEN_KEPT: usize = 64;
const SOFTWARE_SOURCE_FIRST: i32 = 5;

pub trait Port {
    fn opened_at(&self) -> Option<(u32, u32)> {
        None
    }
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
    fn read_status(&mut self, timeout: Duration) -> Result<Option<Status>, DeviceError>;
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
    save_at: Option<saves::Due>,
    save_marker: saves::Marker,
    save_held: bool,
    observed_at: Option<(u32, u32)>,
    held_by_change: Option<[u8; 32]>,
    recovered_reports: bool,
    kept: PathBuf,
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
        "The OCTO or its settings may have changed. Wait for the current settings and names, then check the device and try again.",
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
    aquaero_packets: Vec<(String, coldplate_proto::aquaero::SoftwareValues)>,
    quadro_packets: Vec<(
        coldplate_ipc::quadro::Target,
        coldplate_proto::quadro::SoftwareValues,
    )>,
    device: Option<Device>,
    octo_changed: Option<Instant>,
    octo_connection: u64,
    octo_choice: coldplate_ipc::OctoChoice,
    octo_retry: Option<Instant>,
    reset_shown: Option<coldplate_ipc::OverrideReset>,
    overrides_unseen: Option<[Override; OVERRIDE_CHANNELS]>,
    aquaero_unsaved: bool,
    octo_clients: HashMap<u64, OctoBinding>,
    device_problem: Option<(String, ProblemKind)>,
    problems_noted: HashSet<(PathBuf, std::mem::Discriminant<ProblemKind>)>,
    listening: OctoChecks,
    overrides_held_noted: bool,
    sent_software: [bool; SoftwareSensor::COUNT],
    looped: BTreeSet<String>,
    not_taken: [u8; SoftwareSensor::COUNT],
    not_taken_noted: bool,
    old_scale_uses_noted: HashSet<(String, String)>,
    page_values: BTreeMap<u64, Vec<PageValues>>,
    unlisted_old: Vec<String>,
    history: VecDeque<Sample>,
    scales: scales::Scales,
    profile_answers: HashMap<String, profiles::ProfileAnswer>,
    parked_saves: HashMap<String, saves::Owed>,
    held_saves: HashSet<String>,
    parked_changes: HashMap<String, saves::HeldChange>,
    unchecked_starts: HashMap<String, crate::state::DeviceSeen>,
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
    resumed: bool,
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
    web: asks::WebState,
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
                .aquaero_feeds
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
    let quadros = config.quadro_feeds.iter().map(|set| {
        (
            crate::readings::Source::quadro(&set.target.serial).name,
            &set.slots,
        )
    });
    let aquaeros = config.aquaero_feeds.iter().map(|set| {
        let source = crate::readings::Source::aquaero_usb(&set.serial, "aquaero");
        (source.name, &set.slots)
    });
    for (name, slots) in quadros.chain(aquaeros) {
        for slot in slots.iter().filter(|s| used(&s.source)) {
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

fn in_quotes(text: &str) -> String {
    format!("{text:?}")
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
        let start = Self::starting_point(&config, &state);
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
            aquaero_packets: Vec::new(),
            runtime: start.runtime,
            virtual_last: Self::starting_sensors(
                &config.play.sensors,
                &state,
                config.service.running().virtual_sensors,
            ),
            reading: (None, Vec::new()),
            hardware,
            device_problem: None,
            problems_noted: HashSet::new(),
            listening: OctoChecks::default(),
            overrides_held_noted: false,
            sent_software: [false; SoftwareSensor::COUNT],
            looped: BTreeSet::new(),
            not_taken: [0; SoftwareSensor::COUNT],
            not_taken_noted: false,
            old_scale_uses_noted: HashSet::new(),
            page_values: BTreeMap::new(),
            unlisted_old: Vec::new(),
            octo_choice: selection::initial(&config, &state),
            octo_retry: None,
            reset_shown: None,
            overrides_unseen: None,
            aquaero_unsaved: false,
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
            profile_answers: HashMap::new(),
            parked_saves: HashMap::new(),
            held_saves: HashSet::new(),
            parked_changes: HashMap::new(),
            unchecked_starts: HashMap::new(),
            logs: logs::Logs::default(),
            prune_at: 0,
            automatic: exports::Automatic::default(),
            input_values: start.input_values,
            active_profile: start.active_profile,
            pending_profiles: HashSet::new(),
            start_profile: start.start_profile,
            resumed: start.resumed,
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
            web: asks::WebState::default(),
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
            self.let_go_at_stop(port);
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

    pub(crate) fn profiles_folder(&self) -> &std::path::Path {
        &self.folders.profiles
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
        if self.resumed {
            0
        } else {
            self.config.service.start_delay
        }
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

    pub fn replace_hardware(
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
                Failure::Command { command, .. } if shut_in => {
                    // i18n: a line of the event log; {0} is a command line
                    trf(
                        "The command {0} ended with an error. This Flatpak may not run commands outside its \
                         sandbox, only programs inside it.",
                        &[&in_quotes(&command)],
                    )
                }
                Failure::Command { action, command } => {
                    // i18n: a line of the event log; {0} is the name of an output action, {1} a command line
                    trf(
                        "Output action {0}: the command {1} ended with an error.",
                        &[&in_quotes(&action), &in_quotes(&command)],
                    )
                }
                Failure::Sound(sound) => {
                    // i18n: a line of the event log; {0} is the name of a sound, the others are names of programs
                    trf(
                        "The sound {0} could not be played. Coldplate plays sounds with pw-play, paplay \
                         or aplay.",
                        &[&in_quotes(&sound)],
                    )
                }
                Failure::Notification { title, .. } => {
                    // i18n: a line of the event log; {0} is the title of a notification
                    trf(
                        "The notification {0} could not be shown. No notification service answered.",
                        &[&in_quotes(&title)],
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
        if let Some(problem) = exports::shared_file(&exports, &self.config.exports) {
            return Outcome::failed(problem);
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

    pub fn feeds_software_sensors(&self) -> bool {
        self.config.software_sensors.iter().any(Option::is_some)
            || self.device.as_ref().is_some_and(|device| {
                self.state
                    .stored
                    .held_sensors
                    .contains_key(&device.info.serial)
            })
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
        Event::PumpMarks {
            marks: self.pump_mark_list(),
        }
    }

    fn pump_mark_list(&self) -> Vec<Option<bool>> {
        let marks = self
            .device
            .as_ref()
            .and_then(|device| self.config.pump_marks.get(&device.info.serial));
        (1..=Fan::COUNT as u8)
            .map(|fan| marks.and_then(|marks| marks.get(&fan).copied()))
            .collect()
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
        let marks = changed.pump_marks.entry(serial.clone()).or_default();
        for &fan in &named {
            marks.insert(fan, true);
        }
        match self.commit(changed) {
            Ok(_) => vec![self.pump_marks_event()],
            Err(message) => {
                let outputs = named
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                let suffix = serial
                    .get(serial.len().saturating_sub(3)..)
                    .unwrap_or_default();
                // i18n: a warning and event log entry. {0} is the last three digits of the OCTO serial number. {1} lists the affected output numbers
                let text = trn(
                    "Coldplate could not save the pump mark for output {1} on OCTO …{0}. Protection still depends on the output name.",
                    "Coldplate could not save the pump marks for outputs {1} on OCTO …{0}. Protection still depends on the output names.",
                    named.len(),
                    &[&suffix, &outputs],
                );
                let category = coldplate_ipc::Category::Warning;
                self.events
                    .note_as(category.name(), &format!("{text} {message}"));
                self.doer.notify(&Note {
                    source: "pump-marks",
                    title: &tr("Check pump protection"),
                    text: &text,
                    category,
                    marked: false,
                    shown: Shown::Stays,
                });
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
            aquaeros: self.config.aquaero_feeds.clone(),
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

    pub(crate) fn octo_changed_since(&self, queued: Instant) -> bool {
        self.listening.status_pending
            || self.listening.reports.is_some()
            || self
                .listening
                .checked_at
                .is_some_and(|checked| queued <= checked)
            || self.octo_changed.is_some_and(|changed| queued <= changed)
    }

    fn other_octo() -> String {
        tr(
            "The OCTO connection changed. Reconnect to the service and check the device before retrying.",
        )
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
                self.flush_save(port, true)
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

#[cfg(test)]
mod tests;
