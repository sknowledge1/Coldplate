use coldplate_ipc::graph::{Block, Graph, Kind, LONGEST_SPAN};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::play::{MOST_DATA, MOST_DECIMALS};
use coldplate_ipc::{Action, InputValue, OutputAction, Request, VirtualSensor};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::Controller;
use super::props::{decimal_text, typed_decimal};
use crate::{Play, UnitRow};

pub(super) enum Before {
    Sensor(VirtualSensor),
    Action(usize, OutputAction),
}

pub(super) fn wider_than_before(request: &Request) -> bool {
    let wider = |graph: &Graph| {
        graph.blocks.iter().any(|block| match &block.kind {
            Kind::OnDelay { seconds } | Kind::OffDelay { seconds } => *seconds > LONGEST_SPAN,
            Kind::Process { name } => !name.is_empty() || !block.name.is_empty(),
            _ => false,
        })
    };
    match request {
        Request::SetInputs { inputs, .. } => inputs.iter().any(|input: &InputValue| {
            input.decimals >= MOST_DECIMALS || input.unit.newer_name().is_some()
        }),
        Request::SetVirtualSensors { sensors, .. } => sensors
            .iter()
            .any(|sensor| sensor.unit.newer_name().is_some() || wider(&sensor.graph)),
        Request::SetActions { actions, .. } => actions.iter().any(|action| {
            let listed = !matches!(action.action, Action::Email { .. } | Action::Mqtt { .. })
                && !action.action.data().is_empty();
            listed || !action.message.is_empty() || wider(&action.graph)
        }),
        Request::SetExports { exports, .. } => exports.iter().any(|export| !export.layout.is_own()),
        Request::ExportChart { .. } => true,
        _ => false,
    }
}

fn renamable(id: &str) -> bool {
    super::aquaero::slot(id).is_some() || id.starts_with("host/aquaero4/")
}

fn limit_text(limit: f64) -> String {
    let text = decimal_text(limit, usize::from(MOST_DECIMALS));
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Output actions, device settings, pages and files keep naming what was
/// deleted, so an ID is never given out twice.
pub(super) fn new_id(stem: &str) -> String {
    format!("{stem}-{:016x}", coldplate_engine::random_number())
}

pub(super) const LONGEST_COMMAND: usize = 1000;

/// A path as one word of a shell's command line. The two names a run fills in
/// are taken apart, so a file whose name holds one is still found.
fn command_word(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if path.chars().all(plain) {
        return path.to_string();
    }
    let quoted = path
        .replace('\'', "'\\''")
        .replace("{value}", "{''value}")
        .replace("{name}", "{''name}");
    format!("'{quoted}'")
}

impl Controller {
    pub(super) fn decimal_set(
        &mut self,
        text: &str,
        old: f64,
        range: (f64, f64),
        places: usize,
    ) -> Option<f64> {
        let number = typed_decimal(text, old, range, places);
        if number.is_none() {
            // i18n: {0} is the smallest and {1} the largest number a field takes
            self.problem(&trf(
                "This number can be {0} to {1}, so the old one stays.",
                &[&limit_text(range.0), &limit_text(range.1)],
            ));
        }
        number
    }

    fn show_form(&self, open: bool) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Play>().set_form_open(open);
        }
    }

    pub(super) fn open_form(&mut self, id: i32) {
        if self.play.form.is_some() {
            return;
        }
        self.play.forms_opened += 1;
        let before = if self.editing_actions() {
            self.selected_action()
                .map(|index| Before::Action(index, self.play.actions[index].clone()))
        } else {
            self.selected_sensor()
                .map(|index| Before::Sensor(self.play.sensors[index].clone()))
        };
        let Some(before) = before else {
            return;
        };
        match id {
            -1 => self.select_output(),
            -2 => {}
            id => self.play.selected_block = u32::try_from(id).ok(),
        }
        let known = |id| self.graph().is_some_and(|graph| graph.block(id).is_some());
        if !self.play.selected_block.is_some_and(known) {
            return;
        }
        self.play.chose_no_block = false;
        self.play.form = Some(before);
        self.play.left_actions.clear();
        self.play.unchosen = false;
        self.refresh_blocks();
        self.show_form(true);
    }

    pub(super) fn leave_form(&mut self) {
        match self.play.form.take() {
            Some(Before::Sensor(before)) => {
                let known = |sensor: &&mut VirtualSensor| sensor.id == before.id;
                if let Some(sensor) = self.play.sensors.iter_mut().find(known) {
                    *sensor = before;
                }
            }
            Some(Before::Action(index, before)) => {
                if let Some(action) = self.play.actions.get_mut(index) {
                    *action = before;
                }
            }
            None => return,
        }
        self.play.unchosen = false;
        self.show_form(false);
        self.refresh_play();
    }

    pub(super) fn keep_form(&mut self) {
        if self.play.unchosen {
            return;
        }
        let changed = match self.play.form.take() {
            Some(Before::Sensor(before)) => {
                let known = |sensor: &&VirtualSensor| sensor.id == before.id;
                self.play.sensors.iter().find(known) != Some(&before)
            }
            Some(Before::Action(index, before)) => self.play.actions.get(index) != Some(&before),
            None => return,
        };
        self.show_form(false);
        if changed {
            self.send_edited();
        } else {
            self.refresh_play();
        }
    }

    fn form_lost(&mut self) {
        self.play.form = None;
        self.play.unchosen = false;
        self.show_form(false);
        self.problem(&tr(
            "This entry was deleted in another place, so its settings are closed.",
        ));
    }

    pub(super) fn bring_sensors(&mut self, mut sensors: Vec<VirtualSensor>) {
        let mut place = None;
        if let Some(Before::Sensor(before)) = &mut self.play.form {
            place = sensors.iter().position(|sensor| sensor.id == before.id);
            let edited = self.play.sensors.iter().find(|s| s.id == before.id);
            if let (Some(place), Some(edited)) = (place, edited) {
                *before = std::mem::replace(&mut sensors[place], edited.clone());
            } else {
                self.form_lost();
            }
        }
        self.play.sensors = sensors;
        if let (Some(place), Some(window)) = (place, self.window.upgrade()) {
            window.global::<Play>().set_selected_sensor(place as i32);
        }
    }

    pub(super) fn bring_actions(&mut self, mut actions: Vec<OutputAction>) {
        let mut place = None;
        if let Some(Before::Action(index, before)) = &mut self.play.form {
            let same = actions.len() == self.play.actions.len();
            place = Some(*index)
                .filter(|&index| same || actions.get(index) == Some(before))
                .or_else(|| actions.iter().position(|action| action == before));
            let edited = self.play.actions.get(*index);
            if let (Some(place), Some(edited)) = (place, edited) {
                let id = actions[place].id.clone();
                *before = std::mem::replace(&mut actions[place], edited.clone());
                actions[place].id = id;
                *index = place;
            } else {
                self.form_lost();
            }
        }
        self.play.actions = actions;
        if let (Some(place), Some(window)) = (place, self.window.upgrade()) {
            window.global::<Play>().set_selected_action(place as i32);
        }
    }

    fn name_from(&self, id: &str) -> String {
        let info = self.info(id).filter(|_| !renamable(id));
        info.map_or_else(String::new, |info| info.name.chars().take(40).collect())
    }

    pub(super) fn automatic_name(&self, block: u32) -> String {
        let block = self.graph().and_then(|graph| graph.block(block));
        block.map_or_else(String::new, |block| match &block.kind {
            Kind::Source { value, .. } => self.name_from(value),
            _ => String::new(),
        })
    }

    pub(super) fn form_source(&mut self, id: &str) {
        if self.play.form.is_none() {
            return;
        }
        let name = self.name_from(id);
        let block = self.play.selected_block;
        let actions = self.editing_actions();
        let known = block.map_or_else(String::new, |id| self.automatic_name(id));
        let Some(block) = block.and_then(|id| self.graph_mut()?.block_mut(id)) else {
            return;
        };
        match &mut block.kind {
            Kind::Source { value, .. } => {
                *value = id.to_string();
                if block.name.is_empty() || block.name == known {
                    block.name = name;
                }
            }
            Kind::Out if actions => {
                let index = self.selected_action();
                let data = index.and_then(|index| self.play.actions[index].action.data_mut());
                if let Some(data) = data
                    && data.len() < MOST_DATA
                    && !data.iter().any(|known| known == id)
                {
                    data.push(id.to_string());
                }
            }
            _ => return,
        }
        self.refresh_blocks();
    }

    pub(super) fn form_data(&self) -> Vec<String> {
        self.selected_action()
            .map(|index| self.play.actions[index].action.data().to_vec())
            .unwrap_or_default()
    }

    pub(super) fn list_programs(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let mut names: Vec<String> = coldplate_engine::effects::own_names()
            .unwrap_or_default()
            .into_iter()
            .filter(|name| !name.is_empty())
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        let names: Vec<SharedString> = names.into_iter().map(SharedString::from).collect();
        window
            .global::<Play>()
            .set_programs(ModelRc::new(VecModel::from(names)));
    }

    pub(super) fn list_units(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<Play>();
        if play.get_units_looking() {
            return;
        }
        play.set_units_looking(true);
        play.set_units(ModelRc::default());
        let weak = self.window.clone();
        std::thread::spawn(move || {
            let units = crate::units::own();
            let _ = weak.upgrade_in_event_loop(move |window| {
                let rows: Vec<UnitRow> = units
                    .into_iter()
                    .map(|(name, description)| UnitRow {
                        name: name.into(),
                        description: description.into(),
                    })
                    .collect();
                let play = window.global::<Play>();
                play.set_units(ModelRc::new(VecModel::from(rows)));
                play.set_units_looking(false);
            });
        });
    }

    /// The output action whose command line is open, if one is, and which opening
    /// of the form that is.
    pub fn open_command(&self) -> Option<(usize, u64)> {
        let index = self.selected_action()?;
        let open = self.window.upgrade()?.global::<Play>().get_form_open();
        let runs = matches!(
            self.play.actions.get(index)?.action,
            Action::RunCommand { .. }
        );
        (open && runs).then_some((index, self.play.forms_opened))
    }

    pub fn program_chosen(&mut self, asked: (usize, u64), path: &std::path::Path) {
        if self.open_command() != Some(asked) {
            return;
        }
        match path.to_str().map(command_word) {
            Some(word) if word.chars().count() <= LONGEST_COMMAND => {
                self.set_block_setting("command", &word);
            }
            _ => self.problem(&tr(
                "Coldplate cannot use the path of this program. Move it to a shorter one.",
            )),
        }
    }

    pub(super) fn duplicate_block(&mut self) {
        let Some(selected) = self.play.selected_block else {
            return;
        };
        let Some(graph) = self.graph_mut() else {
            return;
        };
        let Some(block) = graph
            .block(selected)
            .filter(|block| block.kind != Kind::Out)
        else {
            return;
        };
        let id = graph.free_id();
        let twin = Block {
            id,
            x: block.x + 30.0,
            y: block.y + 30.0,
            ..block.clone()
        };
        graph.blocks.push(twin);
        self.play.selected_block = Some(id);
        self.send_edited();
    }

    pub(super) fn copy_item(&mut self, kind: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let play = window.global::<Play>();
        match kind {
            0 => {
                let Some(index) = self.selected_input() else {
                    return;
                };
                let mut copy = self.play.inputs[index].clone();
                copy.id = new_id("input");
                self.play.inputs.push(copy);
                play.set_selected_input(self.play.inputs.len() as i32 - 1);
                self.send_inputs();
            }
            1 => {
                let Some(index) = self.selected_sensor() else {
                    return;
                };
                let mut copy = self.play.sensors[index].clone();
                copy.id = new_id("sensor");
                self.play.sensors.push(copy);
                play.set_selected_sensor(self.play.sensors.len() as i32 - 1);
                self.select_output();
                self.send_sensors();
            }
            _ => {
                let Some(index) = self.selected_action() else {
                    return;
                };
                let mut copy = self.play.actions[index].clone();
                copy.active = false;
                copy.id.clear();
                self.play.actions.push(copy);
                play.set_selected_action(self.play.actions.len() as i32 - 1);
                self.select_output();
                self.send_actions();
            }
        }
    }

    pub(super) fn switch_item(&mut self, kind: i32, on: bool) {
        match kind {
            0 => {
                if let Some(index) = self.selected_input() {
                    self.play.inputs[index].active = on;
                    self.send_inputs();
                }
            }
            1 => {
                if let Some(index) = self.selected_sensor() {
                    self.play.sensors[index].active = on;
                    self.send_sensors();
                }
            }
            _ => {
                if let Some(index) = self.selected_action() {
                    self.play.actions[index].active = on;
                    self.send_actions();
                }
            }
        }
    }
}
