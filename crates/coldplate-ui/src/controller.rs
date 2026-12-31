mod alarms;
mod aquaero;
mod aquaero4;
mod aquastream_xt;
mod audio;
mod backup;
mod channel_history;
mod curve_drag;
mod d5next;
mod data;
mod design;
mod forms;
mod glyphs;
#[rustfmt::skip]
mod fan_controls;
mod fan_undo;
mod farbwerk;
mod highflow;
mod home_assistant;
mod keys;
mod language;
mod leakshield;
mod name_copies;
mod octo_memory;
mod overrides;
mod pages;
mod play;
mod props;
mod pump;
mod quadro;
mod rgbpx;
mod settings;
mod sources;
mod star;
mod times;
mod web;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;

use coldplate_engine::events::{Category, EventLog};
use coldplate_engine::{curve, fans, guard};
use coldplate_ipc::folders::Folders;
use coldplate_ipc::i18n::{tr, tr_later, tr_static, trc, trf, trn};
use coldplate_ipc::octo::EditReview;
use coldplate_ipc::values::{self, NO_VALUE, ValueInfo};
use coldplate_ipc::{
    AlarmRecovery, ChangedNotice, DeviceInfo, Event, FanOverride, HostSensorInfo, ProblemKind,
    Request, SensorScaling, SettingChange, SpeedScale, SpeedScaleAction, Unit, hex, is_pump,
};
use coldplate_proto::octo::{
    Coolant, CurvePoint, Effect, Fan, FanMode, FanStatus, FlowSensorChoice, FlowSensorType,
    LedController, MAX_NAME_LEN, NameError, NameSlot, Names, Setting, Settings, SoftwareSensor,
    Status, TemperatureSensor,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use self::props::sync_props;
pub use self::settings::{Design, DesktopPage, login_choices, login_folder, own_login_files};

use crate::chart;
use crate::client::{Backend, Incoming};
use crate::{
    App, AppWindow, AxisTick, ChartData, Data, FanConfig, FanLive, FollowChoice, Octo, Pages, Play,
    PlotPoint, ProfileInfo, SensorInfo, SourceChoice, Sources,
};

const HISTORY_LEN: usize = 900;
const LONGEST_HISTORY: usize = 3600;
pub const VISIBLE_SAMPLES: usize = 600;
const SOURCE_NONE: i32 = 0xFFFF;
const CURVE_TOP: f32 = 105.0;
const CURRENT_TOP: f32 = 2000.0;

struct Moment {
    time: u64,
    status: Option<Status>,
    host: Vec<Option<i64>>,
    fine: std::collections::BTreeMap<String, i64>,
}

pub fn host_folder(key: &str, fallback: &str) -> Option<PathBuf> {
    if std::env::var_os("FLATPAK_ID").is_some() {
        return Some(PathBuf::from(std::env::var_os("HOME")?).join(fallback));
    }
    coldplate_ipc::folders::base(key, fallback)
}

pub fn config_folder() -> Option<PathBuf> {
    Some(Folders::current()?.settings)
}

#[derive(Debug, Clone, Default)]
pub struct Installation {
    pub renderer: String,
    pub config: String,
    pub data: String,
    pub events: Option<PathBuf>,
    pub exports: Option<PathBuf>,
    pub login: Option<PathBuf>,
    pub screenshots: Option<PathBuf>,
}

enum Awaiting {
    Quadro(u32),
    QuadroNames(u32),
    QuadroFeeds(String),
    AquaeroSettings(u32),
    D5Settings(u32),
    D5Names(u32),
    Aquaero4Names(u32),
    XtSettings(u32),
    Farbwerk(u32),
    HighFlow(u32),
    Volume(u32),
    OctoQuestion,
    PutBack(String, ChangedNotice),
    GlobalProfile(bool),
    OctoBinding(u64),
    OctoChoice,
    OctoRemoval(String),
    Description,
    Import,
    NameCopy,
    PageRename,
    Settings,
    Override(usize),
    Linked,
    Name,
    Play,
    Query(u32),
    AccountTest(coldplate_ipc::AccountKind, String),
    HomeAssistant,
    Pairing,
    Lighting,
    Exports,
    LogExport(PathBuf),
    Input(String, f64),
    Other,
}

#[derive(Clone, Copy)]
enum Drag {
    Point(usize),
    Start,
}

struct Models {
    fans: Rc<VecModel<FanConfig>>,
    fans_live: Rc<VecModel<FanLive>>,
    follow: Rc<VecModel<FollowChoice>>,
    history_ticks: Rc<VecModel<AxisTick>>,
    fan_history_ticks: Rc<VecModel<AxisTick>>,
    curve_points: Rc<VecModel<PlotPoint>>,
    curve_x_ticks: Rc<VecModel<AxisTick>>,
    curve_temperatures: Rc<VecModel<i32>>,
    curve_powers: Rc<VecModel<i32>>,
    sources: Rc<VecModel<SourceChoice>>,
    sensors: Rc<VecModel<SensorInfo>>,
    other_readings: Rc<VecModel<crate::DeviceReading>>,
    other_fans: Rc<VecModel<crate::FanReadings>>,
    quadro_sources: Rc<VecModel<SourceChoice>>,
    aquaero_aux: Rc<VecModel<crate::DeviceReading>>,
    profiles: Rc<VecModel<ProfileInfo>>,
    alarm_states: Rc<VecModel<i32>>,
}

fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

struct RestartNote {
    groups: Vec<(SharedString, SharedString)>,
    page: Option<(SharedString, SharedString, crate::DeviceView)>,
    overview: Option<i32>,
}

pub struct Controller {
    window: slint::Weak<AppWindow>,
    backend: Option<Box<dyn Backend>>,

    device: Option<DeviceInfo>,
    octo_connection: Option<u64>,
    got_device_event: bool,
    settings_arrived: bool,
    octo_view: u64,
    confirmed: Option<Settings>,
    shown: Option<Settings>,
    names_confirmed: Option<Names>,
    names: Option<Names>,
    host_sensors: Vec<HostSensorInfo>,
    host_sources: Vec<Option<String>>,
    host_scaling: Vec<SensorScaling>,
    host_units: Vec<Option<Unit>>,
    description: String,
    flow_small_fittings: bool,
    flow_other: bool,
    flow_reading: Option<u16>,
    profiles_saved: Vec<Option<u64>>,
    profile_names: Vec<String>,
    profile_matches: bool,
    replaced: Option<coldplate_ipc::ReplacedSettings>,
    pump_marks: Vec<Option<bool>>,
    sound_sources: Vec<coldplate_ipc::SoundSource>,
    sound_extra: Vec<[coldplate_ipc::SoundSource; 3]>,
    can_set_inputs: bool,
    changed_notice: Option<ChangedNotice>,
    alarm_recovery: Option<AlarmRecovery>,
    state_recovery: Option<coldplate_ipc::state::Recovery>,
    name_copies: Option<name_copies::Copies>,
    import_offer: Option<coldplate_proto::octo::Backup>,
    undoes_switch: Option<coldplate_proto::octo::Settings>,
    import_review: Option<backup::ImportReview>,
    can_import: bool,
    protocol: u32,
    can_share_screen: bool,
    screen_areas: Vec<coldplate_ipc::ScreenArea>,
    sharing_screen: bool,
    screen_problem: Option<String>,
    can_send_sound: bool,
    alarm_wait: Option<alarms::AlarmWait>,
    asked_again: Option<std::time::Instant>,
    asked_profile: Option<i32>,
    fan_undo: Option<coldplate_engine::fan_undo::FanUndo>,
    history: VecDeque<Moment>,
    accepted: coldplate_engine::inputs::Accepted,

    awaiting: VecDeque<Awaiting>,
    pending: Vec<SettingChange>,
    pending_from: Option<Settings>,
    settings_in_flight: usize,
    ended_scales: Vec<String>,
    names_in_flight: usize,

    history_plot: (f32, f32),
    history_drawn_for: Option<(Fan, i32)>,
    speed_scales: BTreeMap<String, SpeedScale>,
    curve_plot: (f32, f32),
    drag: Option<Drag>,
    dragged: Option<(i32, i32)>,
    held_axis: Option<(f32, f32)>,
    models: Models,

    catalogue: Vec<ValueInfo>,
    gone: HashMap<String, ValueInfo>,
    unlisted: Vec<ValueInfo>,
    conversions: HashMap<String, (f64, f64)>,
    events_folder: Option<PathBuf>,
    exports_folder: Option<PathBuf>,
    event_log_shown: Option<Category>,
    login_folder: Option<PathBuf>,
    login_portal: Option<Box<dyn Fn(bool)>>,
    demo_telemetry: Option<bool>,
    config_folder: Option<PathBuf>,
    data_folder: Option<PathBuf>,
    screenshot_folder: Option<PathBuf>,
    notice_timer: slint::Timer,
    capturing: Option<crate::shortcuts::Action>,
    text_scale: f32,
    zoom_once: Option<u32>,
    overrides: Vec<FanOverride>,
    confirmed_overrides: Vec<FanOverride>,
    trim: f64,
    linking_override: bool,
    override_links: [bool; 3],
    override_pick: Option<usize>,
    override_draft: Option<(usize, FanOverride)>,
    override_settings: Rc<VecModel<crate::PropRow>>,
    rgbpx: rgbpx::Rgbpx,
    desktop: Option<Box<dyn Fn(Option<String>)>>,
    seen: Vec<coldplate_ipc::SeenDevice>,
    other_page_waits: Option<(crate::Page, usize, crate::DeviceView)>,
    restart_note: Option<RestartNote>,
    leak: Option<leakshield::Draft>,
    quadro: quadro::Read,
    channel_plot: (f32, f32),
    aquaero: aquaero::State,
    d5: d5next::State,
    aquaero4: aquaero4::State,
    xt: aquastream_xt::State,
    farbwerk: farbwerk::State,
    highflow: highflow::State,
    device_problem: Option<(String, ProblemKind)>,
    octo_memory: octo_memory::OctoMemory,
    changes_desktop: bool,
    tray_missing: bool,
    language: language::LanguageState,
    audio: audio::AudioModels,
    design: design::DesignState,
    data: data::DataState,
    sources: sources::SourcePanel,
    pages: pages::PagesState,
    play: play::PlayState,
    opened_at: std::time::Instant,
    star_showing: bool,
}

macro_rules! connect {
    ($controller:expr, $target:expr, $method:ident, |$this:ident $(, $argument:ident)*| $body:expr) => {{
        let weak = Rc::downgrade($controller);
        $target.$method(move |$($argument),*| {
            if let Some(strong) = weak.upgrade()
                && let Ok(mut $this) = strong.try_borrow_mut()
            {
                $body
            } else {
                Default::default()
            }
        });
    }};
}

impl Controller {
    pub fn install(window: &AppWindow, folder: Option<PathBuf>) -> Rc<RefCell<Self>> {
        let chosen = language::stored_choice(folder.as_deref());
        language::speak(window, coldplate_ipc::i18n::language_for(&chosen));
        window
            .global::<crate::Numbers>()
            .on_brightness_byte(|percent| {
                coldplate_proto::octo::brightness_byte(f64::from(percent))
            });
        window.global::<crate::Numbers>().on_hex(|colour| {
            crate::pages::palette::Colour(colour.as_argb_encoded())
                .to_string()
                .into()
        });
        window.global::<crate::Numbers>().on_whole_hex(|text| {
            let digits = text.trim().trim_start_matches('#');
            if digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
                format!("#{}", digits.to_lowercase()).into()
            } else {
                SharedString::new()
            }
        });
        window.global::<crate::Numbers>().on_typed(
            |text, scale, decimals, minimum, maximum, refuse| {
                let typed = coldplate_engine::typed::typed_number(
                    &text, scale, decimals, minimum, maximum, refuse,
                );
                crate::TypedNumber {
                    taken: typed.is_some(),
                    raw: typed.unwrap_or_default(),
                }
            },
        );

        let numbers = window.global::<crate::Numbers>();
        numbers.on_curve_shape(|temperatures, powers, otherwise| {
            let curve: Vec<(i32, i32)> = temperatures.iter().zip(powers.iter()).collect();
            coldplate_ipc::curve::made_shape(&curve).unwrap_or(otherwise)
        });

        let models = Models {
            fans: Rc::default(),
            fans_live: Rc::default(),
            follow: Rc::default(),
            history_ticks: Rc::default(),
            fan_history_ticks: Rc::default(),
            curve_points: Rc::default(),
            curve_x_ticks: Rc::default(),
            curve_temperatures: Rc::default(),
            curve_powers: Rc::default(),
            sources: Rc::default(),
            sensors: Rc::default(),
            other_readings: Rc::default(),
            other_fans: Rc::default(),
            quadro_sources: Rc::default(),
            aquaero_aux: Rc::default(),
            profiles: Rc::default(),
            alarm_states: Rc::default(),
        };
        let octo = window.global::<Octo>();
        octo.set_fans(ModelRc::from(models.fans.clone()));
        octo.set_fans_live(ModelRc::from(models.fans_live.clone()));
        octo.set_follow_choices(ModelRc::from(models.follow.clone()));
        octo.set_fan_history_ticks(ModelRc::from(models.fan_history_ticks.clone()));
        octo.set_curve_points(ModelRc::from(models.curve_points.clone()));
        octo.set_curve_x_ticks(ModelRc::from(models.curve_x_ticks.clone()));
        octo.set_curve_temperatures(ModelRc::from(models.curve_temperatures.clone()));
        octo.set_curve_powers(ModelRc::from(models.curve_powers.clone()));
        octo.set_sources(ModelRc::from(models.sources.clone()));
        octo.set_sensors(ModelRc::from(models.sensors.clone()));
        window
            .global::<App>()
            .set_other_readings(ModelRc::from(models.other_readings.clone()));
        window
            .global::<App>()
            .set_other_fans(ModelRc::from(models.other_fans.clone()));
        window
            .global::<App>()
            .set_quadro_sources(ModelRc::from(models.quadro_sources.clone()));
        window
            .global::<App>()
            .set_channel_history_ticks(ModelRc::from(models.history_ticks.clone()));
        window
            .global::<App>()
            .set_aquaero_aux(ModelRc::from(models.aquaero_aux.clone()));
        octo.set_profiles(ModelRc::from(models.profiles.clone()));
        octo.set_alarm_states(ModelRc::from(models.alarm_states.clone()));
        let override_settings: Rc<VecModel<crate::PropRow>> = Rc::default();
        octo.set_override_settings(ModelRc::from(override_settings.clone()));

        let controller = Rc::new(RefCell::new(Self {
            window: window.as_weak(),
            backend: None,
            device: None,
            octo_connection: None,
            got_device_event: false,
            settings_arrived: false,
            octo_view: 0,
            confirmed: None,
            shown: None,
            names_confirmed: None,
            names: None,
            host_sensors: Vec::new(),
            host_sources: Vec::new(),
            host_scaling: Vec::new(),
            host_units: Vec::new(),
            description: String::new(),
            flow_small_fittings: false,
            flow_other: false,
            flow_reading: None,
            profiles_saved: Vec::new(),
            profile_names: Vec::new(),
            profile_matches: true,
            replaced: None,
            pump_marks: Vec::new(),
            sound_sources: Vec::new(),
            sound_extra: Vec::new(),
            can_set_inputs: false,
            changed_notice: None,
            alarm_recovery: None,
            state_recovery: None,
            name_copies: None,
            import_offer: None,
            undoes_switch: None,
            import_review: None,
            can_import: false,
            protocol: 0,
            can_share_screen: false,
            screen_areas: Vec::new(),
            sharing_screen: false,
            screen_problem: None,
            can_send_sound: false,
            alarm_wait: None,
            asked_again: None,
            asked_profile: None,
            fan_undo: None,
            history: VecDeque::new(),
            accepted: Default::default(),
            awaiting: VecDeque::new(),
            pending: Vec::new(),
            pending_from: None,
            settings_in_flight: 0,
            ended_scales: Vec::new(),
            names_in_flight: 0,
            history_plot: (0.0, 0.0),
            history_drawn_for: None,
            speed_scales: BTreeMap::new(),
            curve_plot: (0.0, 0.0),
            drag: None,
            dragged: None,
            held_axis: None,
            models,
            catalogue: Vec::new(),
            gone: HashMap::new(),
            unlisted: Vec::new(),
            conversions: HashMap::new(),
            events_folder: None,
            exports_folder: None,
            event_log_shown: None,
            login_folder: None,
            login_portal: None,
            demo_telemetry: window.global::<App>().get_demo().then_some(false),
            config_folder: None,
            data_folder: None,
            screenshot_folder: None,
            notice_timer: slint::Timer::default(),
            capturing: None,
            text_scale: 1.0,
            zoom_once: None,
            overrides: Vec::new(),
            confirmed_overrides: Vec::new(),
            trim: 0.0,
            linking_override: false,
            override_links: [false, true, false],
            override_pick: None,
            override_draft: None,
            override_settings,
            rgbpx: rgbpx::Rgbpx::default(),
            tray_missing: false,
            desktop: None,
            seen: Vec::new(),
            other_page_waits: None,
            restart_note: None,
            leak: None,
            quadro: quadro::Read::default(),
            channel_plot: (0.0, 0.0),
            aquaero: aquaero::State::default(),
            d5: d5next::State::default(),
            aquaero4: aquaero4::State::default(),
            xt: aquastream_xt::State::default(),
            farbwerk: farbwerk::State::default(),
            highflow: highflow::State::default(),
            device_problem: None,
            octo_memory: octo_memory::OctoMemory::install(&octo),
            changes_desktop: false,
            language: language::LanguageState::default(),
            audio: audio::AudioModels::install(&window.global::<Play>()),
            design: design::DesignState::default(),
            data: data::DataState::install(&window.global::<Data>(), folder.clone()),
            sources: sources::SourcePanel::install(window),
            pages: pages::PagesState::install(
                &window.global::<Pages>(),
                folder.as_ref().map(|folder| folder.join("pages.json")),
                window.get_desktop_mode(),
            ),
            play: play::PlayState::install(&window.global::<Play>(), folder),
            opened_at: std::time::Instant::now(),
            star_showing: false,
        }));

        controller.borrow().rgbpx.attach(&octo);
        octo.on_effect_description(|index| {
            Effect::ALL
                .get(index as usize)
                .map_or_else(SharedString::default, |effect| {
                    rgbpx::effect_description(*effect).into()
                })
        });
        let preview = Rc::downgrade(&controller);
        octo.on_effect_preview(move |led, index| {
            let record = LedController::new(led as usize)
                .and_then(|led| preview.upgrade()?.try_borrow().ok()?.rgbpx_record(led));
            record.zip(Effect::ALL.get(index as usize)).map_or_else(
                ModelRc::default,
                |(record, effect)| {
                    ModelRc::new(VecModel::from(rgbpx::preview::colours(*effect, &record)))
                },
            )
        });
        let editor = Rc::downgrade(&controller);
        octo.on_led_name_error(move |led, name| {
            let names = editor
                .upgrade()
                .and_then(|c| c.try_borrow().ok()?.names.clone());
            let (Some(mut names), Some(led)) = (names, LedController::new(led as usize)) else {
                return tr("No OCTO is connected.").into();
            };
            match names.set(NameSlot::LedController(led), name.trim()) {
                Ok(()) => SharedString::default(),
                Err(error) => name_error(error).into(),
            }
        });
        let c = &controller;
        connect!(c, octo, on_set, |this, name, value| this
            .set_by_name(&name, value));
        connect!(c, octo, on_select_led, |this, controller| this
            .select_led(controller));
        connect!(c, octo, on_add_led, |this, strip| this.add_led(strip));
        connect!(c, octo, on_remove_led, |this, controller| this
            .remove_led(controller));
        connect!(c, octo, on_duplicate_led, |this, controller| this
            .duplicate_led(controller));
        connect!(c, octo, on_move_led, |this, controller, first| this
            .move_led(controller, first));
        connect!(c, octo, on_resize_led, |this, controller, first, count| {
            this.resize_led(controller, first, count)
        });
        connect!(c, octo, on_set_led_setting, |this, key, value| this
            .set_led_setting(&key, &value));
        connect!(c, octo, on_open_strip_override, |this, strip| this
            .open_strip_override(strip));
        connect!(
            c,
            octo,
            on_set_strip_override_setting,
            |this, key, value| this.set_strip_override_setting(&key, &value)
        );
        connect!(c, octo, on_set_fan, |this, fan, key, value| this
            .set_by_name(&format!("fan{}.{key}", fan + 1), value));
        connect!(c, octo, on_set_power_range, |this, fan, low, high| this
            .set_power_range(fan, low, high));
        connect!(c, octo, on_set_name, |this, slot, name| this
            .set_name(&slot, &name));
        connect!(c, octo, on_set_controller_speed, |this, fan, speed| this
            .set_controller_speed(fan, speed));
        connect!(c, octo, on_set_host_source, |this, sensor, id| this
            .choose_host_source(sensor, &id));
        connect!(c, octo, on_remove_host_source, |this, sensor| this
            .set_host_source(sensor, ""));
        connect!(
            c,
            octo,
            on_set_software_scale,
            |this, sensor, scale, offset| this.set_software_scale(sensor, scale, offset)
        );
        connect!(
            c,
            octo,
            on_set_flow_sensor,
            |this, sensor, coolant, fittings| this.set_flow_sensor(sensor, coolant, fittings)
        );
        connect!(c, octo, on_set_device_description, |this, text| this.send(
            Request::SetDeviceDescription {
                description: text.to_string(),
            },
            Awaiting::Description,
        ));
        connect!(c, octo, on_remove_unplugged, |this| this.remove_unplugged());
        connect!(c, octo, on_device_description_typed, |this, text| this
            .list_description(&text));
        connect!(c, octo, on_device_description_left, |this| {
            let sent = |awaiting: &Awaiting| matches!(awaiting, Awaiting::Description);
            if !this.awaiting.iter().any(sent) {
                this.list_own_description();
            }
        });
        window
            .global::<crate::TextLimit>()
            .on_clip(|text, length| clip_text(&text, length).into());
        connect!(c, octo, on_switch_profile, |this, profile| this
            .profile_request(profile, true));
        connect!(c, octo, on_set_pump, |this, fan, on| this.set_pump(fan, on));
        connect!(c, octo, on_undo_fan, |this| this.undo_fan());
        connect!(c, octo, on_copy_fan_to_profiles, |this, fan| {
            if let Some(fan) = fan_at(fan) {
                this.copy_fan(fan.number() as u8, false);
            }
        });
        connect!(c, octo, on_recover_state, |this, retry| {
            if retry {
                this.send(Request::ReadState, Awaiting::Other);
            } else if let Some(recovery) = this.state_recovery.clone()
                && let Some(question) = recovery.question()
            {
                this.ask_about_alarms(alarms::AlarmWait::State(recovery), &question);
            }
        });
        connect!(c, octo, on_resolve_alarm, |this, switch_on| {
            if let Some(recovery) = this.alarm_recovery.clone() {
                let question = recovery.question(switch_on);
                this.ask_about_alarms(alarms::AlarmWait::Resolve(recovery, switch_on), &question);
            }
        });
        connect!(c, octo, on_put_profile_back, |this| this.put_profile_back());
        connect!(c, octo, on_undo_switch, |this| this.undo_switch());
        connect!(c, octo, on_keep_device_settings, |this| {
            if let (Some(device), Some(notice)) = (&this.device, &this.changed_notice) {
                let request =
                    coldplate_ipc::octo::keep_settings(this.protocol, &device.serial, notice);
                this.send(request, Awaiting::Other);
            }
        });
        connect!(c, octo, on_save_profile, |this, profile| this
            .profile_request(profile, false));
        connect!(c, octo, on_confirm_import, |this, risks_shown| this
            .confirm_import(risks_shown));
        connect!(c, octo, on_browse_names, |this, step| this
            .browse_names(step));
        connect!(c, octo, on_close_names, |this| this.close_names());
        connect!(c, octo, on_restore_names, |this| this.restore_octo_names());
        connect!(c, octo, on_retry_save, |this| this.retry_save());
        connect!(c, octo, on_confirm_alarm_change, |this| this
            .confirm_alarm_change());
        connect!(c, octo, on_cancel_alarm_change, |this| this
            .cancel_alarm_change());
        connect!(c, octo, on_open_octo, |this, serial| this
            .open_octo(&serial));
        connect!(c, octo, on_choose_octo, |this, serial| this
            .ask_octo_choice(&serial));
        connect!(c, octo, on_confirm_octo_choice, |this| this
            .confirm_octo_choice());
        connect!(c, octo, on_cancel_octo_choice, |this| this
            .cancel_octo_choice());
        connect!(c, octo, on_forget_alarm, |this, alarm| {
            if let Ok(alarm) = u32::try_from(alarm)
                && let Some(alarms) = 1u16.checked_shl(alarm)
            {
                this.forget_alarms(alarms, false);
            }
        });
        connect!(c, octo, on_cancel_import, |this| this.cancel_import());
        connect!(c, octo, on_rename_profile, |this, profile, name| {
            if let Ok(profile) = u8::try_from(profile) {
                this.send(
                    Request::RenameProfile {
                        profile,
                        name: name.to_string(),
                    },
                    Awaiting::Other,
                );
            }
        });
        connect!(c, octo, on_fan_selected, |this| {
            this.override_draft = None;
            this.let_go_of_curve();
            if let Some(window) = this.window.upgrade() {
                window.global::<Octo>().set_curve_selected(-1);
            }
            this.refresh_static();
            this.refresh_history();
        });
        connect!(c, octo, on_fan_history_resized, |this, width, height| {
            this.history_plot = (width, height);
            this.refresh_history();
        });
        connect!(c, octo, on_curve_resized, |this, width, height| {
            this.curve_plot = (width, height);
            this.refresh_curve();
        });
        connect!(c, octo, on_curve_pressed, |this, x, y| this
            .curve_pressed(x, y));
        connect!(c, octo, on_curve_chosen, |this| this.choose_held_point());
        connect!(c, octo, on_curve_dragged, |this, x, y| this
            .curve_dragged(x, y));
        connect!(c, octo, on_curve_released, |this| this.curve_released());
        connect!(c, octo, on_set_override_setting, |this, key, value| this
            .set_override_setting(&key, &value));
        connect!(c, octo, on_pick_override, |this, id| this
            .pick_override(&id));
        connect!(c, octo, on_stop_picking_override, |this| this
            .stop_picking_override());
        connect!(
            c,
            octo,
            on_make_curve,
            |this, from, to, low, high, shape| this.make_curve(from, to, low, high, shape)
        );
        connect!(c, octo, on_allow_access, |this| this.allow_access());
        let app = window.global::<App>();
        connect!(c, app, on_set_speed_scale, |this, key, automatic| {
            let action = if automatic {
                SpeedScaleAction::Automatic
            } else {
                SpeedScaleAction::Manual
            };
            this.set_speed_scale(&key, action);
        });
        connect!(c, app, on_reset_speed_scale, |this, key| this
            .set_speed_scale(&key, SpeedScaleAction::Reset));
        connect!(c, app, on_dismiss_problem, |this| this.problem(""));
        connect!(c, app, on_dismiss_tray_note, |this| this
            .tray_note_dismissed());
        connect!(c, app, on_stop_service, |this| this.stop_service());
        connect!(c, app, on_create_report, |this| this.create_report());
        connect!(c, app, on_ask_for_page, |this| this.ask_for_page());
        connect!(c, app, on_report_bug, |this| this.report_bug());
        connect!(c, app, on_open_project_page, |this| this
            .open_project_page());
        let collector = window.global::<crate::Collector>();
        connect!(c, collector, on_open_page, |this| this
            .open_page(crate::collector::page_address().to_owned()));
        crate::collector::connect(window);
        connect!(c, app, on_dismiss_star_ask, |this| this.star_ask_ended());
        connect!(c, app, on_start_service, |this, safe_mode| this
            .start_service(safe_mode));

        let data = window.global::<Data>();
        connect!(c, data, on_open_values, |this| this.open_values());
        connect!(c, data, on_search, |this, text| this.search(&text));
        connect!(c, data, on_toggle_folder, |this, path| this
            .toggle_folder(&path));
        connect!(c, data, on_select, |this, id| this.select_value(&id));
        connect!(c, data, on_chart_resized, |this, width, height| this
            .quick_chart_resized(width, height));
        connect!(c, data, on_add_log, |this| this.add_log());
        connect!(c, data, on_delete_log, |this, index| this.delete_log(index));
        connect!(c, data, on_clear_log, |this, index| this.clear_log(index));
        connect!(c, data, on_set_log_setting, |this, index, key, value| this
            .set_log_setting(index, &key, &value));
        connect!(c, data, on_remove_logged, |this, index, id| this
            .remove_logged(index, &id));
        let sources = window.global::<Sources>();
        connect!(c, sources, on_open, |this, kind| this
            .open_source_panel(&kind));
        connect!(c, sources, on_keep, |this| this.keep_sources());
        connect!(c, sources, on_close, |this| this.close_source_panel());
        connect!(c, sources, on_search, |this, text| this
            .search_sources(&text));
        connect!(c, sources, on_toggle_folder, |this, key| this
            .toggle_source_folder(&key));
        connect!(c, sources, on_mark, |this, index, range| this
            .mark_source(index, range));
        connect!(c, sources, on_mark_folder, |this, key, select| this
            .mark_folder(&key, select));
        connect!(c, data, on_zoom_to, |this, x0, y0, x1, y1| this
            .zoom_to(x0, y0, x1, y1));
        connect!(c, data, on_zoom_reset, |this| this.zoom_reset());
        connect!(c, data, on_zoom, |this, factor, at| this.zoom(factor, at));
        connect!(c, data, on_pan, |this, dx, dy| this.pan(dx, dy));
        connect!(c, data, on_pointer_at, |this, x| this.pointer_at(x));
        connect!(c, data, on_close_chart, |this| this.close_chart());
        connect!(c, data, on_source_chosen, |this, index| this
            .source_chosen(index));
        connect!(c, data, on_turn_calendar, |this, end, by| this
            .turn_calendar(&end, by));
        connect!(c, data, on_check_source, |this, index| this
            .check_source(index));
        connect!(c, data, on_chart_checked, |this, new| this
            .chart_checked(new));
        connect!(c, data, on_set_source_setting, |this, key, value| this
            .set_source_setting(&key, &value));
        connect!(c, data, on_answer, |this, yes| this.answer(yes));
        connect!(c, data, on_setup_tab_chosen, |this| this.refresh_lines());
        connect!(c, data, on_set_setup_setting, |this, key, value| this
            .set_setup_setting(&key, &value));
        connect!(c, data, on_line_selected, |this| this.line_selected());
        connect!(c, data, on_set_line_setting, |this, key, value| this
            .set_line_setting(&key, &value));
        connect!(c, data, on_toggle_line, |this, index| this
            .toggle_line(index));
        connect!(c, data, on_remove_line, |this, index| this
            .remove_line(index));
        connect!(c, data, on_log_resized, |this, width, height| this
            .log_chart_resized(width, height));
        connect!(c, data, on_refresh_log, |this| this.query_log());
        connect!(c, data, on_chart_clicked, |this, x, y| this
            .chart_clicked(x, y));
        connect!(c, data, on_set_mark_text, |this, index, text| this
            .set_mark_text(index, &text));
        connect!(c, data, on_save_chart, |this, name| this.save_chart(&name));
        connect!(c, data, on_load_chart, |this, index| this.load_chart(index));
        connect!(c, data, on_delete_chart, |this, index| this
            .delete_chart(index));
        connect!(c, data, on_add_export, |this| this.add_export());
        connect!(c, data, on_delete_export, |this, index| this
            .delete_export(index));
        connect!(c, data, on_set_export_setting, |this, index, key, value| {
            this.set_export_setting(index, &key, &value)
        });
        connect!(c, data, on_remove_exported, |this, index, id| this
            .remove_exported(index, &id));

        let pages = window.global::<Pages>();
        connect!(c, pages, on_show, |this, index| this.show_page(index));
        connect!(c, pages, on_add_page, |this| this.add_page());
        connect!(c, pages, on_delete_page, |this| this.delete_page());
        connect!(c, pages, on_rename_page, |this, name| this
            .rename_page(&name));
        connect!(c, pages, on_move_page, |this, index, by| this
            .move_page(index, by));
        connect!(c, pages, on_add_element, |this, kind, id| this
            .add_element(kind, &id));
        connect!(c, pages, on_select, |this, index, extend| this
            .select(index, extend));
        connect!(c, pages, on_move_selected, |this, dx, dy| this
            .move_selected(dx, dy));
        connect!(c, pages, on_resize_element, |this, index, w, h| this
            .resize_element(index, w, h));
        connect!(c, pages, on_delete_selected, |this| this.delete_selected());
        connect!(c, pages, on_duplicate_selected, |this| this
            .duplicate_selected());
        connect!(c, pages, on_raise_selected, |this| this
            .restack_selected(true));
        connect!(c, pages, on_lower_selected, |this| this
            .restack_selected(false));
        connect!(c, pages, on_set_property, |this, key, value| this
            .set_element_property(&key, &value));
        connect!(c, pages, on_bind_selected, |this, id| this
            .bind_selected(&id));
        connect!(c, pages, on_open_settings, |this| this.open_settings());
        connect!(c, pages, on_finish_settings, |this, keep| this
            .finish_settings(keep));
        connect!(c, pages, on_choose_font_family, |this, place| this
            .choose_font_family(place));
        connect!(c, pages, on_type_font_family, |this, text| this
            .type_font_family(&text));
        connect!(c, pages, on_choose_font_face, |this, place| this
            .choose_font_face(place));
        connect!(c, pages, on_choose_font_size, |this, place| this
            .choose_font_size(place));
        connect!(c, pages, on_type_font_size, |this, text| this
            .type_font_size(&text));
        connect!(c, pages, on_finish_font, |this, keep| this
            .finish_font(keep));
        connect!(c, pages, on_edit_code, |this, text| this.edit_code(&text));
        connect!(c, pages, on_undo_code, |this| this.undo_code());
        connect!(c, pages, on_redo_code, |this| this.redo_code());
        connect!(c, pages, on_clock_ticked, |this, seconds| this
            .refresh_clocks(seconds));
        connect!(c, pages, on_check_code, |this| this.check_code());
        connect!(c, pages, on_tidy_code, |this, at| this.tidy_code(at));
        connect!(c, pages, on_load_code_example, |this, index| this
            .load_code_example(index));
        connect!(c, pages, on_insert_code, |this, piece, from, to| this
            .insert_code(piece, from, to));
        connect!(c, pages, on_show_settings_tab, |this, tab| this
            .show_settings_tab(tab));
        connect!(c, pages, on_dismiss_notice, |this| this.dismiss_notice());
        connect!(c, pages, on_control_used, |this, index, hundredths| this
            .control_used(index, hundredths));
        connect!(c, pages, on_edit_finished, |this| this.edit_finished());
        pages::connect_editing(c, &pages);

        let play = window.global::<Play>();
        connect!(c, play, on_set_input_setting, |this, key, value| this
            .set_input_setting(&key, &value));
        connect!(c, play, on_set_input_now, |this, steps| this
            .set_input_now(steps));
        connect!(c, play, on_selection_changed, |this| this
            .play_selection_changed());
        connect!(c, play, on_add_item, |this, kind| this.add_item(kind));
        connect!(c, play, on_delete_item, |this, kind| this.delete_item(kind));
        connect!(c, play, on_dismiss_notice, |this| this
            .dismiss_play_notice());
        connect!(c, play, on_run_action, |this| this.run_action());
        connect!(c, play, on_add_control, |this, kind| this.add_control(kind));
        connect!(c, play, on_copy_item, |this, kind| this.copy_item(kind));
        connect!(c, play, on_switch_item, |this, kind, on| this
            .switch_item(kind, on));
        connect!(c, play, on_open_form, |this, id| this.open_form(id));
        connect!(c, play, on_keep_form, |this| this.keep_form());
        connect!(c, play, on_leave_form, |this| this.leave_form());
        connect!(c, play, on_form_source, |this, id| this.form_source(&id));
        connect!(c, play, on_list_programs, |this| this.list_programs());
        connect!(c, play, on_list_units, |this| this.list_units());
        connect!(c, play, on_duplicate_block, |this| this.duplicate_block());
        connect!(c, play, on_add_block, |this, kind| this.add_block(kind));
        connect!(c, play, on_select_block, |this, id| this.select_block(id));
        connect!(c, play, on_test_block, |this, id| this.test_block(id));
        connect!(c, play, on_move_block, |this, id, x, y| this
            .move_block(id, x, y));
        connect!(c, play, on_move_finished, |this| this.move_finished());
        connect!(c, play, on_delete_block, |this| this.delete_block());
        connect!(c, play, on_wire_dropped, |this, from, x, y| this
            .wire_dropped(from, x, y));
        connect!(c, play, on_wire, |this, from, id, port| this
            .wire(from, id, port));
        connect!(c, play, on_unwire, |this, id, port| this.unwire(id, port));
        connect!(c, play, on_set_port, |this, id, port, text| this
            .set_port(id, port, &text));
        connect!(c, play, on_set_block_setting, |this, key, value| this
            .set_block_setting(&key, &value));
        connect!(c, play, on_profile_selected, |this| this
            .refresh_profiles_page());
        connect!(c, play, on_switch_global, |this, profile| this
            .switch_global(profile));
        connect!(c, play, on_set_profile_setting, |this, key, value| this
            .set_profile_setting(&key, &value));
        connect!(c, play, on_set_rule_setting, |this, key, value| this
            .set_rule_setting(&key, &value));
        connect!(c, play, on_set_hotkey_setting, |this, key, value| this
            .set_hotkey_setting(&key, &value));
        connect!(c, play, on_list_deeds, |this, for_hotkey| this
            .list_deeds(for_hotkey));
        connect!(c, play, on_open_hotkey, |this, index| this
            .open_hotkey(index));
        connect!(c, play, on_set_hotkey_form, |this, key, value| this
            .set_hotkey_form(&key, &value));
        connect!(c, play, on_keep_hotkey, |this| this.keep_hotkey());
        connect!(c, play, on_leave_hotkey, |this| this.leave_hotkey());
        connect!(c, play, on_set_app_setting, |this, key, value| this
            .set_app_setting(&key, &value));
        connect!(c, app, on_move_device, |this, place, by| this
            .move_device(place, by));
        connect!(c, app, on_take_screenshot, |this| this.take_screenshot());
        connect!(c, app, on_other_device_shown, |this| {
            this.refresh_other_readings();
            this.leave_restart_page();
        });
        connect!(c, app, on_edit_channel, |this, index, name| this
            .edit_channel(index, name));
        connect!(c, app, on_read_setup, |this| this.read_quadro());
        connect!(c, app, on_channel_history_resized, |this, width, height| {
            this.channel_plot = (width, height);
            this.show_channel_history();
        });
        connect!(c, app, on_read_aquaero, |this| this.read_aquaero());
        connect!(c, app, on_review_aquaero, |this, output| this
            .review_aquaero(output));
        connect!(
            c,
            app,
            on_review_aquaero_assignment,
            |this, output, preset, shared| this.review_aquaero_assignment(output, preset, shared)
        );
        connect!(
            c,
            app,
            on_review_aquaero_controller,
            |this, number, value| this.review_aquaero_controller(number, &value)
        );
        connect!(
            c,
            app,
            on_review_aquaero_point,
            |this, curve, point, temperature, value| this.review_aquaero_point(
                curve,
                point,
                temperature,
                &value
            )
        );
        connect!(c, app, on_name_aquaero, |this, serial, key, name| this
            .name_aquaero(&serial, &key, &name));
        connect!(c, app, on_review_aquaero_start, |this, curve, value| this
            .review_aquaero_start(curve, &value));
        connect!(c, app, on_review_aquaero_source, |this, curve, source| this
            .review_aquaero_source(curve, source));
        connect!(
            c,
            app,
            on_review_aquaero_software,
            |this, sensor, fallback, timeout| this
                .review_aquaero_software(sensor, fallback, timeout)
        );
        connect!(c, app, on_apply_aquaero, |this, fan_only, slots_checked| {
            this.apply_aquaero(fan_only, slots_checked)
        });
        connect!(c, app, on_follow_aquaero, |this, serial| this
            .choose_aquaero(&serial));
        connect!(c, app, on_read_d5, |this| this.read_d5());
        connect!(c, app, on_read_xt, |this| this.read_xt());
        connect!(c, app, on_draft_xt_fan, |this, value| this
            .draft_xt_fan(value));
        connect!(c, app, on_review_xt_fan, |this, kind| this
            .review_xt_fan(kind));
        connect!(c, app, on_save_xt_fan, |this| this.save_xt_fan());
        connect!(c, app, on_edit_d5_page, |this, field, value| this
            .edit_d5_page(&field, &value));
        connect!(c, app, on_save_d5_page, |this| this.save_d5_control(None));
        connect!(c, app, on_save_d5_sensors, |this, confirmed| this
            .save_d5_control(Some(confirmed)));
        connect!(c, app, on_choose_d5_profile, |this, number| this
            .choose_d5_profile(number));
        connect!(c, app, on_switch_d5_profile, |this, pump, fan| this
            .switch_d5_profile(pump, fan));
        connect!(c, app, on_rename_d5_profile, |this, number, name| this
            .keep_d5_profile(number, Some(name.into())));
        connect!(c, app, on_store_d5_profile, |this, number| this
            .keep_d5_profile(number, None));
        connect!(c, app, on_edit_d5_fan, |this, field, value| this
            .edit_d5_fan(&field, value));
        connect!(c, app, on_save_d5_fan, |this, confirmed| this
            .save_d5_control(Some(confirmed)));
        connect!(c, app, on_edit_d5_pump, |this, field, value| this
            .edit_d5_pump(&field, value));
        connect!(c, app, on_save_d5_pump, |this, confirmed| this
            .save_d5_control(Some(confirmed)));
        connect!(c, app, on_edit_d5_light, |this, field, value| this
            .edit_d5_light(&field, &value));
        connect!(c, app, on_save_d5_light, |this| this.save_d5_control(None));
        connect!(c, app, on_edit_d5_name, |this, index, name| this
            .edit_d5_name(index, name));
        connect!(c, app, on_try_d5_name, |this, i, n| this.try_d5_name(i, &n));
        connect!(c, app, on_change_d5_names, |this, action| this
            .change_d5_names(&action));
        connect!(c, app, on_edit_aquaero4_name, |this, sensor, name| this
            .edit_aquaero4_name(sensor, name));
        connect!(c, app, on_change_aquaero4_names, |this, action| this
            .change_aquaero4_names(&action));
        connect!(c, app, on_close_d5_backup, |this| this.close_d5_backup());
        connect!(c, app, on_preview_d5_page, |this, view| this
            .preview_d5_page(view));
        connect!(c, app, on_read_farbwerk, |this| this.read_farbwerk());
        connect!(c, app, on_edit_farbwerk, |this, key, value| this
            .edit_farbwerk(&key, &value));
        connect!(c, app, on_place_farbwerk, |this, start, strip, first| this
            .place_farbwerk(start, strip, first));
        connect!(c, app, on_copy_farbwerk_effect, |this, session, index| this
            .copy_farbwerk_effect(session, index));
        connect!(c, app, on_duplicate_farbwerk, |this, session, led| this
            .change_farbwerk_slot(session, led, false));
        connect!(c, app, on_remove_farbwerk, |this, session, led| this
            .change_farbwerk_slot(session, led, true));
        connect!(c, app, on_restore_farbwerk, |this, previous| this
            .restore_farbwerk(previous));
        connect!(c, app, on_apply_farbwerk, |this| this.apply_farbwerk());
        connect!(c, app, on_preview_farbwerk_page, |this, view| this
            .preview_farbwerk_page(view));
        connect!(c, app, on_close_farbwerk_backup, |this| this
            .close_farbwerk_backup());
        connect!(c, app, on_read_flow, |this| this.read_flow());
        connect!(c, app, on_read_volume, |this| this.read_volume());
        connect!(c, app, on_review_volume, |this, review| this
            .review_volume(review));
        connect!(c, app, on_reset_volume, |this, read| this
            .reset_volume(read));
        connect!(c, app, on_preview_flow_page, |this, view| this
            .preview_flow_page(view));
        connect!(c, app, on_close_flow_backup, |this| this
            .close_flow_backup());
        connect!(c, app, on_edit_flow, |this, key, raw| this
            .edit_flow(&key, &raw));
        connect!(c, app, on_restore_flow, |this, previous| this
            .restore_flow(previous));
        connect!(c, app, on_apply_flow, |this, confirmation, address, usb| {
            this.apply_flow(confirmation, address, usb)
        });
        connect!(
            c,
            app,
            on_place_light,
            |this, session, index, first, count| this.place_light(session, index, first, count)
        );
        connect!(c, app, on_edit_light, |this, index, field, value| this
            .edit_light(index, &field, &value));
        connect!(c, app, on_edit_leak_feed, |this, field, value| this
            .edit_leak_feed(&field, value));
        connect!(c, app, on_open_quadro_override, |this, channel, links| this
            .open_quadro_override(channel, links));
        connect!(
            c,
            app,
            on_set_quadro_override_setting,
            |this, key, value| this.set_quadro_override_setting(&key, &value)
        );
        connect!(c, app, on_edit_quadro_feed, |this, field, value| this
            .edit_quadro_feed(&field, value));
        connect!(c, app, on_edit_aquaero_feed, |this, field, value| this
            .edit_aquaero_feed(&field, value));
        connect!(c, app, on_apply_aquaero_feed, |this| this
            .apply_aquaero_feed());
        connect!(c, app, on_remove_missing_feed, |this, row, session| this
            .remove_missing_feed(row, session));
        connect!(c, app, on_add_linux_page, |this, identity, prefix| {
            this.add_linux_page(&identity, &prefix)
        });
        connect!(
            c,
            app,
            on_add_device_page,
            |this, identity, serial, usb_id| this.add_device_page(&identity, &serial, &usb_id)
        );
        connect!(c, app, on_edit_setup, |this, fan, field, value| this
            .edit_setup(fan, &field, value));
        connect!(
            c,
            app,
            on_make_quadro_curve,
            |this, fan, from, to, low, high, shape| this
                .make_quadro_curve(fan, from, to, low, high, shape)
        );
        connect!(
            c,
            app,
            on_make_d5_curve,
            |this, pump, from, to, low, high, shape| this.make_d5_curve(
                pump,
                (from, to),
                (low, high),
                shape
            )
        );
        connect!(c, app, on_calibrate_setup, |this, input, value| this
            .calibrate_setup(input, value));
        connect!(
            c,
            app,
            on_set_setup_flow_sensor,
            |this, sensor, coolant, fittings| this.set_setup_flow_sensor(sensor, coolant, fittings)
        );
        connect!(c, app, on_edit_quadro_address, |this, address| this
            .edit_quadro_address(address));
        connect!(c, app, on_open_setup_copy, |this| this.open_setup_copy());
        connect!(c, app, on_restore_setup, |this, undo| this
            .restore_setup(undo));
        connect!(c, app, on_apply_setup, |this| this.apply_setup());
        connect!(c, app, on_restore_setup_copy, |this| this
            .restore_setup_copy());
        app.on_setup_chart(quadro::plot);
        app.on_nearest_setup_point(quadro::nearest);
        app.on_setup_point_with(quadro::point_with);
        connect!(c, app, on_open_screenshots, |this| this
            .open_folder_of("screenshots"));
        connect!(c, play, on_set_service_setting, |this, key, value| this
            .set_service_setting(&key, &value));
        connect!(c, play, on_set_audio_setting, |this, key, value| this
            .set_audio_setting(&key, &value));
        connect!(c, play, on_set_account_setting, |this, key, value| this
            .set_account_setting(&key, &value));
        connect!(c, play, on_refresh_settings_page, |this| {
            this.refresh_app_settings();
            this.refresh_event_log();
        });
        connect!(c, play, on_switch_event_log, |this, index, on| this
            .switch_event_log(index, on));
        connect!(c, play, on_show_event_log, |this, index| this
            .show_event_log(index));
        connect!(c, play, on_open_event_log, |this, index| this
            .open_event_log(index));
        connect!(c, play, on_set_boot, |this, enabled, keep| this
            .boot(Some((enabled, keep))));
        connect!(c, play, on_set_autostart, |this, enabled| this
            .set_autostart(enabled));
        connect!(c, play, on_new_web_password, |this| this.new_web_password());
        connect!(c, play, on_open_web_port, |this| this.open_web_port());
        connect!(
            c,
            play,
            on_set_home_assistant_setting,
            |this, key, value| this.set_home_assistant_setting(&key, &value)
        );
        connect!(c, play, on_copy_pairing, |this| this
            .ask_pairing(home_assistant::PairingUse::Copy));
        connect!(c, play, on_copy_pairing_key, |this| this
            .ask_pairing(home_assistant::PairingUse::CopyKey));
        connect!(c, play, on_show_pairing, |this| this
            .ask_pairing(home_assistant::PairingUse::Show));
        connect!(c, play, on_pairing_copied, |this| this.pairing_copied());
        connect!(c, play, on_new_home_assistant_key, |this| this
            .new_home_assistant_key());
        {
            let mut this = controller.borrow_mut();
            this.show_design();
            this.refresh_app_settings();
            this.refresh_service_settings();
            this.refresh_home_assistant();
            this.refresh_accounts();
            this.refresh_profiles_page();
            this.refresh_hotkeys();
        }
        controller.borrow_mut().refresh_pages();
        controller.borrow_mut().tell_newer_pages();
        if controller.borrow().pages.opens_on().is_none() {
            window.set_page(crate::Page::Blank);
        }
        controller
    }

    pub fn set_backend(&mut self, backend: Box<dyn Backend>) {
        self.backend = Some(backend);
    }

    pub fn has_backend(&self) -> bool {
        self.backend.is_some()
    }

    fn send(&mut self, request: Request, kind: Awaiting) {
        if !self.got_device_event
            && matches!(
                request,
                Request::SetGlobalProfiles { .. }
                    | Request::SwitchGlobalProfile { .. }
                    | Request::RemoveGlobalProfile { .. }
                    | Request::PressHotkey { .. }
                    | Request::RunAction { .. }
            )
        {
            if matches!(kind, Awaiting::Play) {
                self.play_refused();
            }
            self.problem(&tr(
                "Wait for the service to report the connected devices, then try again.",
            ));
            return;
        }
        if self.held_back(&request, &kind) {
            return;
        }
        self.end_fan_undo(&request);
        if let Some(backend) = &self.backend {
            backend.send(request);
            self.awaiting.push_back(kind);
        }
    }

    pub fn awaits_reply(&self) -> bool {
        !self.awaiting.is_empty()
    }

    pub fn note(&self, message: &str) {
        if let Some(folder) = &self.events_folder {
            EventLog::of(Category::Window, folder, self.play.ui.log_window).note(message);
        }
    }

    pub fn problem(&mut self, message: &str) {
        if !message.is_empty()
            && !crate::choice::held_back()
            && let Some(folder) = &self.events_folder
        {
            EventLog::of(Category::Window, folder, self.play.ui.log_window).note(message);
        }
        if let Some(window) = self.window.upgrade() {
            window.global::<App>().set_problem(message.into());
        }
    }

    pub fn shown(&self) -> Option<(&Settings, &Names)> {
        Some((self.shown.as_ref()?, self.names.as_ref()?))
    }

    pub fn device(&self) -> Option<&DeviceInfo> {
        self.device.as_ref()
    }

    pub fn octo_file_session(&self) -> Option<u64> {
        self.device.as_ref().map(|_| self.octo_view)
    }

    pub fn handle(&mut self, incoming: Incoming) {
        match incoming {
            Incoming::Connected(socket) => {
                self.forget_requests();
                if let Some(backend) = &mut self.backend {
                    backend.connected(socket);
                }
                self.service_reached();
                self.set_settings_arrived(false);
                self.set_service_connected(true);
            }
            Incoming::Disconnected => {
                self.note_open_device();
                self.play.profile_status = None;
                self.play.active_profile = 0;
                self.state_recovery = None;
                self.service_takes_page_values(false);
                self.home_assistant_offered(false);
                self.forget_requests();
                self.device_problem = None;
                self.forget_device();
                self.history.clear();
                self.set_settings_arrived(false);
                self.set_service_connected(false);
                self.refresh_static();
                self.refresh_live();
            }
            Incoming::Refused(message) => {
                if let Some(window) = self.window.upgrade() {
                    window.global::<App>().set_service_starting(false);
                }
                self.problem(&message);
            }
            Incoming::NotStarted => {
                let waited = self.window.upgrade().is_some_and(|window| {
                    let app = window.global::<App>();
                    let waited = app.get_service_starting();
                    app.set_service_starting(false);
                    waited
                });
                if waited {
                    self.problem(&tr("The Coldplate service did not start."));
                }
            }
            Incoming::Event(event) => self.event(event),
        }
    }

    fn set_service_connected(&self, connected: bool) {
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_service_connected(connected);
            if connected {
                app.set_service_stopped(false);
                app.set_service_starting(false);
            }
        }
    }

    pub(crate) fn stop_service(&mut self) {
        if let Some(backend) = &self.backend {
            backend.stop_service();
        }
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_service_stopped(true);
            app.set_service_starting(false);
        }
    }

    pub(crate) fn start_service(&mut self, safe_mode: bool) {
        if let Some(backend) = &self.backend {
            backend.start_service(safe_mode);
        }
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_service_stopped(false);
            app.set_service_starting(true);
        }
    }

    fn forget_requests(&mut self) {
        self.awaiting.clear();
        self.no_source_exporting();
        self.accepted.clear();
        self.speed_scales.clear();
        if let Some(window) = self.window.upgrade() {
            window.global::<App>().set_can_read_setup(false);
            window.global::<App>().set_can_edit_setup(false);
            window.global::<App>().set_can_name_quadro(false);
            self.leak = None;
            window.global::<App>().set_can_read_aquaero(false);
            window.global::<App>().set_can_edit_aquaero(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_assignment(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_shared_assignment(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_controller(false);
            window.global::<App>().set_can_edit_aquaero_software(false);
            window.global::<App>().set_can_edit_aquaero_start(false);
            window.global::<App>().set_can_move_aquaero_fan(false);
            window.global::<App>().set_can_edit_aquaero_source(false);
            window.global::<App>().set_can_name_aquaero(false);
            window.global::<App>().set_can_edit_aquaero_preset(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_shared_preset(false);
            window.global::<App>().set_can_edit_aquaero_target(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_shared_target(false);
            window.global::<App>().set_can_edit_aquaero_point(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_shared_point(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_last_temperature(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_first_point(false);
            window
                .global::<App>()
                .set_can_edit_aquaero_point_temperature(false);
            window.global::<App>().set_can_follow_aquaero(false);
            window.global::<App>().set_aquaero_followed("".into());
            window.global::<App>().set_can_read_d5(false);
            window.global::<App>().set_can_calibrate_d5(false);
            window.global::<App>().set_can_edit_d5_flow(false);
            window.global::<App>().set_can_edit_d5_pages(false);
            window.global::<App>().set_can_name_d5(false);
            window.global::<App>().set_can_name_aquaero4(false);
            window.global::<App>().set_can_limit_d5(false);
            window.global::<App>().set_can_limit_d5_above_rated(false);
            window.global::<App>().set_can_keep_d5_profiles(false);
            window.global::<App>().set_can_edit_d5_fan(false);
            window.global::<App>().set_can_edit_d5_pump(false);
            window.global::<App>().set_can_light_d5(false);
            window.global::<App>().set_can_read_xt(false);
            window.global::<App>().set_can_feed_leak(false);
            window.global::<App>().set_can_feed_quadro(false);
            window.global::<App>().set_can_feed_aquaero(false);
            window.global::<App>().set_missing_feeds(Default::default());
            window.global::<App>().set_can_light_quadro(false);
            window.global::<App>().set_can_change_quadro_slot(false);
            window.global::<App>().set_can_edit_quadro_effects(false);
            window.global::<App>().set_can_copy_quadro_effects(false);
            window.global::<App>().set_can_set_quadro_effects(false);
            window.global::<App>().set_can_edit_quadro_aquabus(false);
            window.global::<App>().set_can_edit_farbwerk(false);
            window.global::<App>().set_can_edit_farbwerk_offsets(false);
            window.global::<App>().set_can_edit_farbwerk_slots(false);
            window.global::<App>().set_can_return_farbwerk(false);
            window.global::<App>().set_can_calibrate_flow(false);
            window.global::<App>().set_can_edit_flow_display(false);
            window.global::<App>().set_can_edit_flow_standby(false);
            window.global::<App>().set_can_edit_flow_aquabus(false);
            window.global::<App>().set_can_edit_flow_usb(false);
            window.global::<App>().set_can_edit_flow_alarms(false);
            window.global::<App>().set_can_edit_flow_rgbpx(false);
            window.global::<App>().set_can_name_flow(false);
            window.global::<App>().set_can_check_volume(false);
        }
        if let Some(message) = self.quadro.disconnected(self.typed_name()) {
            self.problem(&message);
        }
        self.clear_quadro();
        self.disconnect_aquaero();
        self.disconnect_d5();
        self.disconnect_aquaero4();
        self.disconnect_xt();
        self.disconnect_farbwerk();
        self.disconnect_flow();
        self.octo_connection = None;
        self.got_device_event = false;
        self.confirmed_overrides.clear();
        self.trim = 0.0;
        self.can_set_inputs = false;
        self.can_import = false;
        self.can_share_screen = false;
        self.can_send_sound = false;
        self.forget_queries();
        self.forget_octo_memory();
    }

    fn forget_device(&mut self) {
        self.close_names();
        if let Some(window) = self.window.upgrade() {
            let octo = window.global::<Octo>();
            octo.set_saving_names(false);
            octo.set_names_restored(false);
        }
        self.octo_view = self.octo_view.wrapping_add(1);
        self.pending.clear();
        self.settings_in_flight = 0;
        self.ended_scales.clear();
        self.names_in_flight = 0;
        for awaiting in &mut self.awaiting {
            if matches!(
                awaiting,
                Awaiting::Settings
                    | Awaiting::Override(_)
                    | Awaiting::Linked
                    | Awaiting::Name
                    | Awaiting::Import
                    | Awaiting::NameCopy
                    | Awaiting::Lighting
                    | Awaiting::OctoQuestion
                    | Awaiting::PutBack(..)
                    | Awaiting::GlobalProfile(_)
            ) {
                *awaiting = Awaiting::Other;
            }
        }
        self.device = None;
        self.confirmed = None;
        self.shown = None;
        self.fan_undo = None;
        self.names_confirmed = None;
        self.names = None;
        self.drag = None;
        self.dragged = None;
        self.held_axis = None;
        self.overrides.clone_from(&self.confirmed_overrides);
        self.override_links = [false, true, false];
        self.override_draft = None;
        self.open_strip_override(-1);
        self.profiles_saved.clear();
        self.profile_names.clear();
        self.profile_matches = true;
        self.replaced = None;
        self.refresh_service_settings();
        self.refresh_profiles();
        self.description.clear();
        self.flow_small_fittings = false;
        self.flow_other = false;
        self.flow_reading = None;
        self.models.fans_live.set_vec(Vec::new());
        self.pump_marks.clear();
        self.screen_areas.clear();
        self.sharing_screen = false;
        self.screen_problem = None;
        self.sound_sources.clear();
        self.sound_extra.clear();
        self.changed_notice = None;
        self.alarm_recovery = None;
        self.refresh_changed_notice();
        self.cancel_import();
        self.alarm_wait = None;
        self.close_alarm_question();
        if let Some(window) = self.window.upgrade() {
            window
                .global::<Octo>()
                .set_edit_session(self.octo_view as i32);
            window.global::<Octo>().set_device_description("".into());
            window.global::<Octo>().set_save_held(false);
            window.global::<Octo>().set_save_pending(false);
            window.global::<Octo>().set_picking_override(false);
            window
                .global::<crate::App>()
                .set_device_description("".into());
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Device { device, connection } => {
                self.got_device_event = true;
                let lost = self.device.is_some() && device.is_none();
                if self.octo_connection != Some(connection) || self.device != device {
                    self.forget_device();
                }
                if self.octo_connection.is_some_and(|old| old != connection) {
                    self.octo_connection = Some(connection);
                    if connection != 0 {
                        self.send(
                            Request::UseOcto {
                                connection,
                                serial: device.as_ref().map(|info| info.serial.clone()),
                            },
                            Awaiting::OctoBinding(connection),
                        );
                    }
                }
                if let Some(device) = &device
                    && device.serial != self.play.ui.known_serial
                {
                    self.play.ui.known_serial.clone_from(&device.serial);
                    self.play.ui.known_description.clear();
                    self.save_ui();
                }
                if let Some(known) = device.as_ref().map(|device| &device.name)
                    && !known.is_empty()
                    && *known != self.play.ui.known_device
                {
                    self.play.ui.known_device.clone_from(known);
                    self.save_ui();
                }
                if device.is_some() {
                    self.device_problem = None;
                } else if lost && let Some(window) = self.window.upgrade() {
                    let octo = window.global::<Octo>();
                    octo.set_problem(tr("No OCTO is connected.").into());
                    octo.set_access_denied(false);
                    octo.set_times_lost(octo.get_times_lost().wrapping_add(1));
                }
                self.device = device;
                self.refresh_device_names();
                self.refresh_static();
                self.refresh_octo_memory();
            }
            Event::Devices { devices } => {
                self.seen = devices;
                self.aquaero.devices_current = true;
                self.quadro.devices_current = true;
                self.refresh_missing_feeds();
                let coded = self.resolve_device_overview();
                self.overview_inventory_changed();
                self.refresh_device_names();
                if !self.seen.is_empty() {
                    self.restart_note = None;
                }
                self.other_page_waits = None;
                if coded {
                    self.refresh_lines();
                    self.refresh_sources();
                    self.refresh_elements();
                }
                self.refresh_octo_memory();
            }
            Event::ReadAgain { serial } => {
                self.d5_changed(&serial);
                self.xt_changed(&serial);
                self.aquaero_changed(&serial);
                self.quadro_changed(&serial);
            }
            Event::AquaeroNames { names } => self.set_aquaero_names(names),
            Event::AquaeroSettings {
                serial,
                query,
                result,
            } => self.aquaero_answer(&serial, query, result.map(|s| *s)),
            Event::D5NextSettings {
                serial,
                query,
                result,
                ..
            } => self.d5_answer(&serial, query, result),
            Event::D5NextNames {
                serial,
                query,
                result,
                ..
            } => self.d5_names_answer(&serial, query, result),
            Event::Aquaero4Names {
                serial,
                query,
                outcome,
                note,
                names,
            } => self.aquaero4_names_answer(&serial, query, outcome, note, names.map(|n| *n)),
            Event::AquastreamXtSettings {
                serial,
                query,
                undo,
                original,
                report,
            } => self.xt_answer(&serial, query, report, (undo, original)),
            Event::Farbwerk360Settings {
                serial,
                query,
                result,
            } => self.farbwerk_answer(&serial, query, result),
            Event::HighFlowSettings {
                serial,
                query,
                result,
            } => self.flow_answer(&serial, query, result),
            Event::HighFlowVolume {
                serial,
                query,
                result,
            } => {
                self.volume_answer(&serial, query, result);
            }
            Event::QuadroProfiles { .. } => {}
            Event::QuadroOverrides {
                serial,
                overrides,
                sent,
                reported,
            } => self.quadro_overrides_arrived(serial, overrides, sent, reported),
            Event::QuadroWritten { query, more, .. } => self.quadro_written(query, more),
            Event::SettingsWritten { serial, query } => {
                self.farbwerk_written(&serial, query);
                self.flow_written(&serial, query);
                self.d5_written(&serial, query);
            }
            Event::QuadroNames {
                serial,
                query,
                report,
                previous,
            } => self.quadro_names(&serial, query, report, previous),
            Event::QuadroSettings {
                serial,
                query,
                report,
                previous,
            } => {
                self.quadro_arrived(&serial, query, report, previous);
            }
            Event::DeviceProblem { message, kind } => {
                self.device_problem = Some((message, kind));
                self.refresh_device_problem();
                self.refresh_unplugged();
            }
            Event::Settings { report } => {
                let settings =
                    hex::decode(&report).and_then(|bytes| Settings::from_report(&bytes).ok());
                let Some(settings) = settings else {
                    self.problem(&tr(
                        "The service sent settings this version does not understand.",
                    ));
                    return;
                };
                if self.confirmed.as_ref() != Some(&settings) {
                    self.close_names();
                }
                self.confirmed = Some(settings);
                if self.settings_in_flight == 0 && self.pending.is_empty() {
                    self.shown.clone_from(&self.confirmed);
                    self.refresh_static();
                }
                self.refresh_import_offer();
            }
            Event::Names { report } => {
                let names = hex::decode(&report).and_then(|bytes| Names::from_report(&bytes).ok());
                let Some(names) = names else {
                    self.problem(&tr(
                        "The service sent names this version does not understand.",
                    ));
                    return;
                };
                if self.names_confirmed.as_ref() != Some(&names) {
                    if let Some(window) = self.window.upgrade() {
                        window.global::<Octo>().set_names_restored(false);
                    }
                    self.close_names();
                }
                self.names_confirmed = Some(names);
                if self.names_in_flight == 0 {
                    self.names.clone_from(&self.names_confirmed);
                    self.refresh_static();
                    self.refresh_changed_notice();
                }
                self.refresh_import_offer();
            }
            Event::OctoSaveHeld { held } => {
                if let Some(window) = self.window.upgrade() {
                    window.global::<Octo>().set_save_held(held);
                }
                if held {
                    self.close_names();
                    self.cancel_import();
                }
            }
            Event::SpeedScales { scales } => {
                self.speed_scales = scales;
                self.refresh_speed_scale();
                self.refresh_quick_view();
                self.refresh_elements();
                self.refresh_other_readings();
            }
            Event::Sample(sample) => {
                if let Some(window) = self.window.upgrade() {
                    window
                        .global::<Octo>()
                        .set_save_pending(sample.octo_save_pending);
                }
                self.history.push_back(moment(sample));
                self.accepted.clear();
                self.flow_reading = self.latest().map(|status| status.flow_decilitres_per_hour);
                self.check_device_pages();
                self.trim_history();
                self.refresh_live();
                self.follow_d5_coolant();
                self.follow_event_log();
            }
            Event::Hello {
                version,
                protocol,
                newer_settings,
            } => {
                if let Some(window) = self.window.upgrade() {
                    window
                        .global::<App>()
                        .set_can_read_setup(protocol >= coldplate_ipc::QUADRO_SETTINGS_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_setup(protocol >= coldplate_ipc::QUADRO_EDITS_SINCE);
                    window
                        .global::<App>()
                        .set_can_name_quadro(protocol >= coldplate_ipc::QUADRO_NAMES_SINCE);
                    window
                        .global::<App>()
                        .set_can_feed_quadro(protocol >= coldplate_ipc::QUADRO_FEEDS_SINCE);
                    self.quadro.feeds_units = protocol >= coldplate_ipc::QUADRO_SENSOR_UNITS_SINCE;
                    self.quadro.overrides.known = protocol >= coldplate_ipc::QUADRO_OVERRIDES_SINCE;
                    self.quadro.feeds_wide = protocol >= coldplate_ipc::QUADRO_WIDE_SCALE_SINCE;
                    window
                        .global::<App>()
                        .set_can_feed_aquaero(protocol >= coldplate_ipc::AQUAERO_FEEDS_SINCE);
                    window
                        .global::<App>()
                        .set_can_feed_leak(protocol >= coldplate_ipc::LEAKSHIELD_FEED_SINCE);
                    window
                        .global::<App>()
                        .set_can_read_aquaero(protocol >= coldplate_ipc::AQUAERO_SETTINGS_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_aquaero(protocol >= coldplate_ipc::AQUAERO_MODE_SINCE);
                    window.global::<App>().set_can_edit_aquaero_assignment(
                        protocol >= coldplate_ipc::AQUAERO_ASSIGNMENT_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_edit_aquaero_shared_assignment(
                            protocol >= coldplate_ipc::AQUAERO_SHARED_ASSIGNMENT_SINCE,
                        );
                    window.global::<App>().set_can_edit_aquaero_controller(
                        protocol >= coldplate_ipc::AQUAERO_CONTROLLER_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_edit_aquaero_point(protocol >= coldplate_ipc::AQUAERO_POINT_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_aquaero_point_temperature(
                            protocol >= coldplate_ipc::AQUAERO_POINT_TEMPERATURE_SINCE,
                        );
                    window.global::<App>().set_can_edit_aquaero_shared_point(
                        protocol >= coldplate_ipc::AQUAERO_SHARED_POINT_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_edit_aquaero_last_temperature(
                            protocol >= coldplate_ipc::AQUAERO_LAST_TEMPERATURE_SINCE,
                        );
                    window.global::<App>().set_can_edit_aquaero_first_point(
                        protocol >= coldplate_ipc::AQUAERO_FIRST_POINT_SINCE,
                    );
                    window.global::<App>().set_can_edit_aquaero_target(
                        protocol >= coldplate_ipc::AQUAERO_TARGET_SINCE,
                    );
                    window.global::<App>().set_can_edit_aquaero_shared_target(
                        protocol >= coldplate_ipc::AQUAERO_SHARED_TARGET_SINCE,
                    );
                    window.global::<App>().set_can_edit_aquaero_software(
                        protocol >= coldplate_ipc::AQUAERO_SOFTWARE_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_edit_aquaero_start(protocol >= coldplate_ipc::AQUAERO_START_SINCE);
                    window.global::<App>().set_can_move_aquaero_fan(
                        protocol >= coldplate_ipc::AQUAERO_FAN_MOVE_SINCE,
                    );
                    window.global::<App>().set_can_edit_aquaero_source(
                        protocol >= coldplate_ipc::AQUAERO_SOURCE_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_name_aquaero(aquaero::own_names::offered(protocol));
                    window.global::<App>().set_can_edit_aquaero_preset(
                        protocol >= coldplate_ipc::AQUAERO_PRESET_SINCE,
                    );
                    window.global::<App>().set_can_edit_aquaero_shared_preset(
                        protocol >= coldplate_ipc::AQUAERO_SHARED_PRESET_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_follow_aquaero(protocol >= coldplate_ipc::AQUAERO_FOLLOW_SINCE);
                    window
                        .global::<App>()
                        .set_can_read_d5(protocol >= coldplate_ipc::D5_NEXT_SETTINGS_SINCE);
                    window
                        .global::<App>()
                        .set_can_calibrate_d5(protocol >= coldplate_ipc::D5_NEXT_CALIBRATION_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_d5_flow(protocol >= coldplate_ipc::D5_NEXT_SENSORS_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_d5_pages(protocol >= coldplate_ipc::D5_NEXT_PAGES_SINCE);
                    window
                        .global::<App>()
                        .set_can_name_d5(protocol >= coldplate_ipc::D5_NEXT_NAMES_SINCE);
                    window
                        .global::<App>()
                        .set_can_name_aquaero4(protocol >= coldplate_ipc::AQUAERO_4_NAMES_SINCE);
                    window.global::<App>().set_can_keep_d5_profiles(
                        protocol >= coldplate_ipc::D5_NEXT_PROFILES_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_limit_d5(protocol >= coldplate_ipc::D5_NEXT_ALARM_LIMIT_SINCE);
                    window.global::<App>().set_can_limit_d5_above_rated(
                        protocol >= coldplate_ipc::D5_NEXT_ALARM_RANGE_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_edit_d5_fan(protocol >= coldplate_ipc::D5_NEXT_FAN_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_d5_pump(protocol >= coldplate_ipc::D5_NEXT_PUMP_SINCE);
                    window
                        .global::<App>()
                        .set_can_light_d5(protocol >= coldplate_ipc::D5_NEXT_LIGHTING_SINCE);
                    window
                        .global::<App>()
                        .set_can_read_xt(protocol >= coldplate_ipc::AQUASTREAM_XT_SETTINGS_SINCE);
                    window
                        .global::<App>()
                        .set_can_light_quadro(protocol >= coldplate_ipc::QUADRO_RGBPX_SINCE);
                    window.global::<App>().set_can_edit_quadro_effects(
                        protocol >= coldplate_ipc::QUADRO_EFFECTS_SINCE,
                    );
                    window.global::<App>().set_can_copy_quadro_effects(
                        protocol >= coldplate_ipc::QUADRO_EFFECT_COPY_SINCE,
                    );
                    window.global::<App>().set_can_set_quadro_effects(
                        protocol >= coldplate_ipc::QUADRO_EFFECT_SLOTS_SINCE,
                    );
                    window.global::<App>().set_can_change_quadro_slot(
                        protocol >= coldplate_ipc::QUADRO_SINGLE_COLOUR_SINCE,
                    );
                    window.global::<App>().set_can_edit_quadro_aquabus(
                        protocol >= coldplate_ipc::QUADRO_AQUABUS_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_calibrate_flow(protocol >= coldplate_ipc::HIGH_FLOW_SINCE);
                    window
                        .global::<App>()
                        .set_can_edit_farbwerk(protocol >= coldplate_ipc::FARBWERK_360_SINCE);
                    window.global::<App>().set_can_edit_farbwerk_offsets(
                        protocol >= coldplate_ipc::FARBWERK_360_OFFSETS_SINCE,
                    );
                    window.global::<App>().set_can_edit_farbwerk_slots(
                        protocol >= coldplate_ipc::FARBWERK_360_SLOTS_SINCE,
                    );
                    window.global::<App>().set_can_return_farbwerk(
                        protocol >= coldplate_ipc::FARBWERK_360_RETURN_SINCE,
                    );
                    window.global::<App>().set_can_edit_flow_display(
                        protocol >= coldplate_ipc::HIGH_FLOW_DISPLAY_SINCE,
                    );
                    window.global::<App>().set_can_edit_flow_standby(
                        protocol >= coldplate_ipc::HIGH_FLOW_STANDBY_SINCE,
                    );
                    window.global::<App>().set_can_edit_flow_aquabus(
                        protocol >= coldplate_ipc::HIGH_FLOW_AQUABUS_SINCE,
                    );
                    window.global::<App>().set_can_edit_flow_usb(
                        protocol >= coldplate_ipc::HIGH_FLOW_USB_CURRENT_SINCE,
                    );
                    window.global::<App>().set_can_edit_flow_alarms(
                        protocol >= coldplate_ipc::HIGH_FLOW_ALARMS_SINCE,
                    );
                    window
                        .global::<App>()
                        .set_can_edit_flow_rgbpx(protocol >= coldplate_ipc::HIGH_FLOW_RGBPX_SINCE);
                    window
                        .global::<App>()
                        .set_can_name_flow(protocol >= coldplate_ipc::HIGH_FLOW_NAMES_SINCE);
                    window
                        .global::<App>()
                        .set_can_check_volume(protocol >= coldplate_ipc::HIGH_FLOW_VOLUME_SINCE);
                    window
                        .global::<Play>()
                        .set_service_version(version.as_str().into());
                }
                if let Some(folder) = newer_settings {
                    self.problem(&coldplate_ipc::newer_settings_text(&folder));
                }
                self.octo_connection =
                    (protocol >= coldplate_ipc::OCTO_CONNECTION_SINCE).then_some(0);
                self.octo_memory_understood(protocol);
                self.can_import = protocol >= coldplate_ipc::OCTO_REVIEW_SINCE;
                self.protocol = protocol;
                self.can_share_screen = protocol >= coldplate_ipc::OCTO_SCREEN_SINCE;
                self.can_set_inputs = protocol >= coldplate_ipc::OCTO_SOUND_INPUTS_SINCE;
                self.can_send_sound = protocol >= coldplate_ipc::OCTO_SOUND_SINCE;
                let own = env!("CARGO_PKG_VERSION");
                let order = version_numbers(&version).cmp(&version_numbers(own));
                self.service_takes_page_values(
                    order.is_ge() && protocol >= coldplate_ipc::PAGE_VALUES_SINCE,
                );
                self.play.home_assistant.controls = protocol >= coldplate_ipc::HOME_CONTROL_SINCE;
                self.home_assistant_offered(
                    order.is_ge() && protocol >= coldplate_ipc::HOME_ASSISTANT_SINCE,
                );
                match order {
                    std::cmp::Ordering::Less => self.send(Request::Quit, Awaiting::Other),
                    // i18n: {0} and {1} are version numbers
                    std::cmp::Ordering::Greater => self.problem(&trf(
                        "The Coldplate service that is running is version {0}, newer than this window \
                         ({1}). Close Coldplate and start it again to get the window that goes with it.",
                        &[&version, &own],
                    )),
                    std::cmp::Ordering::Equal => {}
                }
            }
            Event::Logs { logs, csv } => self.logs_arrived(logs, csv),
            Event::Exports { exports, problems } => self.exports_arrived(exports, problems),
            Event::LogData { query, series } => self.log_data_arrived(query, series),
            Event::LogValue {
                query,
                first,
                last,
                count,
            } => self.log_value_arrived(query, first, last, count),
            Event::Inputs { inputs } => self.inputs_arrived(inputs),
            Event::VirtualSensors { sensors } => self.virtual_sensors_arrived(sensors),
            Event::Actions { actions, fired } => self.actions_arrived(actions, fired),
            Event::Blocks {
                sensors,
                actions,
                waiting,
            } => self.blocks_arrived(sensors, actions, waiting),
            Event::GlobalProfiles {
                profiles,
                active,
                status,
            } => {
                self.global_profiles_arrived(profiles, active, status);
            }
            Event::Rules { met } => self.rules_arrived(met),
            Event::ShowPage { page, desktop } => self.show_page_asked(&page, desktop),
            Event::Hotkeys { hotkeys, bound } => self.hotkeys_arrived(hotkeys, bound),
            Event::Overrides {
                overrides, trim, ..
            } => self.overrides_arrived(overrides, trim),
            Event::Service {
                settings,
                shutdowns,
                octo,
            } => {
                self.aquaero_followed(settings.aquaero.as_deref());
                self.service_arrived(settings, shutdowns);
                self.octo_choice_arrived(octo.map(|choice| *choice));
            }
            Event::Accounts { accounts } => self.accounts_arrived(accounts),
            Event::AccountTest {
                kind,
                name,
                problem,
            } => self.account_tested(kind, name, problem),
            Event::LogExported { path, problem } => self.source_exported(&path, problem),
            Event::Tray { shown } => self.tray_arrived(shown),
            Event::WebPage {
                on,
                port,
                addresses,
                password,
                problem,
            } => {
                self.web_arrived(on, addresses, password, problem);
                self.look_at_firewall(port);
            }
            Event::HomeAssistant {
                settings,
                port,
                addresses,
                key_made,
                heard,
                heard_from,
                public,
                problem,
            } => self.home_assistant_arrived(home_assistant::HomeAssistantArrived {
                settings,
                port,
                addresses,
                key_made,
                heard,
                heard_from,
                public,
                problem,
            }),
            Event::HomeAssistantPairing { pairing } => self.pairing_arrived(&pairing),
            Event::HasRead { .. } => {}
            Event::Stopping => {
                let _ = slint::quit_event_loop();
            }
            Event::History { samples } => {
                self.history = samples.into_iter().map(moment).collect();
                self.accepted.clear();
                if self
                    .window
                    .upgrade()
                    .is_some_and(|window| window.global::<App>().get_demo())
                {
                    self.flow_reading = self.latest().map(|status| status.flow_decilitres_per_hour);
                }
                self.check_device_pages();
                self.trim_history();
                self.refresh_live();
            }
            Event::HostSensors { sensors } => {
                let old = self.host_sensors.iter().map(|sensor| &sensor.id);
                if !old.eq(sensors.iter().map(|sensor| &sensor.id)) {
                    for sample in &mut self.history {
                        sample.host.clear();
                    }
                }
                self.host_sensors = sensors;
                self.overview_inventory_changed();
                self.refresh_static();
                if self
                    .seen
                    .iter()
                    .any(|d| d.product == coldplate_proto::aquaero::USB_PRODUCT_ID)
                {
                    self.refresh_device_names();
                }
            }
            Event::SoftwareSensors {
                quadros,
                quadros_wide,
                aquaeros,
                sources,
                scaling,
                units,
            } => {
                self.quadro_feeds_changed(coldplate_ipc::quadro::sources(&quadros, &quadros_wide));
                self.aquaero.set_feeds(aquaeros);
                self.host_sources = sources;
                self.host_scaling = scaling;
                self.host_units = units;
                self.refresh_static();
            }
            Event::DeviceDescription { description } => {
                self.description = description;
                if self.device.is_some() && self.play.ui.known_description != self.description {
                    self.play.ui.known_description.clone_from(&self.description);
                    self.save_ui();
                }
                if let Some(window) = self.window.upgrade() {
                    window
                        .global::<Octo>()
                        .set_device_description(self.description.as_str().into());
                }
                self.list_own_description();
                self.refresh_static();
            }
            Event::Profiles {
                saved,
                device_matches_active,
                names,
                replaced,
            } => {
                self.profiles_saved = saved;
                self.profile_names = names;
                self.profile_matches = device_matches_active;
                self.replaced = replaced;
                self.refresh_profiles();
                self.refresh_profiles_page();
            }
            Event::PumpMarks { marks } => {
                if self.pump_marks != marks
                    && matches!(self.alarm_wait, Some(alarms::AlarmWait::PumpMark(_)))
                {
                    self.cancel_alarm_change();
                }
                self.pump_marks = marks;
                self.refresh_static();
            }
            Event::ScreenLighting {
                areas,
                sharing,
                problem,
            } => {
                self.screen_areas = areas
                    .into_iter()
                    .map(|area| {
                        if area.valid() {
                            area
                        } else {
                            Default::default()
                        }
                    })
                    .collect();
                self.sharing_screen = sharing;
                self.screen_problem = problem;
                self.refresh_led_settings();
            }
            Event::SoundSources { sources, extra } => {
                self.sound_extra = extra;
                self.sound_sources = sources;
                self.refresh_led_settings();
            }
            Event::StateRecovery { recovery } => {
                if self.state_recovery != recovery
                    && matches!(self.alarm_wait, Some(alarms::AlarmWait::State(_)))
                {
                    self.cancel_alarm_change();
                }
                self.state_recovery = recovery;
                self.refresh_changed_notice();
            }
            Event::AlarmRecovery { recovery } => {
                if self.alarm_recovery != recovery
                    && matches!(self.alarm_wait, Some(alarms::AlarmWait::Resolve(..)))
                {
                    self.cancel_alarm_change();
                }
                self.alarm_recovery = recovery;
                self.refresh_changed_notice();
            }
            Event::DeviceChanged { notice } => {
                self.changed_notice = notice;
                self.refresh_changed_notice();
            }
            Event::ProfileAlarms { .. }
            | Event::FanCopy { .. }
            | Event::ForgetAlarmRisks { .. }
                if !matches!(
                    self.awaiting.front(),
                    Some(
                        Awaiting::OctoQuestion | Awaiting::PutBack(..) | Awaiting::GlobalProfile(_)
                    )
                ) => {}
            Event::ProfileAlarms { profile, risks } => {
                let wait = match self.awaiting.front() {
                    Some(Awaiting::PutBack(serial, notice)) => {
                        alarms::AlarmWait::Profile(profile, Some((serial.clone(), notice.clone())))
                    }
                    Some(Awaiting::GlobalProfile(again)) => {
                        alarms::AlarmWait::Global(profile, *again)
                    }
                    _ => alarms::AlarmWait::Profile(profile, None),
                };
                self.ask_about_alarms(wait, &risks.join("\n"));
            }
            Event::FanCopy {
                fan,
                profiles,
                lowered,
                skipped,
                stored: false,
            } => self.ask_about_copy(fan, &profiles, &lowered, &skipped),
            Event::FanCopy { .. } => {}
            Event::ForgetAlarmRisks { alarms, risks } => {
                self.ask_about_alarms(alarms::AlarmWait::Forget(alarms), &risks.join("\n"));
            }
            Event::OctoRemoval { removal } => self.ask_to_remove(&removal),
            Event::Done => self.answered(None),
            Event::Failed { message } => self.answered(Some(message)),
        }
    }

    fn set_pump(&mut self, fan: i32, on: bool) {
        let settings = self.confirmed.as_ref().or(self.shown.as_ref());
        let (Some(fan), Some(names), Some(settings)) = (fan_at(fan), &self.names, settings) else {
            return;
        };
        match coldplate_ipc::pumps::Marks::new(settings, names, &self.pump_marks).toggle(fan, on) {
            coldplate_ipc::pumps::Toggle::Send(request) => self.send(request, Awaiting::Other),
            coldplate_ipc::pumps::Toggle::Ask(question) => self.ask_about_pump(question),
        }
    }

    fn refresh_changed_notice(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        use coldplate_ipc::state::Recovery;
        octo.set_state_recovery(match self.state_recovery {
            None => 0,
            Some(Recovery::Inaccessible) => 1,
            Some(Recovery::Damaged { .. }) => 2,
            Some(Recovery::Alarms { .. }) => 3,
        });
        if let Some(problem) = &self.state_recovery {
            octo.set_changed_notice(problem.text().into());
            return;
        }
        octo.set_recover_alarm(self.alarm_recovery.is_some());
        if let Some(recovery) = &self.alarm_recovery {
            octo.set_changed_notice(recovery.text().into());
            return;
        }
        let Some(notice) = &self.changed_notice else {
            octo.set_changed_notice("".into());
            return;
        };
        let names = self.names.clone();
        let name = |fan: u8| match (&names, Fan::from_number(usize::from(fan))) {
            (Some(names), Some(fan)) => names.get(NameSlot::Fan(fan)),
            // i18n: {0} is the number of a fan output, when its name is not known
            _ => trf("output {0}", &[&fan]),
        };
        let choices = if notice.last {
            // i18n: {0} is the Keep button label
            trf(
                "Putting the settings back replaces the current ones on the OCTO. \
                 An alarm in them can act on the signal output at once. \
                 Choose “{0}” to leave the current settings unchanged.",
                &[&tr("Keep")],
            )
        } else {
            // i18n: {0} is the active profile number and {1} is the Keep button label
            trf(
                "Putting profile {0} back replaces the current settings on the OCTO. \
                 An alarm in the profile can act on the signal output at once. \
                 Choose “{1}” to leave the current settings unchanged.",
                &[&notice.profile, &tr("Keep")],
            )
        };
        octo.set_changed_notice(format!("{}\n{choices}", notice.text(&name)).into());
        octo.set_changed_profile(if notice.last {
            0
        } else {
            i32::from(notice.profile)
        });
    }

    fn answered(&mut self, failure: Option<String>) {
        let awaiting = self.awaiting.pop_front();
        if let Some(Awaiting::OctoBinding(connection)) = awaiting
            && self.octo_connection != Some(connection)
        {
            return;
        }
        if let Some(message) = &failure
            && !matches!(
                awaiting,
                Some(
                    Awaiting::Quadro(_)
                        | Awaiting::QuadroNames(_)
                        | Awaiting::AquaeroSettings(_)
                        | Awaiting::D5Settings(_)
                        | Awaiting::D5Names(_)
                        | Awaiting::Aquaero4Names(_)
                        | Awaiting::XtSettings(_)
                        | Awaiting::Farbwerk(_)
                        | Awaiting::HighFlow(_)
                        | Awaiting::Volume(_)
                )
            )
        {
            self.problem(message);
        }
        match awaiting {
            Some(Awaiting::Description) => {
                if failure.is_some() {
                    self.list_own_description();
                }
            }
            Some(Awaiting::Volume(query)) => {
                if let Some(message) = failure {
                    self.volume_failure(query, message);
                }
            }
            Some(Awaiting::AquaeroSettings(query)) => {
                if let Some(message) = failure {
                    self.aquaero_failure(query, message);
                }
            }
            Some(Awaiting::D5Settings(query)) => {
                if let Some(message) = failure {
                    self.d5_failure(query, message);
                }
            }
            Some(Awaiting::D5Names(query)) => {
                if let Some(message) = failure {
                    self.d5_names_failure(query, message);
                }
            }
            Some(Awaiting::Aquaero4Names(query)) => {
                if let Some(message) = failure {
                    self.aquaero4_names_failed(query, &message);
                }
            }
            Some(Awaiting::XtSettings(query)) => {
                if let Some(message) = failure {
                    self.xt_failure(query, message);
                }
            }
            Some(Awaiting::Farbwerk(query)) => {
                if let Some(message) = failure {
                    self.farbwerk_failure(query, message);
                }
            }
            Some(Awaiting::HighFlow(query)) => {
                if let Some(message) = failure {
                    self.flow_failure(query, message);
                }
            }
            Some(Awaiting::QuadroNames(query)) => {
                if let Some(message) = failure {
                    self.name_request_failed(query, message);
                }
            }
            Some(Awaiting::Quadro(query)) => {
                if let Some(message) = failure {
                    self.quadro_failed(query, message);
                }
            }
            Some(Awaiting::QuadroFeeds(serial)) => {
                if failure.is_some() {
                    self.quadro_feeds_refused(&serial);
                }
            }
            Some(Awaiting::NameCopy) => {
                if let Some(window) = self.window.upgrade() {
                    let octo = window.global::<Octo>();
                    octo.set_saving_names(false);
                    octo.set_names_restored(failure.is_none());
                }
            }
            Some(Awaiting::Import) => {
                if failure.is_some() {
                    self.refresh_import_offer();
                } else {
                    self.cancel_import();
                }
            }
            Some(Awaiting::Settings) => {
                self.settings_in_flight = self.settings_in_flight.saturating_sub(1);
                if failure.is_some() {
                    self.pending.clear();
                }
                self.flush_settings();
                self.settle_ended_scales(failure.is_some());
                if self.settings_in_flight == 0 {
                    self.shown.clone_from(&self.confirmed);
                    self.refresh_static();
                    self.refresh_import_offer();
                }
            }
            Some(Awaiting::Override(fan)) => {
                if failure.is_some()
                    && let Some(previous) = self.overrides.get_mut(fan)
                {
                    *previous = self
                        .confirmed_overrides
                        .get(fan)
                        .cloned()
                        .unwrap_or_default();
                    self.refresh_override_settings();
                }
            }
            Some(Awaiting::Linked) => {
                if failure.is_none()
                    && let Some(window) = self.window.upgrade()
                {
                    let octo = window.global::<Octo>();
                    octo.set_links_made(octo.get_links_made().wrapping_add(1));
                }
            }
            Some(Awaiting::Name) => {
                self.names_in_flight = self.names_in_flight.saturating_sub(1);
                if self.names_in_flight == 0 {
                    self.names.clone_from(&self.names_confirmed);
                    self.refresh_static();
                    self.refresh_import_offer();
                }
            }
            Some(Awaiting::PageRename) => self.page_rename_answered(failure.is_some()),
            Some(Awaiting::Play) => {
                if failure.is_some() {
                    self.play_refused();
                }
            }
            Some(Awaiting::Query(query)) => {
                if failure.is_some() {
                    self.query_refused(query);
                }
            }
            Some(Awaiting::AccountTest(kind, name)) => {
                if let Some(message) = failure {
                    self.account_test_refused(kind, name, message);
                }
            }
            Some(Awaiting::HomeAssistant) => {
                if failure.is_some() {
                    self.home_assistant_refused();
                }
            }
            Some(Awaiting::Pairing) => self.pairing_settled(),
            Some(Awaiting::OctoChoice) => self.octo_choice_answered(),
            Some(Awaiting::OctoRemoval(serial)) => {
                if failure.is_none() {
                    self.forget_unplugged(&serial);
                }
            }
            Some(Awaiting::Exports) => {
                if failure.is_some() {
                    self.exports_refused();
                }
            }
            Some(Awaiting::LogExport(path)) => {
                if failure.is_none() {
                    self.source_exporting(path);
                }
            }
            Some(Awaiting::Input(id, value)) => {
                if failure.is_none() {
                    self.input_accepted(&id, value);
                }
            }
            Some(Awaiting::Lighting) => {
                if failure.is_some() {
                    self.refresh_led_settings();
                }
            }
            Some(
                Awaiting::OctoBinding(_)
                | Awaiting::OctoQuestion
                | Awaiting::PutBack(..)
                | Awaiting::GlobalProfile(_)
                | Awaiting::Other,
            )
            | None => {}
        }
    }

    pub fn change_settings(&mut self, changes: &[(Setting, i32)]) {
        self.edit_settings(changes, None, None);
    }

    fn queue_settings(&mut self, after: Settings, changes: Vec<SettingChange>) {
        if self.pending.is_empty() {
            self.pending_from.clone_from(&self.shown);
        }
        self.show_settings(after);
        for change in changes {
            match self
                .pending
                .iter_mut()
                .find(|pending| pending.name == change.name)
            {
                Some(pending) => pending.value = change.value,
                None => self.pending.push(change),
            }
        }
        self.refresh_static();
        self.flush_settings();
    }

    fn flush_settings(&mut self) {
        if self.settings_in_flight == 0 {
            self.send_pending();
        }
    }

    fn send_pending(&mut self) {
        if self.pending.is_empty() || self.backend.is_none() {
            return;
        }
        let changes = std::mem::take(&mut self.pending);
        self.settings_in_flight += 1;
        let request = match self.pending_review(&changes) {
            Some(review) => review.unasked(changes),
            None => Request::SetSettings { changes },
        };
        self.send(request, Awaiting::Settings);
    }

    fn pending_review(&self, changes: &[SettingChange]) -> Option<EditReview> {
        let before = self.pending_from.as_ref()?;
        let mut after = before.clone();
        for change in changes {
            after.set(change.name.parse().ok()?, change.value).ok()?;
        }
        Some(EditReview::new(
            self.device.as_ref()?,
            before,
            &after,
            self.names.as_ref()?,
            &self.pump_marks,
            self.latest(),
        ))
    }

    fn set_by_name(&mut self, name: &str, value: i32) {
        match name.parse::<Setting>() {
            Ok(Setting::Mode(fan))
                if matches!(FanMode::try_from(value), Ok(FanMode::Follows(_))) =>
            {
                let Some(settings) = &self.shown else {
                    return;
                };
                let pump =
                    |other| guard::known_or_pump(&self.pump_marks, self.names.as_ref(), other);
                let changes = fans::follow_changes(settings, fan, value, pump);
                self.change_settings(&changes);
            }
            Ok(Setting::StartBoost(fan)) => {
                let Some(settings) = &self.shown else {
                    return;
                };
                let pump =
                    |other| guard::known_or_pump(&self.pump_marks, self.names.as_ref(), other);
                let changes = fans::boost_changes(settings, fan, value, pump);
                self.change_settings(&changes);
            }
            Ok(Setting::CurveTemperature(fan, point)) => {
                let Some(settings) = &self.shown else {
                    return;
                };
                let curve = Self::curve_of(settings, fan);
                let power = curve[point.index()].1;
                let (moved, at) = curve::with_point_at(&curve, point.index(), (value, power));
                let changes = Self::curve_changes(fan, &curve, &moved);
                self.keep_held_point(point.index(), at);
                self.change_settings(&changes);
                self.choose_curve_point(at);
            }
            Ok(Setting::MinimumPower(fan)) => {
                if let Some(settings) = &self.shown {
                    let high = settings.get(Setting::MaximumPower(fan));
                    self.set_limits(fan, value, high);
                }
            }
            Ok(Setting::MaximumPower(fan)) => {
                if let Some(settings) = &self.shown {
                    let low = settings.get(Setting::MinimumPower(fan));
                    self.set_limits(fan, low, value);
                }
            }
            Ok(Setting::ChartMaximumSpeed(fan)) => self.set_chart_top(fan, value),
            Ok(setting) => self.change_settings(&[(setting, value)]),
            Err(error) => self.problem(&error.to_string()),
        }
    }

    fn set_name(&mut self, slot: &str, name: &str) {
        let Ok(slot) = slot.parse::<NameSlot>() else {
            return;
        };
        let name = name.trim();
        let Some(names) = &mut self.names else {
            return;
        };
        if names.get(slot) == name {
            return;
        }
        if let Err(error) = names.set(slot, name) {
            self.problem(&name_error(error));
            return;
        }
        self.names_in_flight += 1;
        self.send(
            Request::SetName {
                slot: slot.to_string(),
                name: name.to_string(),
            },
            Awaiting::Name,
        );
        self.refresh_static();
    }

    fn set_power_range(&mut self, fan: i32, low: i32, high: i32) {
        if let Some(fan) = fan_at(fan) {
            self.set_limits(fan, low, high);
        }
    }

    fn set_limits(&mut self, fan: Fan, low: i32, high: i32) {
        let Some(settings) = &self.shown else {
            return;
        };
        let pump = |other| guard::known_or_pump(&self.pump_marks, self.names.as_ref(), other);
        let changes = fans::limit_changes(settings, fan, (low, high), pump);
        self.change_settings(&changes);
    }

    fn set_controller_speed(&mut self, fan: i32, speed: i32) {
        let Some(fan) = fan_at(fan) else {
            return;
        };
        self.change_settings(&fans::speed_changes(fan, speed));
    }

    fn set_host_source(&mut self, sensor: i32, id: &str) {
        let Ok(sensor) = u8::try_from(sensor) else {
            return;
        };
        let source = (!id.is_empty()).then(|| id.to_string());
        self.names_in_flight += 1;
        self.send(
            Request::SetSoftwareSensor {
                sensor,
                source,
                confirmed: true,
            },
            Awaiting::Name,
        );
    }

    fn set_software_scale(&mut self, sensor: i32, scale: i32, offset: i32) {
        let Ok(sensor) = u8::try_from(sensor) else {
            return;
        };
        self.send(
            Request::SetSoftwareSensorScale {
                sensor,
                scale: f64::from(scale) / 1000.0,
                offset: f64::from(offset) / 1000.0,
                confirmed: true,
            },
            Awaiting::Other,
        );
    }

    fn set_flow_sensor(&mut self, sensor: i32, coolant: i32, fittings: i32) {
        let flow_before = (self.flow_small_fittings, self.flow_other);
        self.flow_small_fittings = fittings == 1;
        let Some(pulses) = flow_pulses(sensor, coolant, fittings) else {
            self.flow_other = true;
            self.refresh_static();
            return;
        };
        self.flow_other = false;
        self.edit_settings(
            &[(Setting::FlowPulsesPerLitre, pulses)],
            Some(flow_before),
            None,
        );
        self.refresh_static();
    }

    fn put_profile_back(&mut self) {
        let (Some(device), Some(notice)) = (&self.device, &self.changed_notice) else {
            return;
        };
        let request =
            coldplate_ipc::octo::put_profile_back(self.protocol, &device.serial, notice, false);
        let sent = Awaiting::PutBack(device.serial.clone(), notice.clone());
        self.send_pending();
        self.send(request, sent);
    }

    fn profile_request(&mut self, profile: i32, switch: bool) {
        let Ok(profile) = u8::try_from(profile) else {
            return;
        };
        let request = if switch {
            Request::SwitchProfile {
                profile,
                alarm_now: false,
                put_back: None,
            }
        } else {
            Request::SaveProfile { profile }
        };
        self.send_pending();
        self.send(request, Awaiting::OctoQuestion);
    }

    fn selected_fan(&self) -> Option<Fan> {
        let window = self.window.upgrade()?;
        fan_at(window.global::<Octo>().get_selected_fan())
    }

    fn curve_of(settings: &Settings, fan: Fan) -> Vec<(i32, i32)> {
        fans::curve_of(settings, fan)
    }

    fn curve_axis(&self, settings: &Settings, fan: Fan) -> (f32, f32) {
        if let Some(axis) = self.held_axis {
            return axis;
        }
        let startup = settings.get(Setting::StartupTemperature(fan));
        let temperatures = Self::curve_of(settings, fan)
            .into_iter()
            .map(|(temperature, _)| temperature)
            .chain([startup]);
        let (mut low, mut high) = (i32::MAX, i32::MIN);
        for temperature in temperatures {
            low = low.min(temperature);
            high = high.max(temperature);
        }
        let low = (low as f32 / 100.0).floor() - 1.0;
        let high = (high as f32 / 100.0).ceil() + 1.0;
        (low, high.max(low + 2.0))
    }

    fn choose_curve_point(&self, index: usize) {
        if let Some(window) = self.window.upgrade() {
            let index = index.min(curve::POINTS - 1) as i32;
            window.global::<Octo>().set_curve_selected(index);
        }
    }

    fn curve_changes(fan: Fan, curve: &[(i32, i32)], wanted: &[(i32, i32)]) -> Vec<(Setting, i32)> {
        fans::curve_changes(fan, curve, wanted)
    }

    fn shown_curve(&self, settings: &Settings, fan: Fan) -> (Vec<(i32, i32)>, i32) {
        let curve = Self::curve_of(settings, fan);
        let startup = settings.get(Setting::StartupTemperature(fan));
        match (self.drag, self.dragged) {
            (Some(Drag::Point(index)), Some(point)) => {
                let (preview, at) = curve::with_point_at(&curve, index, point);
                self.choose_curve_point(at);
                (preview, startup)
            }
            (Some(Drag::Start), Some((temperature, _))) => (curve, temperature),
            _ => (curve, startup),
        }
    }

    fn make_curve(&mut self, from: i32, to: i32, low: i32, high: i32, shape: i32) {
        let Some(fan) = self.selected_fan() else {
            return;
        };
        if to < from {
            return;
        }
        self.change_settings(&fans::made_curve(fan, from, to, low, high, shape));
    }

    fn latest(&self) -> Option<&Status> {
        self.history.back()?.status.as_ref()
    }

    fn host_of(&self, sensor: SoftwareSensor) -> Option<(usize, &HostSensorInfo)> {
        let id = self.host_sources.get(sensor.index())?.as_ref()?;
        self.host_sensors
            .iter()
            .enumerate()
            .find(|(_, host)| &host.id == id)
    }

    fn software_unit(&self, sensor: SoftwareSensor) -> Option<Unit> {
        self.host_of(sensor)
            .map(|(_, host)| host.unit)
            .or_else(|| self.host_units.get(sensor.index()).copied().flatten())
    }

    fn source_unfed(&self, raw: i32) -> bool {
        match usize::try_from(raw) {
            Ok(index @ 5..=20) => SoftwareSensor::new(index - 5)
                .and_then(|sensor| self.host_of(sensor))
                .is_some_and(|(_, host)| !values::fed_in_hundredths(host.unit)),
            _ => false,
        }
    }

    fn software_value(&self, sensor: SoftwareSensor) -> String {
        let index = sensor.index();
        let Some((value, code)) = self.latest().and_then(|status| {
            Some((
                status.software_sensors[index]?,
                status.software_units[index],
            ))
        }) else {
            return NO_VALUE.to_string();
        };
        if values::unit_held(code) == Some(Unit::Celsius) {
            self.device_temperature_text(Some(i32::from(value.0)))
        } else {
            values::held_text(value.0, code)
        }
    }

    fn source_name(&self, names: &Names, raw: i32) -> String {
        match usize::try_from(raw) {
            Ok(index @ 0..=3) => TemperatureSensor::new(index)
                .map(|sensor| names.get(NameSlot::TemperatureSensor(sensor))),
            Ok(4) => Some(names.get(NameSlot::Flow)),
            Ok(index @ 5..=20) => SoftwareSensor::new(index - 5)
                .map(|sensor| names.get(NameSlot::SoftwareSensor(sensor))),
            _ => None,
        }
        .unwrap_or_else(|| {
            if raw == SOURCE_NONE {
                tr("No source")
            } else {
                // i18n: a source of a fan's controller that has no name: {0} is its number
                trf("Source {0}", &[&raw])
            }
        })
    }

    fn source_raw(&self, raw: i32) -> Option<i16> {
        fans::source_reading(self.latest()?, raw)
    }

    fn fallback_now(&self, settings: &Settings, fan: Fan) -> Option<i32> {
        let (leader, mode) = guard::leader(settings, fan)?;
        let source = settings.get(Setting::Source(leader));
        let waits_for_value = matches!(mode, FanMode::TargetTemperature | FanMode::Curve)
            && matches!(source, 0..=3 | 5..=20)
            && self.source_raw(source).is_none()
            && !(leader == fan && self.source_unfed(source));
        waits_for_value.then(|| settings.get(Setting::FallbackPower(leader)))
    }

    fn waiting_power(&self, settings: &Settings, fan: Fan, measured: &FanStatus) -> Option<i32> {
        let get = |setting: Setting| settings.get(setting);
        let source = get(Setting::Source(fan));
        if settings.mode(fan) != FanMode::Curve || !matches!(source, 0..=3 | 5..=20) {
            return None;
        }
        let value = i32::from(self.source_raw(source)?);
        let degrees = |hundredths: i32| hundredths as f32 / 100.0;
        let points: Vec<(f32, f32)> = CurvePoint::all()
            .map(|point| {
                (
                    degrees(get(Setting::CurveTemperature(fan, point))),
                    degrees(get(Setting::CurvePower(fan, point))),
                )
            })
            .collect();
        let neutral = measured.input_offset == 0
            && measured.output_offset == 0
            && measured.output_scale == 1000;
        let waits = neutral
            && measured.controller_centipercent == 0
            && value < get(Setting::StartupTemperature(fan))
            && crate::firmware::on_curve(&points, degrees(value)) > 0.0;
        waits.then(|| {
            if get(Setting::HoldMinimumPower(fan)) == 0 {
                0
            } else {
                get(Setting::MinimumPower(fan))
            }
        })
    }

    fn source_value(&self, raw: i32) -> String {
        match usize::try_from(raw) {
            Ok(index @ 5..=20) => SoftwareSensor::new(index - 5)
                .map_or_else(String::new, |sensor| self.software_value(sensor)),
            Ok(0..=3) => self.device_temperature_text(self.source_raw(raw).map(i32::from)),
            Ok(4) => self
                .flow_reading
                .map_or_else(|| NO_VALUE.to_string(), |flow| self.device_flow_text(flow)),
            _ => String::new(),
        }
    }

    fn refresh_device_problem(&self) {
        if let (Some((reason, kind)), Some(window)) = (&self.device_problem, self.window.upgrade())
        {
            let octo = window.global::<Octo>();
            octo.set_problem(device_problem_text(reason, *kind).into());
            octo.set_access_denied(access_denied(reason));
            octo.set_access_commands(if coldplate_ipc::sandbox::host_closed() {
                coldplate_ipc::udev::commands().into()
            } else {
                SharedString::new()
            });
        }
    }

    fn allow_access(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        if octo.get_allowing_access() {
            return;
        }
        octo.set_allowing_access(true);
        octo.set_access_note(SharedString::new());
        let weak = window.as_weak();
        let sandboxed = std::env::var_os("FLATPAK_ID").is_some();
        std::thread::spawn(move || {
            let outcome = coldplate_ipc::access::allow(sandboxed);
            let _ = weak.upgrade_in_event_loop(move |window| {
                let note = match outcome {
                    Ok(()) => tr(
                        "Access is allowed. If Coldplate does not find the OCTO within a few seconds, \
                         unplug it and plug it in again.",
                    ),
                    Err(coldplate_ipc::access::Refused::NotAllowed) => {
                        tr("The password prompt was closed, or the password was refused. Nothing was changed.")
                    }
                    Err(coldplate_ipc::access::Refused::NoPkexec) => tr(
                        "This system has no pkexec to ask for the password. Install the udev rule as \
                         the README shows.",
                    ),
                    Err(coldplate_ipc::access::Refused::Failed(said)) => {
                        // i18n: {0} is what the system said went wrong
                        trf("Access could not be allowed: {0}", &[&said])
                    }
                };
                let octo = window.global::<Octo>();
                octo.set_allowing_access(false);
                octo.set_access_note(note.into());
            });
        });
    }

    pub fn refresh_static(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();
        self.refresh_missing_feeds();
        self.refresh_device_problem();
        self.refresh_poweradjust_warning();

        let folder = self
            .device
            .as_ref()
            .map(|device| values::device_folder(&device.serial, &self.description));
        let named = match (folder.as_deref(), &self.names) {
            (Some(folder), Some(names)) => Some((folder, names)),
            _ => None,
        };
        let catalogue = values::catalogue(&self.host_sensors, named, &self.host_sources);
        let present: HashSet<&str> = catalogue.iter().map(|info| info.id.as_str()).collect();
        for info in self.catalogue.drain(..) {
            if !present.contains(info.id.as_str()) {
                self.gone.insert(info.id.clone(), info);
            }
        }
        self.catalogue = catalogue;
        self.unlisted = values::unlisted_software_sensors(named, &self.host_sources);
        self.apply_units();
        self.make_starter_page();
        self.refresh_play();
        self.refresh_profiles_page();
        self.refresh_rows();
        self.refresh_quick_view();
        self.refresh_pages();
        self.refresh_lines();
        self.refresh_sources();

        let (Some(device), Some(settings), Some(names)) = (&self.device, &self.shown, &self.names)
        else {
            octo.set_connected(false);
            return;
        };
        octo.set_serial(device.serial.as_str().into());
        octo.set_firmware(device.firmware.to_string().into());
        let known = &coldplate_proto::versions::OCTO;
        octo.set_firmware_tested(if known.knows(device.firmware) {
            "".into()
        } else {
            known.tested_text().into()
        });
        octo.set_hardware(device.hardware.to_string().into());

        let fans: Vec<FanConfig> = Fan::all()
            .map(|fan| {
                let get = |setting: Setting| settings.get(setting);
                let config = fan_controls::octo(settings, fan);
                let source = config.source;
                FanConfig {
                    name: names.get(NameSlot::Fan(fan)).into(),
                    source_name: self.source_name(names, source).into(),
                    source_unfed: self.source_unfed(source),
                    pump: is_pump(
                        self.pump_marks.get(fan.index()).copied().flatten(),
                        &names.get(NameSlot::Fan(fan)),
                    ),
                    can_stop: guard::can_stop(settings, fan),
                    alarm: get(Setting::FanSpeedAlarm(fan)) != 0,
                    speed_choice: fans::speed_choice(settings, fan) as i32,
                    undo: self
                        .fan_undo
                        .as_ref()
                        .is_some_and(|undo| undo.offered(settings, fan)),
                    ..config
                }
            })
            .collect();

        let selected = fan_at(octo.get_selected_fan());
        let follow: Vec<FollowChoice> = Fan::all()
            .filter(|&fan| Some(fan) != selected && settings.mode(fan).controls_itself())
            .map(|fan| FollowChoice {
                mode: i32::from(FanMode::Follows(fan)),
                name: names.get(NameSlot::Fan(fan)).into(),
            })
            .collect();

        octo.set_flow_pulses(settings.get(Setting::FlowPulsesPerLitre));
        let flow = flow_choice(
            settings.get(Setting::FlowPulsesPerLitre),
            self.flow_small_fittings,
            self.flow_other,
        );
        octo.set_flow_sensor(flow.sensor);
        octo.set_flow_coolant(flow.coolant);
        octo.set_flow_fittings(flow.fittings);
        octo.set_flow_minds_fittings(flow.minds_fittings);
        let flow_names = flow_sensor_names();
        if !octo
            .get_flow_sensor_names()
            .iter()
            .eq(flow_names.iter().cloned())
        {
            octo.set_flow_sensor_names(ModelRc::new(VecModel::from(flow_names)));
        }
        octo.set_flow_correction(settings.get(Setting::FlowCorrection));
        octo.set_signal_output(settings.get(Setting::SignalOutput));
        octo.set_flow_limit(settings.get(Setting::FlowAlarmLimit));
        octo.set_flow_alarm(settings.get(Setting::FlowAlarm) != 0);
        octo.set_led_brightness(settings.get(Setting::LedBrightness));
        octo.set_led_strips(settings.get(Setting::LedStripsEnabled) != 0);
        octo.set_active_profile(settings.get(Setting::ActiveProfile));

        sync(&self.models.fans, fans);
        sync(&self.models.follow, follow);
        self.refresh_override_settings();
        self.refresh_rgbpx();
        self.refresh_sensors();
        self.refresh_curve();
        self.refresh_speed_scale();
        octo.set_connected(true);
    }

    fn refresh_sensors(&mut self) {
        let (Some(settings), Some(names)) = (&self.shown, &self.names) else {
            return;
        };
        let status = self.latest();
        let mut sensors = Vec::new();
        let mut sources = Vec::new();
        for sensor in TemperatureSensor::all() {
            let slot = NameSlot::TemperatureSensor(sensor);
            let value = self
                .device_temperature_text(status.and_then(|status| {
                    status.temperatures[sensor.index()].map(|t| i32::from(t.0))
                }));
            sources.push(SourceChoice {
                raw: sensor.index() as i32,
                name: names.get(slot).into(),
                value: value.as_str().into(),
            });
            sensors.push(SensorInfo {
                slot: slot.to_string().into(),
                kind: 0,
                number: sensor.number() as i32,
                name: names.get(slot).into(),
                value: value.into(),
                offset: settings.get(Setting::TemperatureOffset(sensor)),
                alarm: settings.get(Setting::TemperatureAlarm(sensor)) != 0,
                limit: settings.get(Setting::TemperatureAlarmLimit(sensor)),
                ..SensorInfo::default()
            });
        }
        let flow = self.source_value(4);
        if Fan::all().any(|fan| settings.get(Setting::Source(fan)) == 4) {
            sources.push(SourceChoice {
                raw: 4,
                name: names.get(NameSlot::Flow).into(),
                value: flow.as_str().into(),
            });
        }
        sensors.push(SensorInfo {
            slot: NameSlot::Flow.to_string().into(),
            kind: 1,
            number: 1,
            name: names.get(NameSlot::Flow).into(),
            value: flow.into(),
            ..SensorInfo::default()
        });
        for sensor in SoftwareSensor::all() {
            let slot = NameSlot::SoftwareSensor(sensor);
            let value = self.software_value(sensor);
            let host_id = self
                .host_sources
                .get(sensor.index())
                .and_then(Option::as_deref)
                .unwrap_or_default();
            let (host_path, host_missing) = if host_id.is_empty() {
                (String::new(), false)
            } else {
                self.value_path(&Self::host_value_id(host_id))
            };
            let scaling = self
                .host_scaling
                .get(sensor.index())
                .copied()
                .unwrap_or_default();
            if self
                .software_unit(sensor)
                .is_some_and(values::controller_reads)
            {
                sources.push(SourceChoice {
                    raw: 5 + sensor.index() as i32,
                    name: names.get(slot).into(),
                    value: value.as_str().into(),
                });
            }
            sensors.push(SensorInfo {
                slot: slot.to_string().into(),
                kind: 2,
                number: sensor.number() as i32,
                name: names.get(slot).into(),
                value: value.into(),
                host_id: host_id.into(),
                host_path: host_path.into(),
                host_missing,
                scale: thousandths(scaling.scale),
                shift: thousandths(scaling.offset),
                ..SensorInfo::default()
            });
        }
        sync(&self.models.sensors, sensors);
        sync(&self.models.sources, sources);
    }

    pub fn refresh_live(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let octo = window.global::<Octo>();

        self.refresh_audio_levels();
        if let (Some(status), Some(settings)) = (self.latest(), &self.shown) {
            let live: Vec<FanLive> = Fan::all()
                .map(|fan| {
                    let measured = status.fans[fan.index()];
                    let fallback = self.fallback_now(settings, fan);
                    let waiting = self.waiting_power(settings, fan, &measured);
                    FanLive {
                        rpm: i32::from(measured.rpm),
                        output: i32::from(measured.power_centipercent),
                        voltage: i32::from(measured.voltage_centivolts),
                        current: i32::from(measured.current_milliamps),
                        watts: i32::from(measured.power_centiwatts),
                        controller: i32::from(measured.controller_centipercent),
                        source_value: self.source_value(settings.get(Setting::Source(fan))).into(),
                        no_speed: measured.no_speed,
                        boosting: measured.boosting,
                        on_fallback: fallback.is_some(),
                        fallback_power: fallback.unwrap_or_default(),
                        waiting: waiting.is_some(),
                        waiting_power: waiting.unwrap_or_default(),
                        input_offset: i32::from(measured.input_offset),
                        output_offset: i32::from(measured.output_offset),
                        output_scale: i32::from(measured.output_scale),
                    }
                })
                .collect();
            octo.set_supply(format!("{:.2} V", f32::from(status.supply_centivolts) / 100.0).into());
            octo.set_total_power(
                format!("{:.1} W", f32::from(status.total_power_centiwatts) / 100.0).into(),
            );
            sync(&self.models.fans_live, live);
            let state = |now: bool, seen: bool| if now { 2 } else { i32::from(seen) };
            let (now, seen) = (status.alarms_now, status.alarms_seen);
            let mut states: Vec<i32> = (0..4)
                .map(|sensor| state(now.temperature(sensor), seen.temperature(sensor)))
                .collect();
            states.push(state(now.flow(), seen.flow()));
            states.extend((0..8).map(|fan| state(now.fan(fan), seen.fan(fan))));
            sync(&self.models.alarm_states, states);
        }
        self.refresh_sensors();
        self.refresh_strip_rows();
        self.refresh_led_source();
        self.refresh_curve_now();
        self.refresh_history();
        self.refresh_play();
        self.refresh_rule_readings();
        self.refresh_rows();
        self.refresh_quick_view();
        self.refresh_elements();
        self.refresh_other_readings();
    }

    fn set_speed_scale(&mut self, key: &str, action: SpeedScaleAction) {
        if self.speed_scales.values().any(|scale| scale.key == key) {
            self.send(
                Request::SetSpeedScale {
                    key: key.to_string(),
                    action,
                },
                Awaiting::Other,
            );
        }
    }

    fn end_automatic_scale(&mut self, fan: Fan) -> Option<String> {
        let scale = self.speed_scale(&format!("octo/fan{}/speed", fan.number()))?;
        let key = scale.automatic.then(|| scale.key.clone())?;
        self.set_speed_scale(&key, SpeedScaleAction::Manual);
        Some(key)
    }

    fn speed_scale(&self, id: &str) -> Option<&SpeedScale> {
        self.speed_scales.get(id).or_else(|| {
            let (serial, slot) = id.strip_prefix("host/aquaero-usb/")?.split_once('/')?;
            self.speed_scales
                .get(&format!("host/aquaero/{slot}"))
                .filter(|scale| scale.key == format!("host/aquaero/{serial}/{slot}"))
        })
    }

    fn speed_display(&self, id: &str, fallback: i32) -> crate::SpeedDisplay {
        let Some(scale) = self.speed_scale(id) else {
            return crate::SpeedDisplay {
                top: fallback,
                ..Default::default()
            };
        };
        let manual = self.quadro_chart_max(id).unwrap_or(fallback);
        crate::SpeedDisplay {
            key: scale.key.as_str().into(),
            automatic: scale.automatic,
            peak: scale.peak as i32,
            top: scale.effective(manual),
        }
    }

    fn refresh_speed_scale(&mut self) {
        let (Some(window), Some(fan), Some(settings)) =
            (self.window.upgrade(), self.selected_fan(), &self.shown)
        else {
            return;
        };
        let scale = self.speed_display(
            &format!("octo/fan{}/speed", fan.number()),
            settings.get(Setting::ChartMaximumSpeed(fan)),
        );
        let top = scale.top;
        window.global::<Octo>().set_speed_scale(scale);
        if Some((fan, top)) != self.history_drawn_for {
            self.refresh_history();
        }
    }

    fn refresh_history(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let (width, height) = self.history_plot;
        let Some(fan) = self.selected_fan() else {
            return;
        };
        if width < 2.0 || height < 2.0 || self.shown.is_none() {
            return;
        }
        let scale = window.global::<Octo>().get_speed_scale().top;
        self.history_drawn_for = Some((fan, scale));
        let measured = self.history.iter().rev().map(|moment| {
            let fan = moment.status.as_ref().map(|now| &now.fans[fan.index()]);
            let speed = fan.map(|fan| f32::from(fan.rpm));
            let current = fan.map(|fan| f32::from(fan.current_milliamps));
            (moment.time, [speed, current])
        });
        let chart = channel_history::fan_chart(
            &self.models.fan_history_ticks,
            self.history_plot,
            measured,
            [scale.max(1) as f32, CURRENT_TOP],
        );
        window.global::<Octo>().set_fan_history(chart);
    }

    fn refresh_curve(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let (Some(fan), Some(settings)) = (self.selected_fan(), &self.shown) else {
            return;
        };
        let octo = window.global::<Octo>();
        let (curve, startup) = self.shown_curve(settings, fan);
        let (low, high) = self.curve_axis(settings, fan);
        let along = |temperature: i32| (temperature as f32 / 100.0 - low) / (high - low);
        let points: Vec<(f32, f32)> = curve
            .iter()
            .map(|&(temperature, power)| {
                (along(temperature), 1.0 - power as f32 / 100.0 / CURVE_TOP)
            })
            .collect();

        let (width, height) = self.curve_plot;
        if width >= 2.0 && height >= 2.0 {
            let (area, line) = chart::curve(&points, width, height);
            octo.set_curve(ChartData {
                area: area.into(),
                line: line.into(),
                line2: SharedString::new(),
                width,
                height,
                pan_max: 0.0,
            });
        }
        octo.set_curve_start(along(startup));
        sync(
            &self.models.curve_points,
            points.iter().map(|&(x, y)| PlotPoint { x, y }).collect(),
        );
        let (shown_low, shown_high) =
            if self.play.ui.temperature == settings::TemperatureUnit::Fahrenheit {
                (low * 1.8 + 32.0, high * 1.8 + 32.0)
            } else {
                (low, high)
            };
        sync(
            &self.models.curve_x_ticks,
            chart::tick_values(shown_low, shown_high, 40)
                .into_iter()
                .map(|value| AxisTick {
                    position: (value - shown_low) / (shown_high - shown_low),
                    text: format!("{value:.0}").into(),
                })
                .collect(),
        );
        sync(
            &self.models.curve_temperatures,
            curve.iter().map(|point| point.0).collect(),
        );
        sync(
            &self.models.curve_powers,
            curve.iter().map(|point| point.1).collect(),
        );
        self.refresh_curve_now();
    }

    fn refresh_curve_now(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let (Some(fan), Some(settings)) = (self.selected_fan(), &self.shown) else {
            return;
        };
        let (low, high) = self.curve_axis(settings, fan);
        let now = self
            .source_raw(settings.get(Setting::Source(fan)))
            .map_or(-1.0, |value| {
                (f32::from(value) / 100.0 - low) / (high - low)
            });
        window.global::<Octo>().set_curve_now(now);
    }

    fn refresh_profiles(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let profiles = self
            .profiles_saved
            .iter()
            .enumerate()
            .map(|(index, saved)| ProfileInfo {
                // i18n: when a profile of the device was last saved: not yet
                saved: saved.map_or_else(|| tr("never"), time_text).into(),
                name: self.profile_name(index as u8 + 1).into(),
                named: !self.own_profile_name(index as u8 + 1).is_empty(),
            })
            .collect();
        sync(&self.models.profiles, profiles);
        window
            .global::<Octo>()
            .set_profile_modified(!self.profile_matches);
        window.global::<Octo>().set_replaced_profile(
            self.replaced
                .as_ref()
                .map_or(0, |replaced| i32::from(replaced.profile)),
        );
    }
}

impl Controller {
    pub(crate) fn own_profile_name(&self, profile: u8) -> &str {
        self.profile_names
            .get(usize::from(profile).wrapping_sub(1))
            .map_or("", String::as_str)
    }

    pub(crate) fn profile_name(&self, profile: u8) -> String {
        match self.own_profile_name(profile) {
            // i18n: {0} is the number of a profile, 1 to 4
            "" => trf("Profile {0}", &[&profile]),
            name => name.to_string(),
        }
    }
}

struct FlowChoice {
    sensor: i32,
    coolant: i32,
    fittings: i32,
    minds_fittings: bool,
}

fn flow_sensor_names() -> Vec<SharedString> {
    FlowSensorType::ALL
        .iter()
        .map(|sensor| SharedString::from(sensor.name()))
        // i18n: the last choice of flow sensors: one whose pulses per litre are typed in
        .chain([SharedString::from(trc("flow sensor", "Other"))])
        .collect()
}

fn flow_choice(pulses: i32, small_fittings: bool, other: bool) -> FlowChoice {
    let found = u16::try_from(pulses)
        .ok()
        .and_then(|pulses| FlowSensorChoice::from_pulses(pulses, small_fittings))
        .filter(|_| !other);
    let position = |found: Option<usize>| found.unwrap_or_default() as i32;
    match found {
        Some(choice) => FlowChoice {
            sensor: position(FlowSensorType::ALL.iter().position(|s| *s == choice.sensor)),
            coolant: position(Coolant::ALL.iter().position(|c| *c == choice.coolant)),
            fittings: i32::from(choice.small_fittings),
            minds_fittings: choice.sensor.minds_fittings(),
        },
        None => FlowChoice {
            sensor: FlowSensorType::ALL.len() as i32,
            coolant: 1,
            fittings: i32::from(small_fittings),
            minds_fittings: false,
        },
    }
}

fn flow_pulses(sensor: i32, coolant: i32, fittings: i32) -> Option<i32> {
    let sensor = *FlowSensorType::ALL.get(usize::try_from(sensor).ok()?)?;
    let coolant = usize::try_from(coolant)
        .ok()
        .and_then(|index| Coolant::ALL.get(index).copied())
        .unwrap_or(Coolant::Water);
    let choice = FlowSensorChoice {
        sensor,
        coolant,
        small_fittings: fittings == 1,
    };
    Some(i32::from(choice.pulses()))
}

fn version_numbers(version: &str) -> Vec<u32> {
    version
        .split('.')
        .map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().unwrap_or(0)
        })
        .collect()
}

fn access_denied(reason: &str) -> bool {
    reason.contains("ermission denied")
}

fn device_problem_text(reason: &str, kind: ProblemKind) -> String {
    match kind {
        ProblemKind::UpdateMode => {
            return tr("This OCTO reports firmware version 1.\n\
                 Coldplate sends nothing to a device below firmware 1000. It only listens to this one and \
                 does not control its fans or pump: check that they run. Coldplate does not update firmware.");
        }
        ProblemKind::NotAVersion { firmware } => {
            // i18n: {0} is the number the device reports as its firmware version
            return trf(
                "This OCTO reports firmware version {0}.\n\
                 Coldplate sends nothing to a device below firmware 1000. It only listens to this one until \
                 that changes, and does not control its fans or pump: check that they run.",
                &[&firmware],
            );
        }
        ProblemKind::Silent => {
            return tr(
                "An OCTO is plugged in but sends no status reports. Coldplate sends it nothing until it does.",
            );
        }
        ProblemKind::ShortStatus {
            len,
            firmware: Some(firmware),
        } => {
            // i18n: {0} is a number of bytes, {1} the firmware version the device reports; coldplatectl probe is a command, keep it as it is
            return trf(
                "This OCTO's status report has {0} bytes (firmware {1}). Coldplate reads the 327-byte report \
                 of firmware 1020 and 1021, so it sends this OCTO nothing.\n\
                 coldplatectl probe shows what it sends.",
                &[&len, &firmware],
            );
        }
        ProblemKind::ShortStatus {
            len,
            firmware: None,
        } => {
            // i18n: {0} is a number of bytes; coldplatectl probe is a command, keep it as it is
            return trf(
                "This OCTO's status report has {0} bytes. Coldplate reads the 327-byte report of firmware \
                 1020 and 1021, so it sends this OCTO nothing.\n\
                 coldplatectl probe shows what it sends.",
                &[&len],
            );
        }
        ProblemKind::NoHidInterface { product } => {
            // i18n: {0} is a USB ID such as 0c70:f011; coldplatectl probe is a command, keep it as it is
            return trf(
                "A device from Aqua Computer is plugged in (USB ID {0}) but shows no HID interface, so \
                 Coldplate cannot talk to it. coldplatectl probe says more.",
                &[&format!("0c70:{product:04x}")],
            );
        }
        ProblemKind::Other => {}
    }
    if access_denied(reason) && coldplate_ipc::sandbox::host_closed() {
        tr(
            "An OCTO is plugged in, but this user is not allowed to open it.\n\
             The udev rule that comes with Coldplate allows it, but from this Flatpak Coldplate cannot \
             install it itself. Run these commands in a terminal, then unplug the OCTO and plug it in again.",
        )
    } else if access_denied(reason) {
        tr(
            "An OCTO is plugged in, but this user is not allowed to open it.\n\
             Allow access installs the udev rule that comes with Coldplate; it asks for an administrator password once.",
        )
    } else if reason == "none is connected" {
        tr("No OCTO is connected.")
    } else {
        // i18n: {0} is the reason as the service or the system gives it
        trf("No OCTO can be used right now: {0}.", &[&reason])
    }
}

fn name_error(error: NameError) -> String {
    // i18n: {0} is what is wrong with the name, {n} a number of characters
    trn(
        "{0}. A name on the device holds up to {n} plain character without accents.",
        "{0}. A name on the device holds up to {n} plain characters without accents.",
        MAX_NAME_LEN,
        &[&error],
    )
}

fn fan_at(index: i32) -> Option<Fan> {
    Fan::new(usize::try_from(index).ok()?)
}

fn moment(sample: coldplate_ipc::Sample) -> Moment {
    let mut status = sample
        .report
        .as_deref()
        .and_then(|report| Status::parse(&hex::decode(report)?).ok());
    if let Some(status) = &mut status {
        values::settle_units(status, &sample);
    }
    Moment {
        time: sample.time,
        status,
        host: sample.host,
        fine: sample.fine,
    }
}

fn thousandths(value: f64) -> i32 {
    (value * 1000.0)
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

pub fn clip_text(text: &str, length: i32) -> String {
    text.chars()
        .take(usize::try_from(length).unwrap_or_default())
        .collect()
}

pub(crate) const WEEKDAYS: [&str; 7] = [
    // i18n: a day of the week, as a date names it
    tr_later("Monday"),
    // i18n: a day of the week, as a date names it
    tr_later("Tuesday"),
    // i18n: a day of the week, as a date names it
    tr_later("Wednesday"),
    // i18n: a day of the week, as a date names it
    tr_later("Thursday"),
    // i18n: a day of the week, as a date names it
    tr_later("Friday"),
    // i18n: a day of the week, as a date names it
    tr_later("Saturday"),
    // i18n: a day of the week, as a date names it
    tr_later("Sunday"),
];

const MONTHS: [&str; 12] = [
    // i18n: a month, as a date names it
    tr_later("January"),
    // i18n: a month, as a date names it
    tr_later("February"),
    // i18n: a month, as a date names it
    tr_later("March"),
    // i18n: a month, as a date names it
    tr_later("April"),
    // i18n: a month, as a date names it
    tr_later("May"),
    // i18n: a month, as a date names it
    tr_later("June"),
    // i18n: a month, as a date names it
    tr_later("July"),
    // i18n: a month, as a date names it
    tr_later("August"),
    // i18n: a month, as a date names it
    tr_later("September"),
    // i18n: a month, as a date names it
    tr_later("October"),
    // i18n: a month, as a date names it
    tr_later("November"),
    // i18n: a month, as a date names it
    tr_later("December"),
];

pub(crate) fn time_text(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map_or_else(String::new, |time| {
            moment_text(&time.with_timezone(&chrono::Local))
        })
}

fn moment_text<Tz: chrono::TimeZone>(time: &chrono::DateTime<Tz>) -> String
where
    Tz::Offset: std::fmt::Display,
{
    use chrono::{Datelike as _, Timelike as _};

    let weekday = tr_static(WEEKDAYS[time.weekday().num_days_from_monday() as usize]);
    let month = tr_static(MONTHS[time.month0() as usize]);
    let clock = time.format("%-I:%M");
    let twelve = if time.hour() < 12 {
        // i18n: a time of day before noon by the clock of twelve hours: {0} is the hour and the minutes ("3:04")
        trf("{0} AM", &[&clock])
    } else {
        // i18n: a time of day from noon on by the clock of twelve hours: {0} is the hour and the minutes ("3:04")
        trf("{0} PM", &[&clock])
    };
    // i18n: a day with its time of day, as in "Wednesday, November 25, 2026 3:04 PM":
    // i18n: {0} is the day of the week, {1} the month, {2} the day of the month, {3} the year.
    // i18n: {4} is the time of day by the clock of twelve hours ("3:04 PM"). There is a {5} too,
    // i18n: the same time by the clock of twenty-four ("15:04"): use the one the language writes.
    trf(
        "{0}, {1} {2}, {3} {4}",
        &[
            &weekday,
            &month,
            &time.day(),
            &time.year(),
            &twelve,
            &time.format("%H:%M"),
        ],
    )
}

fn history_step(span: usize) -> usize {
    [1, 2, 5, 10, 25, 50]
        .into_iter()
        .find(|step| span <= step * 9)
        .unwrap_or(100)
}

fn history_ticks(span: usize, step: usize) -> Vec<AxisTick> {
    (step..=span)
        .step_by(step)
        .map(|seconds| AxisTick {
            position: 1.0 - seconds as f32 / span as f32,
            text: if span < 60 {
                trf("{0} s", &[&format!("-{seconds}")])
            } else {
                format!("-{:02}:{:02}", seconds / 60, seconds % 60)
            }
            .into(),
        })
        .collect()
}
