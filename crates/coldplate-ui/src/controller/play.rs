use std::rc::Rc;

use coldplate_ipc::graph::{
    Block, COMMENT_HEIGHTS, COMMENT_WIDTHS, Graph, Group, Input, Kind, LONGEST_DELAY, LONGEST_SPAN,
    Missing, Rounding,
};
use coldplate_ipc::i18n::{fill, tr, tr_later, tr_static, trc, trc_static, trf};
use coldplate_ipc::play::{MOST_DATA, MOST_DECIMALS};
use coldplate_ipc::pumps::{Automated, Marks, Worked};
use coldplate_ipc::{
    AccountKind, Accounts, Action, Category, ControlKind, Deed, GlobalProfileStatus,
    GlobalProfiles, Hotkey, InputControl, InputValue, OutputAction, Payload, Power, Press, Request,
    ServiceSettings, Unit, VirtualSensor,
};
use coldplate_proto::octo::{Fan, NameSlot};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::data::Deletion;
use super::forms::{Before, LONGEST_COMMAND, new_id, wider_than_before};
use super::glyphs::glyph;
use super::props::{
    WIDE, button_row, buttons_row, chart_row, choice_row, decimal_row, decimal_text, heading_row,
    icon_chosen, icon_panel, icon_row, icon_steps, long_text_row, note_row, picked_row, picker_row,
    sound_row, source_row, splice_props, strict_row, switch_row, table_row, text_row, with_slider,
};
use super::settings::{HotkeyDraft, UiSettings};
use super::times::{RUN_AFTER, RUN_AGAIN, RUN_LIMIT, time_row, unnamed};
use super::{Awaiting, Controller, sync, sync_props};
use crate::pages::palette::Colour;
use crate::pages::{page_import, sensor_import};
use crate::{
    App, BlockKindRow, BlockRow, ControlCard, DeedTile, HotkeyCard, ItemRow, Play, PortRow,
    ProfileRow, PropRow, RuleCard, WireRow,
};

const BLOCK_WIDTH: f32 = 180.0;
const HEAD: f32 = 26.0;
const ROW: f32 = 20.0;
const FOOT: f32 = 6.0;
const GRID: f32 = 5.0;

const MOST_CONTROLS: usize = 16;

const SENSOR_MARK: &str = "virtual-sensor";
const ACTION_MARK: &str = "output-action";
const INPUT_MARK: &str = "input-value";
const INPUT_RANGE: (f64, f64) = (-1.0e6, 1.0e6);
const SLIDER_STEPS: f64 = 1.0e6;
const FIRST_REPEAT: u32 = 60;
const FALLBACK_SLIDER: f64 = 120.0;

fn named_aquaero(info: &coldplate_ipc::values::ValueInfo) -> bool {
    super::aquaero::slot(&info.id)
        .and_then(coldplate_engine::aquaero::label)
        .is_some_and(|original| original != info.name)
}

fn sound_names() -> [&'static str; 13] {
    [
        // i18n: the first choice of the sound an output action plays
        tr_static("No sound"),
        // i18n: the name of a sound: the usual one
        tr_static("Default"),
        // i18n: the name of a sound of the desktop's sound theme
        tr_static("Beep (system)"),
        // i18n: the name of a sound of the desktop's sound theme
        tr_static("Exclamation (system)"),
        // i18n: the name of a sound of the desktop's sound theme
        tr_static("Question (system)"),
        // i18n: the name of a sound of the desktop's sound theme
        tr_static("Asterisk (system)"),
        // i18n: the name of a sound of the desktop's sound theme
        tr_static("Information (system)"),
        // i18n: the name of a sound
        trc_static("sound", "Success"),
        // i18n: the name of a sound
        trc_static("sound", "Warning"),
        // i18n: the name of a sound
        tr_static("Alarm"),
        // i18n: the name of a sound
        tr_static("Notification 1"),
        // i18n: the name of a sound
        tr_static("Notification 2"),
        // i18n: the name of a sound
        tr_static("Notification 3"),
    ]
}

fn sound_place(sound: &str) -> usize {
    coldplate_engine::sounds::NAMES
        .iter()
        .position(|name| *name == coldplate_engine::sounds::current(sound))
        .unwrap_or(usize::MAX)
}

pub(super) fn outline(icon: &str) -> &'static str {
    if icon.is_empty() {
        ""
    } else {
        crate::pages::icons::commands(icon)
    }
}

type Outputs = Vec<Option<f32>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tested {
    Sending,
    Sent,
    Failed(String),
}

impl Tested {
    pub(super) fn text(&self) -> String {
        match self {
            // i18n: the test of an account is on its way
            Self::Sending => tr("Sending…"),
            // i18n: the server took the test of an account
            Self::Sent => tr("Sent."),
            // i18n: the test of an account did not go out; {0} says why
            Self::Failed(problem) => trf("Not sent: {0}", &[problem]),
        }
    }
}

#[derive(Default)]
struct Confirmed {
    inputs: Vec<InputValue>,
    sensors: Vec<VirtualSensor>,
    actions: Vec<OutputAction>,
    profiles: GlobalProfiles,
    hotkeys: Vec<Hotkey>,
    service: ServiceSettings,
    accounts: Accounts,
}

pub(super) struct PlayState {
    pub(super) inputs: Vec<InputValue>,
    pub(super) sensors: Vec<VirtualSensor>,
    pub(super) actions: Vec<OutputAction>,
    pub(super) profiles: GlobalProfiles,
    pub(super) profile_colour: Option<Colour>,
    pub(super) active_profile: u8,
    pub(super) profile_status: Option<GlobalProfileStatus>,
    pub(super) hotkeys: Vec<Hotkey>,
    pub(super) hotkeys_bound: bool,
    pub(super) rules_met: Vec<Option<bool>>,
    pub(super) service: ServiceSettings,
    pub(super) shutdowns: Vec<u64>,
    pub(super) accounts: Accounts,
    pub(super) account_tests: std::collections::HashMap<(AccountKind, String), Tested>,
    confirmed: Confirmed,
    fired: Vec<Option<u64>>,
    waiting: Vec<Option<String>>,
    block_values: (Vec<Outputs>, Vec<Outputs>),
    pub(super) selected_block: Option<u32>,
    pub(super) chose_no_block: bool,
    pub(super) forms_opened: u64,
    pub(super) form: Option<Before>,
    pub(super) left_actions: Vec<Action>,
    pub(super) unchosen: bool,
    pub(super) ui: UiSettings,
    pub(super) ui_path: Option<std::path::PathBuf>,

    input_rows: Rc<VecModel<ItemRow>>,
    sensor_rows: Rc<VecModel<ItemRow>>,
    action_rows: Rc<VecModel<ItemRow>>,
    blocks: Rc<VecModel<BlockRow>>,
    wires: Rc<VecModel<WireRow>>,
    block_settings: Rc<VecModel<PropRow>>,
    input_settings: Rc<VecModel<PropRow>>,
    input_cards: Rc<VecModel<ControlCard>>,
    card_rows: Vec<Rc<VecModel<PropRow>>>,
    pub(super) profile_rows: Rc<VecModel<ProfileRow>>,
    pub(super) profile_settings: Rc<VecModel<PropRow>>,
    pub(super) rule_settings: Rc<VecModel<PropRow>>,
    pub(super) hotkey_settings: Rc<VecModel<PropRow>>,
    pub(super) profile_deeds: Rc<VecModel<DeedTile>>,
    pub(super) deed_choices: Rc<VecModel<DeedTile>>,
    pub(super) deeds_listed: Vec<Deed>,
    pub(super) rule_cards: Rc<VecModel<RuleCard>>,
    pub(super) condition_rows: Vec<Vec<Rc<VecModel<PropRow>>>>,
    pub(super) hotkey_cards: Rc<VecModel<HotkeyCard>>,
    pub(super) hotkey_form: Rc<VecModel<PropRow>>,
    pub(super) hotkey_draft: Option<HotkeyDraft>,
    pub(super) app_settings: Rc<VecModel<PropRow>>,
    pub(super) service_settings: Rc<VecModel<PropRow>>,
    pub(super) guard_settings: Rc<VecModel<PropRow>>,
    pub(super) module_settings: Rc<VecModel<PropRow>>,
    pub(super) monitor_settings: Rc<VecModel<PropRow>>,
    pub(super) web_settings: Rc<VecModel<PropRow>>,
    pub(super) web_shown: super::web::WebShown,
    pub(super) home_assistant_settings: Rc<VecModel<PropRow>>,
    pub(super) home_assistant: super::home_assistant::HomeAssistantShown,
    pub(super) account_settings: Rc<VecModel<PropRow>>,
}

pub(super) fn rgb(colour: u32) -> slint::Color {
    color(Colour::rgb(colour))
}

fn color(colour: Colour) -> slint::Color {
    slint::Color::from_argb_u8(colour.alpha(), colour.red(), colour.green(), colour.blue())
}

fn powers_offered(now: Power) -> Vec<Power> {
    let mut offered = vec![Power::ShutDown, Power::Restart];
    if !offered.contains(&now) {
        offered.push(now);
    }
    offered
}

fn power_name(power: Power) -> &'static str {
    match power {
        Power::ShutDown => tr_static("Shut down"),
        Power::Restart => tr_static("Restart"),
        Power::Suspend => tr_static("Suspend"),
        Power::Hibernate => tr_static("Hibernate"),
    }
}

fn kind_colour(kind: &Kind) -> Colour {
    Colour::rgb(match kind {
        Kind::Source { .. } | Kind::Process { .. } => 0x1F_7A72,
        Kind::Constant { .. } | Kind::Random { .. } => 0x4A_5A6B,
        Kind::Ramp
        | Kind::Triangle
        | Kind::Square
        | Kind::Sawtooth
        | Kind::Sine
        | Kind::Counter => 0x8A_6A1F,
        Kind::Comment { .. } => 0x33_3F4C,
        Kind::Add
        | Kind::Subtract
        | Kind::Multiply
        | Kind::Divide
        | Kind::Smaller
        | Kind::Larger
        | Kind::Mean => 0x2F_6C9E,
        Kind::Round { .. }
        | Kind::Table { .. }
        | Kind::Logarithm
        | Kind::Power
        | Kind::Sin
        | Kind::Cos
        | Kind::Tan
        | Kind::SquareRoot => 0x5B_5FA8,
        Kind::Peak { .. }
        | Kind::Lowest { .. }
        | Kind::Average { .. }
        | Kind::LowPass { .. }
        | Kind::Trend { .. }
        | Kind::Limit { .. }
        | Kind::Rate { .. } => 0x7D_4F9A,
        Kind::Less
        | Kind::LessOrEqual
        | Kind::Equal
        | Kind::GreaterOrEqual
        | Kind::Greater
        | Kind::NotEqual
        | Kind::Hysteresis { .. }
        | Kind::And
        | Kind::Or
        | Kind::Not
        | Kind::Switch => 0x4E_8A4A,
        Kind::Memory
        | Kind::Trigger
        | Kind::Storage
        | Kind::OnDelay { .. }
        | Kind::OffDelay { .. } => 0xA8_5A48,
        Kind::Out => 0x2A_9D8F,
    })
}

fn number_text(value: f64) -> String {
    if !value.is_finite() {
        "- - -".to_string()
    } else if (value - value.round()).abs() < 1e-9 && value.abs() < 1e12 {
        format!("{value:.0}")
    } else {
        format!("{value:.2}")
    }
}

fn block_size(block: &Block) -> (f32, f32) {
    match &block.kind {
        Kind::Comment { width, height, .. } => (
            width.clamp(COMMENT_WIDTHS.0, COMMENT_WIDTHS.1),
            height.clamp(COMMENT_HEIGHTS.0, COMMENT_HEIGHTS.1),
        ),
        kind => (
            BLOCK_WIDTH,
            HEAD + ROW * kind.ports().len().max(1) as f32 + FOOT,
        ),
    }
}

fn port_place(block: &Block, port: usize) -> (f32, f32) {
    (block.x, block.y + HEAD + ROW * port as f32 + ROW / 2.0)
}

fn output_place(block: &Block) -> (f32, f32) {
    let rows = block.kind.ports().len().max(1) as f32;
    (
        block.x + block_size(block).0,
        block.y + HEAD + (rows - 1.0) * ROW / 2.0 + ROW / 2.0,
    )
}

impl PlayState {
    pub(super) fn confirmed_worked(&self) -> Worked<'_> {
        Worked {
            sensors: &self.confirmed.sensors,
            actions: &self.confirmed.actions,
        }
    }

    pub(super) fn hotkey_saved(&self, index: usize) -> bool {
        self.confirmed.hotkeys.get(index) == self.hotkeys.get(index)
    }

    pub(super) fn install(play: &Play, folder: Option<std::path::PathBuf>) -> Self {
        let ui_path = folder.map(|folder| folder.join("ui.json"));
        let ui = ui_path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let state = Self {
            inputs: Vec::new(),
            sensors: Vec::new(),
            actions: Vec::new(),
            profiles: GlobalProfiles::default(),
            profile_colour: None,
            active_profile: 0,
            profile_status: None,
            hotkeys: Vec::new(),
            hotkeys_bound: false,
            rules_met: Vec::new(),
            service: ServiceSettings::default(),
            shutdowns: Vec::new(),
            accounts: Accounts::default(),
            account_tests: std::collections::HashMap::new(),
            confirmed: Confirmed::default(),
            fired: Vec::new(),
            waiting: Vec::new(),
            block_values: (Vec::new(), Vec::new()),
            selected_block: None,
            chose_no_block: false,
            forms_opened: 0,
            form: None,
            left_actions: Vec::new(),
            unchosen: false,
            ui,
            ui_path,
            input_rows: Rc::default(),
            sensor_rows: Rc::default(),
            action_rows: Rc::default(),
            blocks: Rc::default(),
            wires: Rc::default(),
            block_settings: Rc::default(),
            input_settings: Rc::default(),
            input_cards: Rc::default(),
            card_rows: Vec::new(),
            profile_rows: Rc::default(),
            profile_settings: Rc::default(),
            rule_settings: Rc::default(),
            hotkey_settings: Rc::default(),
            profile_deeds: Rc::default(),
            deed_choices: Rc::default(),
            deeds_listed: Vec::new(),
            rule_cards: Rc::default(),
            condition_rows: Vec::new(),
            hotkey_cards: Rc::default(),
            hotkey_form: Rc::default(),
            hotkey_draft: None,
            app_settings: Rc::default(),
            service_settings: Rc::default(),
            guard_settings: Rc::default(),
            module_settings: Rc::default(),
            monitor_settings: Rc::default(),
            web_settings: Rc::default(),
            web_shown: super::web::WebShown::default(),
            home_assistant_settings: Rc::default(),
            home_assistant: super::home_assistant::HomeAssistantShown::default(),
            account_settings: Rc::default(),
        };
        play.set_inputs(ModelRc::from(state.input_rows.clone()));
        play.set_sensors(ModelRc::from(state.sensor_rows.clone()));
        play.set_actions(ModelRc::from(state.action_rows.clone()));
        play.set_blocks(ModelRc::from(state.blocks.clone()));
        play.set_wires(ModelRc::from(state.wires.clone()));
        play.set_block_settings(ModelRc::from(state.block_settings.clone()));
        play.set_input_cards(ModelRc::from(state.input_cards.clone()));
        play.set_input_settings(ModelRc::from(state.input_settings.clone()));
        play.set_profiles(ModelRc::from(state.profile_rows.clone()));
        play.set_profile_settings(ModelRc::from(state.profile_settings.clone()));
        play.set_rule_settings(ModelRc::from(state.rule_settings.clone()));
        play.set_hotkey_settings(ModelRc::from(state.hotkey_settings.clone()));
        play.set_profile_deeds(ModelRc::from(state.profile_deeds.clone()));
        play.set_deed_choices(ModelRc::from(state.deed_choices.clone()));
        play.set_rules(ModelRc::from(state.rule_cards.clone()));
        play.set_hotkeys(ModelRc::from(state.hotkey_cards.clone()));
        play.set_hotkey_form(ModelRc::from(state.hotkey_form.clone()));
        play.set_app_settings(ModelRc::from(state.app_settings.clone()));
        play.set_service_settings(ModelRc::from(state.service_settings.clone()));
        play.set_guard_settings(ModelRc::from(state.guard_settings.clone()));
        play.set_module_settings(ModelRc::from(state.module_settings.clone()));
        play.set_monitor_settings(ModelRc::from(state.monitor_settings.clone()));
        play.set_web_settings(ModelRc::from(state.web_settings.clone()));
        play.set_home_assistant_settings(ModelRc::from(state.home_assistant_settings.clone()));
        play.set_account_settings(ModelRc::from(state.account_settings.clone()));
        play.set_block_kinds(block_kinds());
        let (cells, lines) = icon_panel();
        let (back, on) = icon_steps(&cells);
        play.set_icon_back(ModelRc::new(VecModel::from(back)));
        play.set_icon_on(ModelRc::new(VecModel::from(on)));
        play.set_icon_cells(ModelRc::new(VecModel::from(cells)));
        play.set_icon_lines(ModelRc::new(VecModel::from(lines)));
        state
    }
}

fn block_kinds() -> ModelRc<BlockKindRow> {
    let mut group = None;
    let kinds: Vec<BlockKindRow> = Kind::catalogue()
        .iter()
        .map(|kind| {
            let heading = (group != Some(kind.group())).then(|| kind.group().name());
            group = Some(kind.group());
            BlockKindRow {
                group: heading.unwrap_or("").into(),
                place: Group::LISTED
                    .iter()
                    .position(|group| *group == kind.group())
                    .unwrap_or(0) as i32,
                symbol: kind.symbol().into(),
                glyph: glyph(kind).into(),
                title: kind.title().into(),
                description: kind.description().into(),
                colour: color(kind_colour(kind)),
            }
        })
        .collect();
    debug_assert_eq!(Group::LISTED.len(), 4);
    ModelRc::from(Rc::new(VecModel::from(kinds)))
}

impl Controller {
    pub(super) fn refresh_block_kinds(&self) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_block_kinds(block_kinds());
        }
    }

    fn play_global(&self) -> Option<crate::AppWindow> {
        self.window.upgrade()
    }

    fn selected_index(&self, get: impl Fn(&Play) -> i32, count: usize) -> Option<usize> {
        let window = self.window.upgrade()?;
        usize::try_from(get(&window.global::<Play>()))
            .ok()
            .filter(|index| *index < count)
    }

    pub(super) fn selected_input(&self) -> Option<usize> {
        self.selected_index(|play| play.get_selected_input(), self.play.inputs.len())
    }

    pub(super) fn selected_sensor(&self) -> Option<usize> {
        self.selected_index(|play| play.get_selected_sensor(), self.play.sensors.len())
    }

    pub(super) fn selected_action(&self) -> Option<usize> {
        self.selected_index(|play| play.get_selected_action(), self.play.actions.len())
    }

    pub(super) fn editing_actions(&self) -> bool {
        self.window
            .upgrade()
            .is_some_and(|window| window.global::<Play>().get_editing() == 2)
    }

    pub(super) fn graph(&self) -> Option<&Graph> {
        if self.editing_actions() {
            self.selected_action()
                .map(|index| &self.play.actions[index].graph)
        } else {
            self.selected_sensor()
                .map(|index| &self.play.sensors[index].graph)
        }
    }

    fn graph_name(&self) -> &str {
        if self.editing_actions() {
            self.selected_action()
                .map_or("", |index| &self.play.actions[index].name)
        } else {
            self.selected_sensor()
                .map_or("", |index| &self.play.sensors[index].name)
        }
    }

    pub(super) fn graph_mut(&mut self) -> Option<&mut Graph> {
        if self.editing_actions() {
            let index = self.selected_action()?;
            Some(&mut self.play.actions[index].graph)
        } else {
            let index = self.selected_sensor()?;
            Some(&mut self.play.sensors[index].graph)
        }
    }

    fn graph_values(&self) -> &[Option<f32>] {
        let (values, index) = if self.editing_actions() {
            (&self.play.block_values.1, self.selected_action())
        } else {
            (&self.play.block_values.0, self.selected_sensor())
        };
        index
            .and_then(|index| values.get(index))
            .map_or(&[], Vec::as_slice)
    }

    pub(super) fn inputs_arrived(&mut self, inputs: Vec<InputValue>) {
        self.play.confirmed.inputs.clone_from(&inputs);
        self.play.inputs = inputs;
        self.refresh_home_assistant();
        self.refresh_play();
        self.refresh_profiles_page();
        self.refresh_hotkeys();
    }

    pub(super) fn virtual_sensors_arrived(&mut self, sensors: Vec<VirtualSensor>) {
        self.play.confirmed.sensors.clone_from(&sensors);
        self.bring_sensors(sensors);
        self.refresh_poweradjust_warning();
        self.refresh_home_assistant();
        self.refresh_play();
    }

    pub(super) fn actions_arrived(&mut self, actions: Vec<OutputAction>, fired: Vec<Option<u64>>) {
        self.play.confirmed.actions.clone_from(&actions);
        self.bring_actions(actions);
        self.play.fired = fired;
        self.refresh_play();
    }

    pub(super) fn blocks_arrived(
        &mut self,
        sensors: Vec<Vec<Option<f32>>>,
        actions: Vec<Vec<Option<f32>>>,
        waiting: Vec<Option<String>>,
    ) {
        self.play.block_values = (sensors, actions);
        self.play.waiting = waiting;
        let watching = self.window.upgrade().is_some_and(|window| {
            matches!(
                window.get_page(),
                crate::Page::VirtualSensors | crate::Page::OutputActions
            )
        });
        if watching {
            self.refresh_blocks();
        }
    }

    pub(super) fn global_profiles_arrived(
        &mut self,
        profiles: GlobalProfiles,
        active: u8,
        status: GlobalProfileStatus,
    ) {
        if self.play.profile_status.is_none() || self.play.confirmed.profiles != profiles {
            self.play.confirmed.profiles.clone_from(&profiles);
            self.play.profiles = profiles;
            self.refresh_home_assistant();
        }
        self.play.active_profile = active;
        self.play.profile_status = Some(status);
        self.refresh_profiles_page();
        self.refresh_hotkeys();
    }

    pub(super) fn rules_arrived(&mut self, met: Vec<Option<bool>>) {
        self.play.rules_met = met;
        self.refresh_profiles_page();
    }

    pub(super) fn hotkeys_arrived(&mut self, mut hotkeys: Vec<Hotkey>, bound: bool) {
        if hotkeys.iter().any(|key| key.id.is_empty()) {
            coldplate_engine::hotkeys::pin_ids(&mut hotkeys);
        }
        self.play.confirmed.hotkeys.clone_from(&hotkeys);
        self.play.hotkeys = hotkeys;
        self.play.hotkeys_bound = bound;
        self.refresh_hotkeys();
    }

    pub(super) fn held_back(&mut self, request: &Request, kind: &Awaiting) -> bool {
        if self.settings_arrived
            && self.protocol < coldplate_ipc::AUTOMATION_VALUES_SINCE
            && wider_than_before(request)
        {
            match kind {
                Awaiting::Exports => self.exports_refused(),
                _ => self.play_refused(),
            }
            self.problem(&tr(
                "The running Coldplate service is older than this window and cannot store this. \
                 Nothing was changed. Restart the service, then try again.",
            ));
            return true;
        }
        if self.settings_arrived
            || !matches!(
                request,
                Request::SetLogs { .. }
                    | Request::SetExports { .. }
                    | Request::SetInputs { .. }
                    | Request::SetVirtualSensors { .. }
                    | Request::SetActions { .. }
                    | Request::SetHotkeys { .. }
                    | Request::SetService { .. }
                    | Request::SetAccounts { .. }
            )
        {
            return false;
        }
        match kind {
            Awaiting::Play => self.play_refused(),
            Awaiting::Exports => self.exports_refused(),
            _ => {}
        }
        let connected = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<App>().get_service_connected());
        self.problem(&if connected {
            tr("Wait for the service to read its settings, then try again.")
        } else {
            tr("The service cannot be reached. Start it, then try again.")
        });
        true
    }

    pub(super) fn set_settings_arrived(&mut self, arrived: bool) {
        self.settings_arrived = arrived;
        if let Some(window) = self.window.upgrade() {
            window.global::<App>().set_service_ready(arrived);
        }
    }

    pub(super) fn service_arrived(&mut self, settings: ServiceSettings, shutdowns: Vec<u64>) {
        self.set_settings_arrived(true);
        self.play.confirmed.service.clone_from(&settings);
        self.play.service = settings;
        self.play.shutdowns = shutdowns;
        self.refresh_service_settings();
        self.service_language_arrived();
        self.refresh_led_settings();
    }

    pub(super) fn accounts_arrived(&mut self, accounts: Accounts) {
        self.play.confirmed.accounts.clone_from(&accounts);
        self.play.accounts = accounts;
        self.refresh_accounts();
        self.refresh_blocks();
    }

    pub(super) fn play_refused(&mut self) {
        let confirmed = &self.play.confirmed;
        let (sensors, actions) = (confirmed.sensors.clone(), confirmed.actions.clone());
        self.play.inputs.clone_from(&confirmed.inputs);
        self.play.profiles.clone_from(&confirmed.profiles);
        self.play.hotkeys.clone_from(&confirmed.hotkeys);
        self.play.service.clone_from(&confirmed.service);
        self.play.accounts.clone_from(&confirmed.accounts);
        self.bring_sensors(sensors);
        self.bring_actions(actions);
        self.refresh_play();
        self.refresh_profiles_page();
        self.refresh_hotkeys();
        self.refresh_service_settings();
        self.refresh_accounts();
        self.refresh_led_settings();
    }

    fn value_of(&self, id: &str) -> SharedString {
        match self.info(id) {
            Some(info) => self.value_text(info, self.reading(id)).into(),
            None => SharedString::new(),
        }
    }

    fn input_text(&self, input: &InputValue) -> String {
        let value = self.reading_raw(&format!("host/{}", input.host_id()));
        let number = value.map_or_else(
            || "- - -".to_string(),
            |value| decimal_text(value, usize::from(input.decimals)),
        );
        format!("{number} {}", input.unit.symbol())
            .trim_end()
            .to_string()
    }

    fn refresh_inputs(&mut self) {
        let inputs = self
            .play
            .inputs
            .iter()
            .map(|input| ItemRow {
                name: input.name.as_str().into(),
                detail: self.input_text(input).into(),
                active: input.active,
                icon: outline(&input.icon).into(),
            })
            .collect();
        sync(&self.play.input_rows, inputs);
        self.refresh_input();
    }

    pub(super) fn refresh_play(&mut self) {
        self.refresh_inputs();
        let sensors = self
            .play
            .sensors
            .iter()
            .map(|sensor| ItemRow {
                name: sensor.name.as_str().into(),
                detail: self.value_of(&format!("host/{}", sensor.host_id())),
                active: sensor.active,
                icon: SharedString::new(),
            })
            .collect();
        sync(&self.play.sensor_rows, sensors);
        let actions = self
            .play
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| ItemRow {
                name: action.name.as_str().into(),
                detail: match self.play.fired.get(index).copied().flatten() {
                    // i18n: {0} is the day and time Coldplate last tried an output action, even if it failed
                    Some(time) => trf("tried {0}", &[&super::time_text(time)]),
                    None => tr(Action::KINDS[action.action.kind()]),
                }
                .into(),
                active: action.active,
                icon: SharedString::new(),
            })
            .collect();
        sync(&self.play.action_rows, actions);
        self.refresh_blocks();
    }

    fn refresh_input(&mut self) {
        let Some(window) = self.play_global() else {
            return;
        };
        let play = window.global::<Play>();
        let Some(index) = self.selected_input() else {
            sync_props(&self.play.input_settings, Vec::new());
            self.show_cards(Vec::new());
            return;
        };
        let input = &self.play.inputs[index];
        let now = self
            .reading_raw(&format!("host/{}", input.host_id()))
            .unwrap_or(input.startup);
        let units: Vec<&str> = Unit::ALL.iter().map(|unit| unit.name()).collect();
        let unit = Unit::ALL
            .iter()
            .position(|unit| *unit == input.unit)
            .unwrap_or(0);
        let places = usize::from(input.decimals.min(MOST_DECIMALS));
        let rows = vec![
            switch_row("active", &tr("Active"), input.active),
            text_row("name", &tr("Name"), &input.name),
            icon_row("icon", &tr("Icon"), &input.icon),
            picker_row("unit", &tr("Unit"), &units, unit),
            strict_row(
                "decimals",
                &tr("Precision"),
                f64::from(input.decimals),
                1,
                0,
                (0.0, f64::from(MOST_DECIMALS)),
            ),
            decimal_row("minimum", &tr("Minimum"), input.minimum, places),
            decimal_row("maximum", &tr("Maximum"), input.maximum, places),
            decimal_row("startup", &tr("Startup value"), input.startup, places),
            switch_row(
                "restore",
                &tr("Keep the value across restarts"),
                input.restore,
            ),
            decimal_row("now", &tr("Current value"), now, places),
            // i18n: {0} is the name the user gave the input value
            note_row(&trf(
                "In blocks, on overview pages and in logs this is the value \"{0}\" under Input Values.",
                &[&input.name],
            )),
        ];
        let presses: Vec<&str> = Press::ALL.iter().map(|press| press.name()).collect();
        let mut cards = Vec::new();
        for (place, control) in input.controls.iter().enumerate() {
            let key = |what: &str| format!("ctl{place}-{what}");
            let mut rows = vec![
                text_row(&key("name"), &tr("Name"), &control.name),
                icon_row(&key("icon"), &tr("Icon"), &control.icon),
            ];
            if control.kind.presses() {
                let press = Press::ALL
                    .iter()
                    .position(|press| *press == control.press)
                    .unwrap_or(0);
                rows.push(picker_row(
                    &key("press"),
                    &tr("Input type"),
                    &presses,
                    press,
                ));
                if control.press != Press::Reset {
                    rows.push(decimal_row(
                        &key("value"),
                        &tr("Value"),
                        control.value,
                        places,
                    ));
                }
                rows.push(button_row(
                    &key("test"),
                    // i18n: a button that tries a control out: {0} is the control's name
                    &trf("Test: {0}", &[&control.name]),
                ));
            }
            if control.kind == ControlKind::Number {
                rows.push(decimal_row(&key("now"), &tr("Current value"), now, places));
            }
            rows.push(switch_row(
                &key("tray"),
                &tr("List in the tray menu"),
                control.tray,
            ));
            cards.push((control.kind, rows));
        }
        let (steps, text) = (slider_steps(input), self.input_text(input));
        let click = click_steps(input);
        let share = (now - input.minimum) / (input.maximum - input.minimum);
        splice_props(&self.play.input_settings, rows);
        self.show_cards(cards);
        play.set_input_steps(steps as i32);
        play.set_input_click(click);
        play.set_input_now((share * steps).round() as i32);
        play.set_input_text(text.into());
    }

    fn show_cards(&mut self, cards: Vec<(ControlKind, Vec<PropRow>)>) {
        let kind_of = |kind: ControlKind| {
            ControlKind::ALL
                .iter()
                .position(|known| *known == kind)
                .unwrap_or(0) as i32
        };
        let shown = &self.play.input_cards;
        let same = shown.row_count() == cards.len()
            && shown
                .iter()
                .zip(&cards)
                .all(|(card, (kind, _))| card.kind == kind_of(*kind));
        if same {
            for (model, (_, rows)) in self.play.card_rows.iter().zip(cards) {
                splice_props(model, rows);
            }
            return;
        }
        let mut models = Vec::new();
        let mut made = Vec::new();
        for (kind, rows) in cards {
            let model = Rc::new(VecModel::from(rows));
            made.push(ControlCard {
                kind: kind_of(kind),
                title: kind.name().into(),
                rows: ModelRc::from(model.clone()),
            });
            models.push(model);
        }
        self.play.card_rows = models;
        self.play.input_cards.set_vec(made);
    }

    pub(super) fn send_inputs(&mut self) {
        let inputs = self.play.inputs.clone();
        self.send(
            Request::SetInputs {
                inputs,
                protocol: coldplate_ipc::PROTOCOL,
            },
            Awaiting::Play,
        );
        self.refresh_play();
    }

    pub(super) fn set_input_setting(&mut self, key: &str, text: &str) {
        let Some(index) = self.selected_input() else {
            return;
        };
        if key == "now" || (key.starts_with("ctl") && key.ends_with("-now")) {
            let input = self.play.inputs[index].clone();
            let id = format!("host/{}", input.host_id());
            let now = self.reading_raw(&id).unwrap_or(input.startup);
            let range = (input.minimum, input.maximum);
            match self.decimal_set(text, now, range, usize::from(input.decimals)) {
                Some(value) => self.send_input(input.id, value),
                None => self.refresh_inputs(),
            }
            return;
        }
        if key.starts_with("ctl") {
            if self.set_control_setting(index, key, text) {
                self.send_inputs();
            }
            return;
        }
        let input = &self.play.inputs[index];
        let places = usize::from(input.decimals);
        let old = match key {
            "minimum" => Some(input.minimum),
            "maximum" => Some(input.maximum),
            "startup" => Some(input.startup),
            _ => None,
        };
        let number = match old {
            Some(old) => match self.decimal_set(text, old, INPUT_RANGE, places) {
                Some(number) => number,
                None => return,
            },
            None => 0.0,
        };
        let input = &mut self.play.inputs[index];
        match key {
            "active" => input.active = text == "1",
            "name" => {
                let name: String = text.trim().chars().take(60).collect();
                if name.is_empty() {
                    return;
                }
                input.name = name;
            }
            "unit" => {
                input.unit = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|choice| Unit::ALL.get(choice).copied())
                    .unwrap_or(input.unit);
            }
            "decimals" => {
                input.decimals = text
                    .parse::<u8>()
                    .map_or(input.decimals, |decimals| decimals.min(MOST_DECIMALS))
            }
            "minimum" => input.minimum = number,
            "maximum" => input.maximum = number,
            "startup" => input.startup = number,
            "restore" => input.restore = text == "1",
            "icon" => {
                let Some(icon) = icon_chosen(text) else {
                    return;
                };
                input.icon = icon;
            }
            _ => return,
        }
        if input.maximum <= input.minimum {
            input.maximum = input.minimum + 1.0;
        }
        input.startup = input.startup.clamp(input.minimum, input.maximum);
        self.send_inputs();
    }

    pub(super) fn add_control(&mut self, kind: i32) {
        let kind = usize::try_from(kind)
            .ok()
            .and_then(|kind| ControlKind::ALL.get(kind).copied());
        if let (Some(kind), Some(index)) = (kind, self.selected_input()) {
            let input = &mut self.play.inputs[index];
            if input.controls.len() >= MOST_CONTROLS {
                return;
            }
            let stem = match kind {
                ControlKind::Slider => "slider",
                ControlKind::Dial => "dial",
                ControlKind::Number => "number",
                ControlKind::Button => "button",
                ControlKind::Action => "action",
            };
            let id = new_id(stem);
            let name = match kind {
                // i18n: the name a new button starts with; {0} is the name of the input value it sets
                ControlKind::Button => trf("Button {0}", &[&input.name]),
                // i18n: the name a new action starts with; {0} is the name of the input value it sets
                ControlKind::Action => trf("Action {0}", &[&input.name]),
                // i18n: the name a new control dial starts with; {0} is the name of the input value it sets
                ControlKind::Dial => trf("Control dial {0}", &[&input.name]),
                // i18n: the name a new numeric input starts with; {0} is the name of the input value it sets
                ControlKind::Number => trf("Input {0}", &[&input.name]),
                ControlKind::Slider => kind.name().to_string(),
            };
            input.controls.push(InputControl {
                id,
                kind,
                name,
                press: Press::Absolute,
                value: 0.0,
                tray: false,
                icon: String::new(),
            });
            self.send_inputs();
        }
    }

    fn set_control_setting(&mut self, index: usize, key: &str, text: &str) -> bool {
        let Some((place, what)) = key
            .strip_prefix("ctl")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(place, what)| Some((place.parse::<usize>().ok()?, what)))
        else {
            return false;
        };
        let Some(old) = self.play.inputs[index]
            .controls
            .get(place)
            .map(|control| control.value)
        else {
            return false;
        };
        let mut number = old;
        if what == "value" {
            let places = usize::from(self.play.inputs[index].decimals);
            match self.decimal_set(text, old, INPUT_RANGE, places) {
                Some(value) => number = value,
                None => return false,
            }
        }
        let input = &mut self.play.inputs[index];
        let control = &mut input.controls[place];
        match what {
            "name" => {
                let name: String = text.trim().chars().take(60).collect();
                if name.is_empty() {
                    return false;
                }
                control.name = name;
            }
            "press" => {
                control.press = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|choice| Press::ALL.get(choice).copied())
                    .unwrap_or(control.press);
            }
            "value" => control.value = number,
            "tray" => control.tray = text == "1",
            "icon" => {
                let Some(icon) = icon_chosen(text) else {
                    return false;
                };
                control.icon = icon;
            }
            "remove" => {
                input.controls.remove(place);
            }
            "test" => {
                let request = Request::PressControl {
                    input: input.id.clone(),
                    control: control.id.clone(),
                };
                self.send(request, Awaiting::Other);
                return false;
            }
            _ => return false,
        }
        true
    }

    pub(super) fn press_control(&mut self, input: &str, control: &str) {
        self.send(
            Request::PressControl {
                input: input.to_string(),
                control: control.to_string(),
            },
            Awaiting::Other,
        );
    }

    pub(super) fn set_input_now(&mut self, steps: i32) {
        let Some(index) = self.selected_input() else {
            return;
        };
        let input = &self.play.inputs[index];
        let share = f64::from(steps) / slider_steps(input);
        let value = input.fitted(input.minimum + share * (input.maximum - input.minimum));
        let id = input.id.clone();
        self.send_input(id, value);
    }

    pub(super) fn input_range(&self, id: &str) -> (f64, f64, f64) {
        self.play
            .inputs
            .iter()
            .find(|input| id == format!("host/{}", input.host_id()))
            .map_or((0.0, 100.0, 1.0), |input| {
                (input.minimum, input.maximum, input.step())
            })
    }

    pub(super) fn set_input_value(&mut self, id: &str, value: f64) {
        if let Some(input) = id.strip_prefix("host/input/") {
            self.send_input(input.to_string(), value);
        }
    }

    fn send_input(&mut self, id: String, value: f64) {
        let kind = Awaiting::Input(id.clone(), value);
        self.send(Request::SetInput { id, value }, kind);
    }

    pub(super) fn input_accepted(&mut self, id: &str, value: f64) {
        if self.accepted.set(&self.play.inputs, id, value) {
            self.refresh_inputs();
            self.refresh_elements_of(&format!("host/input/{id}"));
        }
    }

    pub(super) fn add_item(&mut self, kind: i32) {
        let Some(window) = self.play_global() else {
            return;
        };
        let play = window.global::<Play>();
        play.set_notice(SharedString::new());
        match kind {
            0 => {
                let id = new_id("input");
                self.play.inputs.push(InputValue {
                    id,
                    name: fill(
                        // i18n: the name a new input value starts with; {0} is a number
                        &trc("input value", "Input {0}"),
                        &[&(self.play.inputs.len() + 1)],
                    ),
                    active: true,
                    unit: Unit::Number,
                    decimals: 1,
                    minimum: 0.0,
                    maximum: 100.0,
                    startup: 0.0,
                    restore: false,
                    controls: vec![InputControl::slider()],
                    icon: "slider".to_string(),
                });
                play.set_selected_input(self.play.inputs.len() as i32 - 1);
                self.send_inputs();
            }
            1 => {
                let id = new_id("sensor");
                self.play.sensors.push(VirtualSensor {
                    id,
                    // i18n: the name a new virtual sensor starts with; {0} is a number
                    name: trf("Sensor {0}", &[&(self.play.sensors.len() + 1)]),
                    active: true,
                    unit: Unit::Number,
                    keep: false,
                    graph: Graph::empty(),
                });
                play.set_selected_sensor(self.play.sensors.len() as i32 - 1);
                play.set_editing(1);
                self.select_output();
                self.send_sensors();
                self.open_form(-1);
            }
            _ => {
                self.play.actions.push(OutputAction {
                    id: String::new(),
                    // i18n: the name a new output action starts with; {0} is a number
                    name: trf("Output {0}", &[&(self.play.actions.len() + 1)]),
                    active: true,
                    graph: Graph::empty(),
                    action: Action::None,
                    message: String::new(),
                    category: Category::Information,
                    delay: 0,
                    limit: 0,
                    repeat: 0,
                    log: false,
                });
                play.set_selected_action(self.play.actions.len() as i32 - 1);
                play.set_editing(2);
                self.select_output();
                self.send_actions();
                self.open_form(-1);
            }
        }
    }

    pub(super) fn deletable(&self, kind: i32) -> Option<(&str, String)> {
        match kind {
            0 => self
                .selected_input()
                .map(|index| &self.play.inputs[index])
                .map(|input| (input.name.as_str(), input.host_id())),
            1 => self
                .selected_sensor()
                .map(|index| &self.play.sensors[index])
                .map(|sensor| (sensor.name.as_str(), sensor.host_id())),
            2 => self
                .selected_action()
                .map(|index| &self.play.actions[index])
                .map(|action| (action.name.as_str(), action.host_id())),
            _ => None,
        }
    }

    pub(super) fn delete_item(&mut self, kind: i32) {
        let question = self.deletable(kind).and_then(|(name, host)| {
            let question = self.still_needed(name, |uses| uses.needing_value(&host), Vec::new())?;
            Some((Deletion::Item(kind, host), question))
        });
        match question {
            Some((deletion, question)) => self.ask_to_delete(deletion, &question),
            None => self.drop_item(kind),
        }
    }

    pub(super) fn still_needed(
        &self,
        name: &str,
        needing: impl Fn(&Automated) -> (Vec<Fan>, Vec<String>),
        others: Vec<String>,
    ) -> Option<String> {
        let octo = self.device.as_ref().zip(self.confirmed.as_ref());
        let octo = octo.zip(self.names_confirmed.as_ref());
        let uses = Automated {
            octo: octo.map(|((device, settings), names)| {
                let marks = Marks::new(settings, names, &self.pump_marks);
                (device.serial.as_str(), marks)
            }),
            overrides: &self.confirmed_overrides,
            feeds: &self.host_sources,
            worked: Worked {
                sensors: &self.play.sensors,
                actions: &self.play.actions,
            },
            profiles: &self.play.profiles,
        };
        let (pumps, actions) = needing(&uses);
        let pump = |fan: Fan| {
            let name = octo.map(|(_, names)| names.get(NameSlot::Fan(fan)));
            // i18n: something that needs what is about to be deleted; {0} is the name of a fan output, {1} its number
            trf(
                "pump {0} (output {1})",
                &[&name.unwrap_or_default(), &fan.number()],
            )
        };
        // i18n: something that needs what is about to be deleted; {0} is its name
        let action = |name: String| trf("output action {0}", &[&name]);
        let pumps = pumps.into_iter().map(pump);
        let actions = actions.into_iter().map(action);
        let needing: Vec<String> = pumps.chain(others).chain(actions).collect();
        (!needing.is_empty()).then(|| {
            // i18n: asked before deleting; {0} is the name of a virtual sensor, input value, output action, hotkey or global profile, {1} lists what needs it
            trf(
                "{0} is still needed by: {1}. Delete it anyway?",
                &[&name, &needing.join(", ")],
            )
        })
    }

    pub(super) fn drop_item(&mut self, kind: i32) {
        let Some(window) = self.play_global() else {
            return;
        };
        let play = window.global::<Play>();
        play.set_notice(SharedString::new());
        match kind {
            0 => {
                let Some(index) = self.selected_input() else {
                    return;
                };
                self.play.inputs.remove(index);
                play.set_selected_input(-1);
                self.send_inputs();
            }
            1 => {
                let Some(index) = self.selected_sensor() else {
                    return;
                };
                self.play.sensors.remove(index);
                play.set_selected_sensor(-1);
                self.select_output();
                self.send_sensors();
            }
            _ => {
                let Some(index) = self.selected_action() else {
                    return;
                };
                self.play.actions.remove(index);
                play.set_selected_action(-1);
                self.select_output();
                self.send_actions();
            }
        }
    }

    pub(super) fn run_action(&mut self) {
        if let Some(index) = self.selected_action() {
            self.send(
                Request::RunAction {
                    index: index as u32,
                },
                Awaiting::Other,
            );
        }
    }

    pub fn item_export(&self, kind: i32) -> Option<(String, String)> {
        let (mark, name, fallback, value) = if kind == 0 {
            let input = &self.play.inputs[self.selected_input()?];
            (
                INPUT_MARK,
                &input.name,
                input.id.as_str(),
                serde_json::to_value(input).ok()?,
            )
        } else if kind == 1 {
            let sensor = &self.play.sensors[self.selected_sensor()?];
            (
                SENSOR_MARK,
                &sensor.name,
                sensor.id.as_str(),
                serde_json::to_value(sensor).ok()?,
            )
        } else {
            let action = &self.play.actions[self.selected_action()?];
            (
                ACTION_MARK,
                &action.name,
                "action",
                serde_json::to_value(action).ok()?,
            )
        };
        let serde_json::Value::Object(fields) = value else {
            return None;
        };
        let mut file = serde_json::Map::new();
        file.insert("coldplate".to_string(), mark.into());
        file.extend(fields);
        let text = serde_json::to_string_pretty(&file).ok()?;
        Some((format!("{}.json", file_stem(name, fallback)), text + "\n"))
    }

    pub fn sensor_file_export(
        &self,
    ) -> Option<(String, Result<sensor_import::ExportedSensor, String>)> {
        use aws_lc_rs::rand::SecureRandom as _;
        let sensor = &self.play.sensors[self.selected_sensor()?];
        let catalogue = &self.catalogue;
        let title = |value: &str| {
            catalogue
                .iter()
                .find(|info| info.id == value)
                .map(|info| info.title.clone())
        };
        let random = aws_lc_rs::rand::SystemRandom::new();
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        let mut count = 0u64;
        let mut bytes = || {
            let mut bytes = [0u8; 16];
            if random.fill(&mut bytes).is_err() {
                count += 1;
                bytes[..8].copy_from_slice(&count.to_le_bytes());
                bytes[8..].copy_from_slice(&started.to_le_bytes());
            }
            bytes
        };
        Some((
            format!("{}.xml", file_stem(&sensor.name, &sensor.id)),
            sensor_import::export(sensor, &title, &mut bytes),
        ))
    }

    pub fn sensor_file_exported(&mut self, exported: &sensor_import::ExportedSensor) {
        if let Some(window) = self.play_global() {
            window
                .global::<Play>()
                .set_notice(exported.remarks().unwrap_or_default().into());
        }
    }

    fn import_sensor_file(&mut self, text: &str) -> Result<(), String> {
        let known = page_import::Known {
            inputs: &self.play.inputs,
            sensors: &self.play.sensors,
        };
        let catalogue = &self.catalogue;
        let titled = |title: &str| {
            catalogue
                .iter()
                .find(|info| info.title == title)
                .map(|info| info.id.clone())
        };
        let imported = sensor_import::import(text, known, &titled)?;
        let Some(window) = self.play_global() else {
            return Ok(());
        };
        let play = window.global::<Play>();
        let mut sensor = imported.sensor.clone();
        sensor.id = new_id("sensor");
        if sensor.name.trim().is_empty() {
            // i18n: the name a new virtual sensor starts with; {0} is a number
            sensor.name = trf("Sensor {0}", &[&(self.play.sensors.len() + 1)]);
        }
        self.play.sensors.push(sensor);
        play.set_selected_sensor(self.play.sensors.len() as i32 - 1);
        play.set_editing(1);
        self.select_output();
        self.send_sensors();
        play.set_notice(imported.remarks().unwrap_or_default().into());
        Ok(())
    }

    pub(super) fn dismiss_play_notice(&mut self) {
        if let Some(window) = self.play_global() {
            window.global::<Play>().set_notice(SharedString::new());
        }
    }

    pub fn import_item_text(&mut self, kind: i32, text: &str) -> Result<(), String> {
        if kind == 1
            && text
                .trim_start_matches('\u{feff}')
                .trim_start()
                .starts_with('<')
        {
            return self.import_sensor_file(text);
        }
        let (mark, wrong) = if kind == 0 {
            // i18n: what is wrong with a file chosen for import, a sentence of its own
            (INPUT_MARK, tr("This file holds no input value."))
        } else if kind == 1 {
            // i18n: what is wrong with a file chosen for import, a sentence of its own
            (SENSOR_MARK, tr("This file holds no virtual sensor."))
        } else {
            // i18n: what is wrong with a file chosen for import, a sentence of its own
            (ACTION_MARK, tr("This file holds no output action."))
        };
        let mut value: serde_json::Value =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| wrong.clone())?;
        let found = value
            .as_object_mut()
            .and_then(|fields| fields.remove("coldplate"));
        if found.as_ref().and_then(serde_json::Value::as_str) != Some(mark) {
            return Err(wrong);
        }
        let unreadable = |error: serde_json::Error| {
            // i18n: what is wrong with a file chosen for import; {0} is what the reader found
            trf("Its content cannot be read: {0}.", &[&error])
        };
        let Some(window) = self.play_global() else {
            return Ok(());
        };
        let play = window.global::<Play>();
        play.set_notice(SharedString::new());
        if kind == 0 {
            let mut input: InputValue = serde_json::from_value(value).map_err(unreadable)?;
            input.id = new_id("input");
            self.play.inputs.push(input);
            play.set_selected_input(self.play.inputs.len() as i32 - 1);
            self.send_inputs();
        } else if kind == 1 {
            let mut sensor: VirtualSensor = serde_json::from_value(value).map_err(unreadable)?;
            if let Some(problem) = sensor.graph.problem() {
                return Err(problem);
            }
            sensor.id = new_id("sensor");
            sensor.active = false;
            sensor.keep = false;
            self.play.sensors.push(sensor);
            play.set_selected_sensor(self.play.sensors.len() as i32 - 1);
            play.set_editing(1);
            self.select_output();
            self.send_sensors();
        } else {
            let mut action: OutputAction = serde_json::from_value(value).map_err(unreadable)?;
            if let Some(problem) = action.graph.problem() {
                return Err(problem);
            }
            action.active = false;
            action.id.clear();
            self.play.actions.push(action);
            play.set_selected_action(self.play.actions.len() as i32 - 1);
            play.set_editing(2);
            self.select_output();
            self.send_actions();
        }
        Ok(())
    }

    pub(super) fn test_block(&mut self, id: i32) {
        let Ok(block) = u32::try_from(id) else {
            return;
        };
        let request = if self.editing_actions() {
            let out = |known: &Block| known.kind == Kind::Out;
            if self
                .graph()
                .and_then(|graph| graph.block(block))
                .is_some_and(out)
            {
                self.run_action();
                return;
            }
            let Some(index) = self.selected_action() else {
                return;
            };
            Request::TestBlock {
                sensor: None,
                action: Some(index as u32),
                block,
            }
        } else {
            let Some(index) = self.selected_sensor() else {
                return;
            };
            Request::TestBlock {
                sensor: Some(self.play.sensors[index].id.clone()),
                action: None,
                block,
            }
        };
        self.send(request, Awaiting::Other);
    }

    pub(super) fn send_sensors(&mut self) {
        if self.play.form.is_some() {
            self.refresh_play();
            return;
        }
        let sensors = self.play.sensors.clone();
        self.send(
            Request::SetVirtualSensors {
                sensors,
                protocol: coldplate_ipc::PROTOCOL,
            },
            Awaiting::Play,
        );
        self.refresh_play();
    }

    pub(super) fn send_actions(&mut self) {
        if self.play.form.is_some() {
            self.refresh_play();
            return;
        }
        let actions = self.play.actions.clone();
        self.send(
            Request::SetActions {
                actions,
                protocol: coldplate_ipc::PROTOCOL,
            },
            Awaiting::Play,
        );
        self.refresh_play();
    }

    pub(super) fn send_edited(&mut self) {
        if self.editing_actions() {
            self.send_actions();
        } else {
            self.send_sensors();
        }
    }

    pub(super) fn play_selection_changed(&mut self) {
        self.leave_form();
        self.dismiss_play_notice();
        self.play.chose_no_block = false;
        self.select_output();
        self.refresh_play();
    }

    pub(super) fn select_output(&mut self) {
        self.play.selected_block = self
            .graph()
            .and_then(|graph| graph.blocks.iter().find(|block| block.kind == Kind::Out))
            .map(|block| block.id);
    }

    pub(super) fn block_source_name(&self, value: &str) -> String {
        if let Some(info) = self.info(value) {
            if named_aquaero(info) {
                let device = self.reading_code(value).unwrap_or("aquaero");
                return format!("{} · {device}", info.name);
            }
            return info.title.clone();
        }
        if value.is_empty() {
            // i18n: on a data source block that reads no value yet, in place of the value's name
            return tr("choose a value");
        }
        let name = self.missing_aquaero_title(value);
        // i18n: {0} is the name or ID of a saved data source that is no longer listed
        trf("Unavailable · {0}", &[&name.as_deref().unwrap_or(value)])
    }

    pub(super) fn refresh_blocks(&mut self) {
        let Some(window) = self.play_global() else {
            return;
        };
        let play = window.global::<Play>();
        let selected_exists = self
            .play
            .selected_block
            .is_some_and(|id| self.graph().is_some_and(|graph| graph.block(id).is_some()));
        if !selected_exists && !self.play.chose_no_block {
            self.select_output();
        }
        let Some(graph) = self.graph() else {
            sync(&self.play.blocks, Vec::new());
            sync(&self.play.wires, Vec::new());
            sync_props(&self.play.block_settings, Vec::new());
            play.set_block_title(SharedString::new());
            return;
        };
        let values = self.graph_values();
        let value_of = |id: u32| {
            graph
                .blocks
                .iter()
                .position(|block| block.id == id)
                .and_then(|position| values.get(position).copied().flatten())
        };
        // The result is shown as everywhere else, with the unit chosen for it.
        let out = self
            .selected_sensor()
            .filter(|_| !self.editing_actions())
            .map(|index| format!("host/{}", self.play.sensors[index].host_id()))
            .and_then(|id| Some((self.info(&id)?, id)));
        let plain = |value: Option<f64>| value.map_or_else(|| "- - -".to_string(), number_text);
        let shown = |block: &Block, value: Option<f64>| match &out {
            Some((info, id)) if block.kind == Kind::Out => {
                self.value_text(info, value.map(|value| self.converted(id, value)))
            }
            _ => plain(value),
        };
        let mut rows = Vec::new();
        let mut wires = Vec::new();
        for (position, block) in graph.blocks.iter().enumerate() {
            let (w, h) = block_size(block);
            let ports: Vec<PortRow> = block
                .kind
                .ports()
                .iter()
                .enumerate()
                .map(|(index, port)| {
                    let (value, wired) = match block.input(index) {
                        Input::Fixed(number) => (Some(number), false),
                        Input::From { from } => (value_of(from).map(f64::from), true),
                    };
                    // A number typed here is edited as it is stored.
                    let mut text = if wired {
                        shown(block, value)
                    } else {
                        plain(value)
                    };
                    if !port.unit.is_empty() {
                        text = format!("{text} {}", port.unit);
                    }
                    PortRow {
                        label: if block.kind == Kind::Out && self.editing_actions() {
                            // i18n: the input of an output action's graph: what sets the action off. Not the block of that name
                            trc("output action", "Trigger").into()
                        } else {
                            tr_static(port.label).into()
                        },
                        value: text.into(),
                        wired,
                    }
                })
                .collect();
            let name = match &block.kind {
                Kind::Source { value, .. } => self.block_source_name(value),
                Kind::Out => self.graph_name().to_string(),
                _ => block.name.clone(),
            };
            let output = values.get(position).copied().flatten();
            rows.push(BlockRow {
                id: block.id as i32,
                x: block.x,
                y: block.y,
                w,
                h,
                symbol: block.kind.symbol().into(),
                glyph: glyph(&block.kind).into(),
                name: name.into(),
                colour: color(kind_colour(&block.kind)),
                ports: ModelRc::from(Rc::new(VecModel::from(ports))),
                has_output: block.kind.has_output(),
                output: shown(block, output.map(f64::from)).into(),
                selected: self.play.selected_block == Some(block.id),
                comment: match &block.kind {
                    Kind::Comment { text, .. } if text.is_empty() => " ".into(),
                    Kind::Comment { text, .. } => text.as_str().into(),
                    _ => SharedString::new(),
                },
                testable: matches!(block.kind, Kind::Source { .. })
                    || (block.kind == Kind::Out && self.editing_actions()),
            });
            for index in 0..block.kind.ports().len() {
                let Input::From { from } = block.input(index) else {
                    continue;
                };
                let Some(source) = graph.block(from) else {
                    continue;
                };
                let (x1, y1) = output_place(source);
                let (x2, y2) = port_place(block, index);
                let reach = ((x2 - x1).abs() / 2.0).max(40.0);
                wires.push(WireRow {
                    commands: format!(
                        "M{x1:.1} {y1:.1} C{:.1} {y1:.1} {:.1} {y2:.1} {x2:.1} {y2:.1}",
                        x1 + reach,
                        x2 - reach
                    )
                    .into(),
                });
            }
        }
        if self.play.blocks.row_count() == rows.len() {
            for (index, row) in rows.into_iter().enumerate() {
                let same = self.play.blocks.row_data(index).is_some_and(|old| {
                    old.id == row.id
                        && old.x == row.x
                        && old.y == row.y
                        && old.w == row.w
                        && old.h == row.h
                        && old.name == row.name
                        && old.output == row.output
                        && old.selected == row.selected
                        && old.comment == row.comment
                        && old.symbol == row.symbol
                        && old.ports.iter().eq(row.ports.iter())
                });
                if !same {
                    self.play.blocks.set_row_data(index, row);
                }
            }
        } else {
            self.play.blocks.set_vec(rows);
        }
        sync(&self.play.wires, wires);
        self.refresh_block_settings();
    }

    pub(super) fn select_block(&mut self, id: i32) {
        self.play.selected_block = u32::try_from(id).ok();
        self.play.chose_no_block = self.play.selected_block.is_none();
        self.refresh_blocks();
    }

    pub(super) fn add_block(&mut self, kind: i32) {
        let Some(kind) = usize::try_from(kind)
            .ok()
            .and_then(|index| Kind::catalogue().into_iter().nth(index))
        else {
            return;
        };
        let Some(graph) = self.graph_mut() else {
            return;
        };
        let id = graph.free_id();
        let taken = |x: f32, y: f32| {
            graph
                .blocks
                .iter()
                .any(|block| (block.x - x).abs() < 190.0 && (block.y - y).abs() < 110.0)
        };
        let (x, y) = (0..40)
            .flat_map(|column| {
                (0..12).map(move |row| (40.0 + 220.0 * column as f32, 40.0 + 120.0 * row as f32))
            })
            .find(|&(x, y)| !taken(x, y))
            .unwrap_or((40.0, 40.0));
        let source = matches!(kind, Kind::Source { .. });
        graph.blocks.push(Block::new(id, kind, x, y));
        self.play.selected_block = Some(id);
        self.send_edited();
        if source {
            self.open_form(id as i32);
        }
    }

    pub(super) fn move_block(&mut self, id: i32, x: f32, y: f32) {
        let Ok(id) = u32::try_from(id) else {
            return;
        };
        let snap = |value: f32| ((value / GRID).round() * GRID).max(0.0);
        let Some(block) = self.graph_mut().and_then(|graph| graph.block_mut(id)) else {
            return;
        };
        let (x, y) = (snap(x), snap(y));
        if (block.x, block.y) == (x, y) {
            return;
        }
        (block.x, block.y) = (x, y);
        self.refresh_blocks();
    }

    pub(super) fn move_finished(&mut self) {
        let changed = if self.editing_actions() {
            self.play.actions != self.play.confirmed.actions
        } else {
            self.play.sensors != self.play.confirmed.sensors
        };
        if changed {
            self.send_edited();
        }
    }

    pub(super) fn delete_block(&mut self) {
        let Some(id) = self.play.selected_block else {
            return;
        };
        let Some(graph) = self.graph_mut() else {
            return;
        };
        if graph.block(id).is_some_and(|block| block.kind == Kind::Out) {
            self.problem(&tr(
                "The output block belongs to the graph; delete the sensor or the action instead.",
            ));
            return;
        }
        graph.remove(id);
        self.play.selected_block = None;
        self.play.chose_no_block = true;
        self.send_edited();
    }

    pub(super) fn wire_dropped(&mut self, from: i32, x: f32, y: f32) {
        let Some(graph) = self.graph_mut() else {
            return;
        };
        let target = graph.blocks.iter().find_map(|block| {
            let (w, _) = block_size(block);
            (0..block.kind.ports().len())
                .find(|&port| {
                    let (dot_x, dot_y) = port_place(block, port);
                    (x - dot_x) > -14.0 && (x - dot_x) < w * 0.75 && (y - dot_y).abs() <= ROW / 2.0
                })
                .map(|port| (block.id, port))
        });
        if let (Ok(from), Some((id, port))) = (u32::try_from(from), target) {
            self.connect_wire(from, id, port);
        }
    }

    pub(super) fn wire(&mut self, from: i32, id: i32, port: i32) {
        if let (Ok(from), Ok(id), Ok(port)) = (
            u32::try_from(from),
            u32::try_from(id),
            usize::try_from(port),
        ) {
            self.connect_wire(from, id, port);
        }
    }

    fn connect_wire(&mut self, from: u32, id: u32, port: usize) {
        let Some(graph) = self.graph_mut() else {
            return;
        };
        if id == from || graph.block(from).is_none() {
            return;
        }
        let Some(block) = graph.block_mut(id) else {
            return;
        };
        if port >= block.kind.ports().len() {
            return;
        }
        block.set_input(port, Input::From { from });
        self.send_edited();
    }

    pub(super) fn unwire(&mut self, id: i32, port: i32) {
        let (Ok(id), Ok(port)) = (u32::try_from(id), usize::try_from(port)) else {
            return;
        };
        let Some(block) = self.graph_mut().and_then(|graph| graph.block_mut(id)) else {
            return;
        };
        let Some(preset) = block.kind.ports().get(port).map(|port| port.preset) else {
            return;
        };
        block.set_input(port, Input::Fixed(preset));
        self.send_edited();
    }

    pub(super) fn set_port(&mut self, id: i32, port: i32, text: &str) {
        let (Ok(id), Ok(port)) = (u32::try_from(id), usize::try_from(port)) else {
            return;
        };
        let number = text
            .trim()
            .trim_end_matches(|c: char| c.is_alphabetic() || c == ' ')
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite());
        let (Some(number), Some(block)) = (
            number,
            self.graph_mut().and_then(|graph| graph.block_mut(id)),
        ) else {
            self.refresh_blocks();
            return;
        };
        block.set_input(port, Input::Fixed(number));
        self.send_edited();
    }

    fn refresh_block_settings(&mut self) {
        let Some(window) = self.play_global() else {
            return;
        };
        let play = window.global::<Play>();
        let selected = self
            .play
            .selected_block
            .filter(|_| self.play.form.is_some())
            .and_then(|id| self.graph()?.block(id))
            .cloned();
        let Some(block) = selected else {
            play.set_block_title(SharedString::new());
            sync_props(&self.play.block_settings, Vec::new());
            return;
        };
        play.set_block_title(block.kind.title().into());
        play.set_form_symbol(block.kind.symbol().into());
        play.set_form_colour(color(kind_colour(&block.kind)));
        play.set_form_ready(!self.play.unchosen);
        play.set_form_kind(match block.kind {
            Kind::Out if self.editing_actions() => 2,
            Kind::Out => 1,
            _ => 0,
        });
        play.set_block_description(
            if block.kind == Kind::Out && self.editing_actions() {
                tr_static("Send output when the input is greater than zero.")
            } else if block.kind == Kind::Out {
                tr_static("Output value of the sensor")
            } else {
                block.kind.description()
            }
            .into(),
        );
        let mut rows = Vec::new();
        if block.kind != Kind::Out {
            let name = match &block.kind {
                Kind::Source { value, .. }
                    if block.name.is_empty() && super::aquaero::slot(value).is_some() =>
                {
                    self.info(value).map_or("", |info| info.name.as_str())
                }
                _ => &block.name,
            };
            rows.push(text_row("block-name", &tr("Name"), name));
        }
        let seconds = |seconds: u32| {
            strict_row(
                "seconds",
                &tr("Timespan in s"),
                f64::from(seconds),
                1,
                0,
                (1.0, f64::from(LONGEST_SPAN)),
            )
        };
        match &block.kind {
            Kind::Source {
                value,
                fallback_seconds,
                fallback,
                test_value,
                test_seconds,
                missing,
            } => {
                let known = self.info(value);
                rows.push(source_row(
                    "source",
                    &self.block_source_name(value),
                    &known.map_or_else(String::new, |info| info.path.join(" / ")),
                    known.is_none() && !value.is_empty(),
                    false,
                ));
                rows.push(buttons_row(
                    "source-do",
                    &[
                        // i18n: a button: opens the list of values a data source function can read
                        tr_static("Select Data Source"),
                        // i18n: a button: takes the value away from a data source function again
                        tr_static("Delete Data Source"),
                    ],
                ));
                let no_value = *missing == Missing::NoValue;
                rows.push(choice_row(
                    "missing",
                    // i18n: the label of what a data source block gives while its value cannot be read
                    &tr("While it cannot be read"),
                    &[
                        // i18n: a choice for "While it cannot be read"
                        tr_static("The fallback value"),
                        // i18n: a choice for "While it cannot be read"
                        tr_static("No value"),
                    ],
                    usize::from(no_value),
                ));
                if no_value {
                    rows.push(note_row(&tr(
                        "While the value cannot be read, at the start and after it has been missing \
                         for the fallback time, the block gives no value, and nor does a block wired \
                         after it. A virtual sensor then has no value, and an output action stays \
                         silent while its source is missing.",
                    )));
                } else {
                    // i18n: "greater than 60" and "less than 30" are example comparisons of the Greater and Less blocks with a limit, not block names
                    rows.push(note_row(&tr(
                        "The fallback value is used while the value cannot be read: at the \
                         start, and after it has been missing for the fallback time. At 0 s it \
                         is always used. Choose it on purpose: a fallback of 100 makes \
                         \"greater than 60\" hold and \"less than 30\" fail.",
                    )));
                }
                rows.push(with_slider(
                    strict_row(
                        "fallback-seconds",
                        &tr("Fallback time in s"),
                        f64::from(*fallback_seconds),
                        1,
                        0,
                        (0.0, 3600.0),
                    ),
                    FALLBACK_SLIDER,
                ));
                if !no_value {
                    rows.push(decimal_row("fallback", &tr("Fallback value"), *fallback, 4));
                }
                // i18n: a heading in the settings of a data source block
                rows.push(heading_row(&tr("Test")));
                rows.push(decimal_row("test-value", &tr("Test value"), *test_value, 4));
                rows.push(strict_row(
                    "test-seconds",
                    &tr("Test time in s"),
                    f64::from(*test_seconds),
                    1,
                    0,
                    (1.0, 3600.0),
                ));
                rows.push(note_row(&tr(
                    "For the test time, the block gives the test value instead of its real \
                     value. A click on the block's symbol starts the test. It keeps running \
                     when the window is closed.",
                )));
            }
            Kind::Constant { value } => {
                rows.push(decimal_row("value", &tr("Output value"), *value, 4));
            }
            Kind::Process { name } => {
                rows.push(text_row("process", &tr("Process name"), name));
                if std::env::var_os("FLATPAK_ID").is_none() {
                    // i18n: a button: opens a list of the programs that run now, to choose one from
                    rows.push(button_row("process-pick", &tr("Change…")));
                }
                rows.push(note_row(&tr(
                    "The name of the program as the system lists it, for example \"steam\" or \"blender\". \
                     Installed as a Flatpak, Coldplate cannot see the programs that run outside it.",
                )));
            }
            Kind::Random { minimum, maximum } | Kind::Limit { minimum, maximum } => {
                rows.push(decimal_row("minimum", &tr("Minimum"), *minimum, 4));
                rows.push(decimal_row("maximum", &tr("Maximum"), *maximum, 4));
            }
            Kind::Comment {
                text,
                width,
                height,
            } => {
                rows.push(long_text_row("comment", &tr("Comment"), text));
                rows.push(strict_row(
                    "width",
                    &tr("Width in px"),
                    f64::from(*width),
                    1,
                    0,
                    (f64::from(COMMENT_WIDTHS.0), f64::from(COMMENT_WIDTHS.1)),
                ));
                rows.push(strict_row(
                    "height",
                    &tr("Height in px"),
                    f64::from(*height),
                    1,
                    0,
                    (f64::from(COMMENT_HEIGHTS.0), f64::from(COMMENT_HEIGHTS.1)),
                ));
            }
            Kind::Round { digits, mode } => {
                rows.push(strict_row(
                    "digits",
                    &tr("Decimal places"),
                    f64::from(*digits),
                    1,
                    0,
                    (0.0, 6.0),
                ));
                let mode = match mode {
                    Rounding::Nearest => 0,
                    Rounding::Down => 1,
                    Rounding::Up => 2,
                };
                let modes = [
                    trc("rounding", "Nearest"),
                    trc("rounding", "Down"),
                    trc("rounding", "Up"),
                ];
                rows.push(picker_row(
                    "mode",
                    &tr("Mode"),
                    &modes.each_ref().map(String::as_str),
                    mode,
                ));
            }
            Kind::Table { points, steps } => {
                rows.push(picker_row(
                    "steps",
                    &tr("Mode"),
                    &[tr_static("Straight line"), tr_static("Steps")],
                    usize::from(*steps),
                ));
                rows.push(note_row(if *steps {
                    tr_static(
                        "Each row turns an input into an output; between rows the output of the row below holds.",
                    )
                } else {
                    tr_static(
                        "Each row turns an input into an output; between rows the value is read off a straight line.",
                    )
                }));
                // i18n: the heading of the two columns of a table: a number that comes in and the number given for it
                rows.push(heading_row(&tr("Input value and output value")));
                for (index, point) in points.iter().enumerate() {
                    rows.push(table_row(index, *point, points.len() > 2));
                }
                rows.push(button_row("point-add", &tr("Add a Row")));
                rows.push(chart_row(
                    // i18n: a screen reader's name for the small chart below the rows of a table
                    &tr("Chart of the table"),
                    &table_line(points, *steps),
                ));
            }
            Kind::Peak { seconds: span }
            | Kind::Lowest { seconds: span }
            | Kind::Average { seconds: span }
            | Kind::Trend { seconds: span } => rows.push(seconds(*span)),
            Kind::Rate { rise, fall } => {
                for (key, label, number) in [
                    // i18n: how much a rate limit block's output may rise each second
                    ("rise", tr("Rise per second"), *rise),
                    // i18n: how much a rate limit block's output may fall each second
                    ("fall", tr("Fall per second"), *fall),
                ] {
                    rows.push(decimal_row(key, &label, number, 4));
                }
            }
            Kind::Hysteresis { on, off } => {
                for (key, label, number) in [
                    // i18n: the input at which a hysteresis block turns 1
                    ("on", tr("On threshold"), *on),
                    // i18n: the input at which a hysteresis block turns 0 again
                    ("off", tr("Off threshold"), *off),
                ] {
                    rows.push(decimal_row(key, &label, number, 4));
                }
            }
            Kind::LowPass {
                seconds: span,
                damping,
            } => {
                rows.push(seconds(*span));
                let damping = strict_row("damping", &tr("Damping"), *damping, 100, 2, (0.0, 100.0));
                rows.push(with_slider(damping, 100.0));
            }
            Kind::OnDelay { seconds: delay } | Kind::OffDelay { seconds: delay } => {
                rows.push(strict_row(
                    "seconds",
                    &tr("Delay in seconds"),
                    f64::from(*delay),
                    1,
                    0,
                    (0.0, f64::from(LONGEST_DELAY)),
                ));
            }
            Kind::Out => self.out_rows(&mut rows),
            _ => {}
        }
        splice_props(&self.play.block_settings, rows);
    }

    fn data_rows(&self, rows: &mut Vec<PropRow>, data: &[String]) {
        // i18n: the heading of the values an output action sends with its message
        rows.push(heading_row(&tr("Data Sources")));
        for (place, id) in data.iter().enumerate() {
            let known = self.info(id);
            rows.push(source_row(
                &format!("data{place}"),
                &known.map_or_else(|| id.clone(), |info| info.title.clone()),
                &known.map_or_else(
                    // i18n: below the ID of a data source whose sensor or device is not there at the moment
                    || tr("This value is not there now"),
                    |info| info.path.join(" / "),
                ),
                known.is_none(),
                true,
            ));
        }
        if data.len() < MOST_DATA {
            // i18n: a button: choose one more value for an output action to send with its message
            rows.push(button_row("data-add", &tr("Add a Data Source")));
        }
    }

    fn out_rows(&self, rows: &mut Vec<PropRow>) {
        if !self.editing_actions() {
            let Some(sensor) = self
                .selected_sensor()
                .map(|index| &self.play.sensors[index])
            else {
                return;
            };
            let units: Vec<&str> = Unit::ALL.iter().map(|unit| unit.name()).collect();
            let unit = Unit::ALL
                .iter()
                .position(|unit| *unit == sensor.unit)
                .unwrap_or(0);
            rows.push(text_row("name", &tr("Name"), &sensor.name));
            rows.push(picker_row("unit", &tr("Unit"), &units, unit));
            rows.push(switch_row(
                "keep",
                &tr("Keep the value across restarts"),
                sensor.keep,
            ));
            rows.push(switch_row("active", &tr("Active"), sensor.active));
            return;
        }
        let Some(action) = self
            .selected_action()
            .map(|index| &self.play.actions[index])
        else {
            return;
        };
        rows.push(picker_row(
            "action",
            &tr("Action"),
            &Action::KINDS.map(tr_static),
            action.action.kind(),
        ));
        rows.push(switch_row("active", &tr("Active"), action.active));
        let mail: Vec<&str> = self
            .play
            .accounts
            .mail
            .iter()
            .map(|account| account.name.as_str())
            .collect();
        let mqtt: Vec<&str> = self
            .play
            .accounts
            .mqtt
            .iter()
            .map(|account| account.name.as_str())
            .collect();
        let chosen = |names: &[&str], name: &str| {
            names
                .iter()
                .position(|known| *known == name)
                .unwrap_or(usize::MAX)
        };
        match &action.action {
            Action::None
            | Action::Sound { .. }
            | Action::Popup { .. }
            | Action::Notification { .. }
            | Action::Log { .. }
            | Action::Journal { .. } => {}
            Action::SwitchProfile { profile } => {
                let names: Vec<&str> = self
                    .play
                    .profiles
                    .profiles
                    .iter()
                    .map(|profile| profile.name.as_str())
                    .collect();
                rows.push(picker_row(
                    "profile",
                    &tr("Load profile"),
                    &names,
                    if self.play.unchosen {
                        usize::MAX
                    } else {
                        usize::from(*profile).saturating_sub(1)
                    },
                ));
                self.unchosen_row(rows);
            }
            Action::SetInput {
                input,
                value,
                control,
            } => {
                let choices = self.input_choices();
                let names: Vec<&str> = choices.iter().map(|(_, name)| name.as_str()).collect();
                let position = choices
                    .iter()
                    .position(|((id, action), _)| (id, action) == (input, control));
                if names.is_empty() {
                    rows.push(note_row(&tr(
                        "There are no input values yet; make one on the Input Values page.",
                    )));
                } else {
                    let position = position.unwrap_or(usize::MAX);
                    rows.push(picker_row("input", &tr("Action"), &names, position));
                    self.unchosen_row(rows);
                }
                if position.is_none() && !input.is_empty() {
                    rows.push(note_row(&tr(
                        "The input value or its action was deleted, so this does nothing.",
                    )));
                }
                if input.is_empty() && !names.is_empty() && !self.play.unchosen {
                    rows.push(note_row(&tr(
                        "No input value is chosen, so this does nothing.",
                    )));
                }
                if position.is_some() && control.is_empty() {
                    // i18n: the label of a number: what an output action sets an input value to
                    rows.push(decimal_row("input-value", &tr("Set it to"), *value, 5));
                }
            }
            Action::StartUnit { unit } => {
                // i18n: a unit of systemd, such as a service or a timer
                let label = trc("systemd", "Unit");
                rows.push(if coldplate_ipc::sandbox::host_closed() {
                    text_row("unit", &label, unit)
                } else {
                    // i18n: a button beside a text field: opens a list of the systemd units to choose one from
                    picked_row("unit", &label, unit, &tr("Choose Unit"))
                });
                rows.push(note_row(&if coldplate_ipc::sandbox::host_closed() {
                    tr(
                        "The name of a unit of your systemd, for example backup.service or \
                         backup.timer. This Flatpak may not start programs outside its sandbox, so \
                         the unit does not start; the event log says so.",
                    )
                } else {
                    tr(
                        "The name of a unit of your systemd, for example backup.service or \
                         backup.timer. It is started as systemctl --user start does, also from \
                         the Flatpak.",
                    )
                }));
            }
            Action::RunCommand { command } => {
                rows.push(picked_row(
                    "command",
                    &tr("Command line"),
                    command,
                    // i18n: a button beside a text field: opens the desktop's file dialog
                    &tr("Choose Program"),
                ));
                rows.push(note_row(&if coldplate_ipc::sandbox::host_closed() {
                    tr(
                        "A command line, run by the service. This Flatpak may not start programs \
                         outside its sandbox, so only what is inside it can run.",
                    )
                } else {
                    tr("A command line, run by the service, also from the Flatpak.")
                }));
            }
            Action::Computer { what } => {
                let offered = powers_offered(*what);
                let names: Vec<&str> = offered.iter().map(|power| power_name(*power)).collect();
                let position = offered
                    .iter()
                    .position(|power| power == what && !self.play.unchosen)
                    .unwrap_or(usize::MAX);
                rows.push(picker_row("power", &tr("System"), &names, position));
                self.unchosen_row(rows);
                let waiting = self
                    .selected_action()
                    .and_then(|index| self.play.waiting.get(index).cloned().flatten());
                if let Some(id) = waiting {
                    let name = self
                        .info(&id)
                        .map(|info| info.title.clone())
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| id.clone());
                    // i18n: on an output action that would shut down, restart, suspend or hibernate the computer; {0} is the name of a value
                    rows.push(note_row(&trf(
                        "Held back: \"{0}\" has not been read since the service started. This action runs once every value it reads has been read.",
                        &[&name],
                    )));
                }
            }
            Action::Email {
                account,
                to,
                to_name,
                ..
            } => {
                if mail.is_empty() {
                    rows.push(note_row(&tr(
                        "Accounts can be configured under Coldplate -> Accounts.",
                    )));
                } else {
                    rows.push(picker_row(
                        "account",
                        &tr("Account"),
                        &mail,
                        chosen(&mail, account),
                    ));
                }
                // i18n: the name an e-mail is addressed to, beside the address
                rows.push(text_row("to-name", &tr("Recipient name"), to_name));
                rows.push(text_row("to", &tr("Email address"), to));
            }
            Action::Mqtt {
                account,
                topic,
                retain,
                form,
                ..
            } => {
                if mqtt.is_empty() {
                    rows.push(note_row(&tr(
                        "Accounts can be configured under Coldplate -> Accounts.",
                    )));
                } else {
                    rows.push(picker_row(
                        "account",
                        &tr("Account"),
                        &mqtt,
                        chosen(&mqtt, account),
                    ));
                }
                rows.push(text_row("topic", &tr("MQTT topic"), topic));
                rows.push(choice_row(
                    "form",
                    // i18n: the label of what an MQTT message carries
                    &tr("Publish"),
                    &[
                        // i18n: what an MQTT message carries: an object in JSON with the action's name, the topic, the message and the values
                        tr_static("JSON with the values"),
                        // i18n: what an MQTT message carries: the message text alone
                        tr_static("The text only"),
                    ],
                    match form {
                        Payload::Json => 0,
                        Payload::Text => 1,
                    },
                ));
                rows.push(switch_row(
                    "retain",
                    &tr("The server keeps the message"),
                    *retain,
                ));
            }
        }
        self.message_rows(rows, action);
        rows.push(time_row(
            "delay",
            // i18n: the label of a span of time: how long an output action waits before it runs
            &tr("Delay output for"),
            u64::from(action.delay),
            &unnamed(&RUN_AFTER),
        ));
        rows.push(time_row(
            "limit",
            // i18n: the label of a span of time: an output action runs at most once in it
            &tr("Limit output interval"),
            u64::from(action.limit),
            &unnamed(&RUN_LIMIT),
        ));
        let again = action.repeat > 0;
        // i18n: a switch: whether an output action runs again while its condition holds
        rows.push(switch_row("again", &tr("Repeat output"), again));
        let repeat = if again { action.repeat } else { FIRST_REPEAT };
        rows.push(PropRow {
            refuse: !again,
            ..time_row(
                "repeat",
                &tr("Interval"),
                u64::from(repeat),
                &unnamed(&RUN_AGAIN),
            )
        });
        rows.push(switch_row("log", &tr("Note each run"), action.log));
        rows.push(note_row(&tr(
            "The runs are noted in the event log of the output actions. Its settings are on the \
             page Settings of Coldplate, under Event Log.",
        )));
        self.listed_rows(rows, action);
    }

    fn input_choices(&self) -> Vec<((String, String), String)> {
        let inputs = &self.play.inputs;
        let actions = inputs.iter().flat_map(|input| {
            let actions = input.controls.iter();
            let actions = actions.filter(|control| control.kind == ControlKind::Action);
            actions.map(|action| {
                (
                    (input.id.clone(), action.id.clone()),
                    format!("{} - {}", input.name, action.name),
                )
            })
        });
        let numbers = inputs.iter().map(|input| {
            (
                (input.id.clone(), String::new()),
                // i18n: an entry in the list of what an output action does; {0} is the name of an input value
                trf("Set \"{0}\" to a number", &[&input.name]),
            )
        });
        actions.chain(numbers).collect()
    }

    fn unchosen_row(&self, rows: &mut Vec<PropRow>) {
        if self.play.unchosen {
            // i18n: shown under an empty list in the settings of an output action; the tick is the button that keeps the changes
            rows.push(note_row(&tr(
                "Choose an entry first. The tick that keeps the changes then appears.",
            )));
        }
    }

    fn message_rows(&self, rows: &mut Vec<PropRow>, action: &OutputAction) {
        rows.push(picker_row(
            "category",
            // i18n: the label of the choice among Information, Success, Warning and Error
            &tr("Category"),
            &Category::ALL.map(Category::name),
            Category::ALL
                .iter()
                .position(|category| *category == action.category)
                .unwrap_or(0),
        ));
        if let Action::Sound { sound }
        | Action::Popup { sound, .. }
        | Action::Notification { sound, .. } = &action.action
        {
            rows.push(sound_row(
                "sound",
                &tr("Sound"),
                &sound_names(),
                sound_place(sound),
            ));
        }
        if let Action::Popup { seconds, .. } | Action::Notification { seconds, .. } = &action.action
        {
            rows.push(strict_row(
                "display-seconds",
                &tr("Display time in s"),
                f64::from(*seconds),
                1,
                0,
                (0.0, 86_400.0),
            ));
            rows.push(note_row(tr_static(
                if matches!(action.action, Action::Popup { .. }) {
                    tr_later(
                        "The message is marked with the category's colour and stays on the screen \
                         for the display time; with 0 it stays until it is dismissed.",
                    )
                } else {
                    tr_later(
                        "The notification is taken away after the display time; with 0 it is left until it is \
                         dismissed. An Error is critical for the desktop, the other categories are normal.",
                    )
                },
            )));
        }
        rows.push(text_row("name", &tr("Title"), &action.name));
        match &action.action {
            Action::Popup { title, text, .. } | Action::Notification { title, text, .. } => {
                rows.push(text_row("title", &tr("Heading"), title));
                rows.push(long_text_row("text", &tr("Message"), text));
            }
            Action::Log { text, .. } | Action::Journal { text, .. } => {
                rows.push(long_text_row("text", &tr("Message"), text));
            }
            Action::Email { subject, text, .. } => {
                rows.push(text_row("subject", &tr("Subject"), subject));
                rows.push(long_text_row("text", &tr("Message"), text));
            }
            Action::Mqtt { payload, .. } => {
                rows.push(text_row("payload", &tr("Message"), payload));
            }
            _ => rows.push(long_text_row("text", &tr("Message"), &action.message)),
        }
        // i18n: {value} and {name} are what the user types into a text: keep both exactly as they are
        rows.push(note_row(&tr(
            "In texts, {value} stands for the number at the trigger and {name} for the title.",
        )));
        if message_of(&mut action.action.clone()).is_none() {
            rows.push(note_row(&tr(
                "This action does not show the message. It is noted in the event log when \
                 \"Note each run\" is on here and \"Output Actions\" is on in the settings of the event log.",
            )));
        }
        if !matches!(action.action, Action::Journal { .. }) {
            return;
        }
        rows.push(note_row(&tr(
            "The message goes into the system's log, the journal, under the name \
             coldplate and at the level of the category, with the title of the action. \
             journalctl -t coldplate shows it.",
        )));
        if coldplate_ipc::sandbox::host_closed()
            && !std::path::Path::new("/run/systemd/journal/socket").exists()
        {
            rows.push(note_row(&tr(
                "This Flatpak finds no journal and may not start programs outside its sandbox, \
                 so the message cannot reach the system's log.",
            )));
        }
    }

    fn listed_rows(&self, rows: &mut Vec<PropRow>, action: &OutputAction) {
        let data = action.action.data();
        match &action.action {
            Action::Popup { .. }
            | Action::Notification { .. }
            | Action::Log { .. }
            | Action::Journal { .. }
            | Action::Email { .. } => {
                self.data_rows(rows, data);
                rows.push(note_row(&tr(
                    "Under the message stands each data source with its value and unit, \
                     after the line \u{201c}Sensors:\u{201d}.",
                )));
            }
            Action::Mqtt {
                form: Payload::Json,
                ..
            } => {
                self.data_rows(rows, data);
                rows.push(note_row(&tr(
                    "The message is published as one line of JSON: \
                     {\"Id\":…,\"Topic\":…,\"Title\":…,\"Message\":…,\"Data\":[…]}, with the title of \
                     the action as Id and Title, and in Data each data source with its Name, Id, Unit \
                     and Value; a value that cannot be read is \"NaN\".",
                )));
            }
            _ => {}
        }
    }

    pub(super) fn set_block_setting(&mut self, key: &str, text: &str) {
        let Some(id) = self
            .play
            .selected_block
            .filter(|_| self.play.form.is_some())
        else {
            return;
        };
        let editing_actions = self.editing_actions();
        let is_out = self
            .graph()
            .and_then(|graph| graph.block(id))
            .is_some_and(|block| block.kind == Kind::Out);
        if is_out {
            if editing_actions {
                self.set_action_setting(key, text);
            } else {
                self.set_sensor_setting(key, text);
            }
            return;
        }
        let decimal = self
            .graph_mut()
            .and_then(|graph| decimal_of(&mut graph.block_mut(id)?.kind, key))
            .map(|(number, range)| (*number, range));
        if let Some((old, range)) = decimal {
            if let Some(value) = self.decimal_set(text, old, range, 4)
                && let Some((number, _)) = self
                    .graph_mut()
                    .and_then(|graph| decimal_of(&mut graph.block_mut(id)?.kind, key))
            {
                *number = value;
            }
            self.refresh_blocks();
            return;
        }
        let number = text.trim().parse::<f64>().ok();
        let known = self.automatic_name(id);
        let Some(block) = self.graph_mut().and_then(|graph| graph.block_mut(id)) else {
            return;
        };
        if key == "block-name" {
            block.name = text.trim().chars().take(40).collect();
            self.send_edited();
            return;
        }
        let whole = |from: f64, to: f64| number.map(|value| value.clamp(from, to));
        match (&mut block.kind, key) {
            (Kind::Process { name }, "process") => {
                *name = sensor_import::cut(text.trim(), 100, 200)
            }
            (Kind::Source { value, .. }, "source-do") if text == "1" => {
                value.clear();
                if block.name == known {
                    block.name.clear();
                }
            }
            (Kind::Comment { text: comment, .. }, "comment") => {
                *comment = sensor_import::cut(text, 1000, 2000)
            }
            (Kind::Comment { width, .. }, "width") => {
                *width = whole(f64::from(COMMENT_WIDTHS.0), f64::from(COMMENT_WIDTHS.1))
                    .map_or(*width, |w| w as f32)
            }
            (Kind::Comment { height, .. }, "height") => {
                *height = whole(f64::from(COMMENT_HEIGHTS.0), f64::from(COMMENT_HEIGHTS.1))
                    .map_or(*height, |h| h as f32)
            }
            (Kind::Round { digits, .. }, "digits") => {
                *digits = whole(0.0, 6.0).map_or(*digits, |d| d as u8)
            }
            (Kind::Round { mode, .. }, "mode") => {
                *mode = match text {
                    "1" => Rounding::Down,
                    "2" => Rounding::Up,
                    _ => Rounding::Nearest,
                };
            }
            (
                Kind::Source {
                    fallback_seconds, ..
                },
                "fallback-seconds",
            ) => {
                *fallback_seconds = whole(0.0, 3600.0).map_or(*fallback_seconds, |s| s as u32);
            }
            (Kind::Source { missing, .. }, "missing") => {
                *missing = if text == "1" {
                    Missing::NoValue
                } else {
                    Missing::Fallback
                };
            }
            (Kind::Source { test_seconds, .. }, "test-seconds") => {
                *test_seconds = whole(1.0, 3600.0).map_or(*test_seconds, |s| s as u32);
            }
            (Kind::Table { steps, .. }, "steps") => *steps = text == "1",
            (Kind::Table { points, .. }, "point-add") => {
                if points.len() < 64 {
                    points.push((0.0, 0.0));
                }
            }
            (Kind::Table { points, .. }, key) => {
                let place = key
                    .strip_prefix("point")
                    .and_then(|rest| rest.strip_suffix("-remove"))
                    .and_then(|place| place.parse::<usize>().ok());
                if let Some(place) = place.filter(|place| points.len() > 2 && *place < points.len())
                {
                    points.remove(place);
                }
            }
            (
                Kind::Peak { seconds }
                | Kind::Lowest { seconds }
                | Kind::Average { seconds }
                | Kind::Trend { seconds }
                | Kind::LowPass { seconds, .. },
                "seconds",
            ) => *seconds = whole(1.0, 3600.0).map_or(*seconds, |s| s as u32),
            (Kind::OnDelay { seconds } | Kind::OffDelay { seconds }, "seconds") => {
                *seconds = whole(0.0, f64::from(LONGEST_DELAY)).map_or(*seconds, |s| s as u32);
            }
            (Kind::LowPass { damping, .. }, "damping") => {
                *damping = number.map_or(*damping, |hundredths| {
                    (hundredths / 100.0).clamp(0.0, 100.0)
                });
            }
            _ => return,
        }
        self.send_edited();
    }

    fn set_sensor_setting(&mut self, key: &str, text: &str) {
        let Some(index) = self.selected_sensor() else {
            return;
        };
        let sensor = &mut self.play.sensors[index];
        match key {
            "name" => {
                let name: String = text.trim().chars().take(60).collect();
                if name.is_empty() {
                    return;
                }
                sensor.name = name;
            }
            "unit" => {
                sensor.unit = text
                    .parse::<usize>()
                    .ok()
                    .and_then(|choice| Unit::ALL.get(choice).copied())
                    .unwrap_or(sensor.unit);
            }
            "keep" => sensor.keep = text == "1",
            "active" => sensor.active = text == "1",
            _ => return,
        }
        self.send_sensors();
    }

    fn set_action_setting(&mut self, key: &str, text: &str) {
        let Some(index) = self.selected_action() else {
            return;
        };
        let old = match self.play.actions[index].action {
            Action::SetInput { value, .. } if key == "input-value" => Some(value),
            _ => None,
        };
        let set_to = match old {
            Some(old) => match self.decimal_set(text, old, WIDE, usize::from(MOST_DECIMALS)) {
                Some(value) => value,
                None => return,
            },
            None => 0.0,
        };
        let number = text.trim().parse::<f64>().ok();
        let choice = text.trim().parse::<usize>().ok();
        let time = match key {
            "delay" => Some(unnamed(&RUN_AFTER)),
            "limit" => Some(unnamed(&RUN_LIMIT)),
            "repeat" => Some(unnamed(&RUN_AGAIN)),
            _ => None,
        };
        let time = match time {
            Some(presets) => match self.time_set(text, &presets, (0, 86_400)) {
                Some(time) => time as u32,
                None => return,
            },
            None => 0,
        };
        let mail: Vec<String> = self
            .play
            .accounts
            .mail
            .iter()
            .map(|account| account.name.clone())
            .collect();
        let mqtt: Vec<String> = self
            .play
            .accounts
            .mqtt
            .iter()
            .map(|account| account.name.clone())
            .collect();
        let inputs = self.input_choices();
        let profile_count = self.play.profiles.profiles.len();
        let action = &mut self.play.actions[index];
        let seconds =
            |current: u32| number.map_or(current, |seconds| seconds.clamp(0.0, 86_400.0) as u32);
        let line = |text: &str| text.trim().chars().take(500).collect::<String>();
        let mut preview = None;
        match (key, &mut action.action) {
            ("action", _) => {
                let kind = choice.unwrap_or(0);
                if kind != action.action.kind() {
                    let left = &mut self.play.left_actions;
                    let known = left.iter().find(|left| left.kind() == kind).cloned();
                    let fresh = known.is_none();
                    let next = known.unwrap_or_else(|| Action::of_kind(kind));
                    let mut before = std::mem::replace(&mut action.action, next);
                    let told = match message_of(&mut before) {
                        Some(text) => text.clone(),
                        None => std::mem::take(&mut action.message),
                    };
                    left.retain(|left| left.kind() != before.kind());
                    if !std::mem::take(&mut self.play.unchosen) {
                        left.push(before);
                    }
                    let sources = left.iter_mut().rev().find_map(|left| {
                        let data = left.data().to_vec();
                        message_of(left).map(|_| data)
                    });
                    match message_of(&mut action.action) {
                        Some(message) => {
                            if !fresh || !told.is_empty() {
                                *message = told;
                            }
                            if let (Some(data), Some(sources)) = (action.action.data_mut(), sources)
                            {
                                *data = sources;
                            }
                        }
                        None => action.message = told,
                    }
                    match &mut action.action {
                        _ if !fresh => {}
                        Action::Email { account, .. } => {
                            *account = mail.first().cloned().unwrap_or_default()
                        }
                        Action::Mqtt { account, .. } => {
                            *account = mqtt.first().cloned().unwrap_or_default()
                        }
                        Action::SetInput { .. }
                        | Action::SwitchProfile { .. }
                        | Action::Computer { .. } => self.play.unchosen = true,
                        _ => {}
                    }
                }
            }
            ("active", _) => action.active = text == "1",
            ("name", _) => {
                let name = text.trim().chars().take(60).collect::<String>();
                if name.is_empty() {
                    return;
                }
                action.name = name;
            }
            ("delay", _) => action.delay = time,
            ("limit", _) => action.limit = time,
            ("repeat", _) => action.repeat = time,
            ("again", _) => action.repeat = if text == "1" { FIRST_REPEAT } else { 0 },
            ("log", _) => action.log = text == "1",
            ("category", _) => {
                if let Some(category) = choice.and_then(|choice| Category::ALL.get(choice)) {
                    action.category = *category;
                }
            }
            (
                "display-seconds",
                Action::Popup { seconds: shown, .. } | Action::Notification { seconds: shown, .. },
            ) => *shown = seconds(*shown),
            (
                "sound",
                Action::Popup { sound, .. }
                | Action::Notification { sound, .. }
                | Action::Sound { sound },
            ) => {
                let Some(name) =
                    choice.and_then(|choice| coldplate_engine::sounds::NAMES.get(choice))
                else {
                    return;
                };
                *sound = (*name).to_string();
                preview = Some(sound.clone());
            }
            (
                "sound-play",
                Action::Popup { sound, .. }
                | Action::Notification { sound, .. }
                | Action::Sound { sound },
            ) => {
                let sound = sound.clone();
                self.send(Request::PlaySound { sound }, Awaiting::Other);
                return;
            }
            ("unit", Action::StartUnit { unit }) => *unit = text.trim().chars().take(256).collect(),
            ("title", Action::Popup { title, .. } | Action::Notification { title, .. }) => {
                *title = line(text)
            }
            (
                "text",
                Action::Popup { text: message, .. }
                | Action::Notification { text: message, .. }
                | Action::Log { text: message, .. }
                | Action::Journal { text: message, .. }
                | Action::Email { text: message, .. },
            ) => *message = text.chars().take(1500).collect(),
            (
                "text",
                Action::None
                | Action::Sound { .. }
                | Action::SwitchProfile { .. }
                | Action::SetInput { .. }
                | Action::RunCommand { .. }
                | Action::StartUnit { .. }
                | Action::Computer { .. },
            ) => {
                action.message = text.chars().take(1500).collect();
            }
            ("profile", Action::SwitchProfile { profile }) => {
                if let Some(choice) = choice {
                    *profile = (choice + 1).clamp(1, profile_count) as u8;
                    self.play.unchosen = false;
                }
            }
            ("input", Action::SetInput { input, control, .. }) => {
                if let Some((chosen, _)) = choice.and_then(|choice| inputs.get(choice)) {
                    (*input, *control) = chosen.clone();
                    self.play.unchosen = false;
                }
            }
            ("input-value", Action::SetInput { value, .. }) => {
                *value = set_to;
            }
            ("command", Action::RunCommand { command }) => {
                *command = text.trim().chars().take(LONGEST_COMMAND).collect()
            }
            ("power", Action::Computer { what }) => {
                let offered = powers_offered(*what);
                if let Some(power) = choice.and_then(|choice| offered.get(choice)) {
                    *what = *power;
                    self.play.unchosen = false;
                }
            }
            ("account", Action::Email { account, .. }) => {
                if let Some(name) = choice.and_then(|choice| mail.get(choice)) {
                    account.clone_from(name);
                }
            }
            ("account", Action::Mqtt { account, .. }) => {
                if let Some(name) = choice.and_then(|choice| mqtt.get(choice)) {
                    account.clone_from(name);
                }
            }
            ("to", Action::Email { to, .. }) => *to = line(text),
            ("to-name", Action::Email { to_name, .. }) => *to_name = line(text),
            ("subject", Action::Email { subject, .. }) => *subject = line(text),
            ("topic", Action::Mqtt { topic, .. }) => *topic = line(text),
            ("payload", Action::Mqtt { payload, .. }) => *payload = line(text),
            ("retain", Action::Mqtt { retain, .. }) => *retain = text == "1",
            ("form", Action::Mqtt { form, .. }) => {
                *form = match choice {
                    Some(0) => Payload::Json,
                    Some(1) => Payload::Text,
                    _ => return,
                }
            }
            (key, chosen) if key.starts_with("data") => {
                let place = key
                    .strip_prefix("data")
                    .and_then(|rest| rest.strip_suffix("-remove"))
                    .and_then(|place| place.parse::<usize>().ok());
                match (place, chosen.data_mut()) {
                    (Some(place), Some(data)) if place < data.len() => {
                        data.remove(place);
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        self.send_actions();
        if let Some(sound) = preview {
            self.send(Request::PlaySound { sound }, Awaiting::Other);
        }
    }
}

fn file_stem(name: &str, fallback: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if stem.chars().all(|c| c == '_') {
        fallback.to_string()
    } else {
        stem
    }
}

fn slider_steps(input: &InputValue) -> f64 {
    ((input.maximum - input.minimum) / input.step())
        .round()
        .clamp(1.0, SLIDER_STEPS)
}

/// A click beside the handle moves an input by 1, as on an overview page, or by
/// a hundredth of a smaller range: 1 of an output scale from 0 to 2 stops a fan.
fn click_steps(input: &InputValue) -> i32 {
    let range = input.maximum - input.minimum;
    let click = (range / 100.0).min(1.0);
    (slider_steps(input) * click / range).round().max(1.0) as i32
}

fn decimal_of<'a>(kind: &'a mut Kind, key: &str) -> Option<(&'a mut f64, (f64, f64))> {
    let positive = (0.0, WIDE.1);
    Some(match (kind, key) {
        (Kind::Constant { value }, "value") => (value, WIDE),
        (Kind::Random { minimum, .. } | Kind::Limit { minimum, .. }, "minimum") => (minimum, WIDE),
        (Kind::Random { maximum, .. } | Kind::Limit { maximum, .. }, "maximum") => (maximum, WIDE),
        (Kind::Source { fallback, .. }, "fallback") => (fallback, WIDE),
        (Kind::Source { test_value, .. }, "test-value") => (test_value, WIDE),
        (Kind::Rate { rise, .. }, "rise") => (rise, positive),
        (Kind::Rate { fall, .. }, "fall") => (fall, positive),
        (Kind::Hysteresis { on, .. }, "on") => (on, WIDE),
        (Kind::Hysteresis { off, .. }, "off") => (off, WIDE),
        (Kind::Table { points, .. }, key) => {
            let (place, side) = key.strip_prefix("point")?.split_once('-')?;
            let point = points.get_mut(place.parse::<usize>().ok()?)?;
            match side {
                "in" => (&mut point.0, WIDE),
                "out" => (&mut point.1, WIDE),
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn message_of(action: &mut Action) -> Option<&mut String> {
    match action {
        Action::Popup { text, .. }
        | Action::Notification { text, .. }
        | Action::Log { text, .. }
        | Action::Journal { text, .. }
        | Action::Email { text, .. }
        | Action::Mqtt { payload: text, .. } => Some(text),
        _ => None,
    }
}

fn table_line(points: &[(f64, f64)], steps: bool) -> String {
    use std::fmt::Write as _;
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let span = |of: fn(&(f64, f64)) -> f64| {
        let low = sorted.iter().map(of).fold(f64::MAX, f64::min);
        let high = sorted.iter().map(of).fold(f64::MIN, f64::max);
        (low, high - low)
    };
    let (across, up) = (span(|point| point.0), span(|point| point.1));
    let at = |value: f64, (low, wide): (f64, f64)| {
        if wide > 0.0 {
            (value - low) / wide * 1000.0
        } else {
            500.0
        }
    };
    let mut line = String::new();
    let mut last = None;
    for point in &sorted {
        let (x, y) = (at(point.0, across), 1000.0 - at(point.1, up));
        let _ = match last {
            None if across.1 > 0.0 => write!(line, "M{x:.1} {y:.1}"),
            None => write!(line, "M0 {y:.1} L{x:.1} {y:.1}"),
            Some(before) if steps => write!(line, " L{x:.1} {before:.1} L{x:.1} {y:.1}"),
            Some(_) => write!(line, " L{x:.1} {y:.1}"),
        };
        last = Some(y);
    }
    if let Some(y) = last.filter(|_| across.1 <= 0.0) {
        let _ = write!(line, " L1000 {y:.1}");
    }
    line
}
