use std::collections::HashMap;

use coldplate_engine::readings::Source;
use coldplate_ipc::quadro::{NameChange, name_changes, renamed};
use coldplate_ipc::{
    hex,
    i18n::{tr, trf},
    values::{NO_VALUE, ValueInfo},
};
use coldplate_proto::quadro::{NameSlot, Names, SoftwareSensor, TemperatureSensor};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use super::write::{Found, Step};
use super::{Controller, Edit, source};
use crate::controller::sync;
use crate::{App, ChannelName, DeviceView, SourceChoice};

fn channel(slot: NameSlot) -> (i32, String) {
    match slot {
        NameSlot::Fan(fan) => (0, trf("Fan {0}", &[&fan.number()])),
        NameSlot::TemperatureSensor(sensor) => (1, source(sensor.index() as i32)),
        NameSlot::Flow => (1, source(4)),
        NameSlot::SoftwareSensor(sensor) => (2, source(sensor.index() as i32 + 5)),
        NameSlot::LedController(led) => (3, trf("LED controller {0}", &[&led.number()])),
        NameSlot::Strip => (3, tr("RGBpx strip")),
    }
}

fn given(names: Option<&Names>, slot: NameSlot) -> Option<String> {
    let value = names?.get(slot);
    let name = value.trim();
    (!name.is_empty() && !name.chars().any(char::is_control)).then(|| name.to_owned())
}

/// The name of a channel, or what it is without one.
pub(super) fn shown(names: Option<&Names>, slot: NameSlot) -> String {
    given(names, slot).unwrap_or_else(|| channel(slot).1)
}

pub(super) fn numbered(names: Option<&Names>, slot: NameSlot) -> String {
    let label = channel(slot).1;
    match given(names, slot) {
        Some(name) if name != label => format!("{name} ({label})"),
        _ => label,
    }
}

fn changes(app: &App) -> Vec<NameChange> {
    app.get_channel_names()
        .iter()
        .filter(|row| row.value != row.saved && row.problem.is_empty())
        .map(|row| NameChange {
            slot: row.key.to_string(),
            name: row.value.to_string(),
        })
        .collect()
}

impl Controller {
    pub(in crate::controller) fn channel_label(&self, key: &str, label: &str) -> String {
        let Some(names) = &self.quadro.names else {
            return label.to_owned();
        };
        let slot = if let Some(n) = key.strip_prefix("temp") {
            n.parse()
                .ok()
                .and_then(TemperatureSensor::from_number)
                .map(NameSlot::TemperatureSensor)
        } else if key == "flow1" {
            Some(NameSlot::Flow)
        } else {
            key.parse().ok()
        };
        slot.and_then(|slot| given(Some(names), slot))
            .unwrap_or_else(|| label.to_owned())
    }

    pub(in crate::controller) fn show_quadro_sources(&self, prefix: &str) {
        let sensors = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<App>().get_other_view() == DeviceView::Sensors);
        let text = |info: &ValueInfo, slot: &str| match self.reading(&info.id) {
            None if sensors && slot.starts_with("soft") => NO_VALUE.to_owned(),
            value => self.value_text(info, value),
        };
        let mut readings: HashMap<_, _> = self
            .catalogue
            .iter()
            .filter_map(|info| {
                let slot = info.id.strip_prefix(prefix)?;
                (!slot.starts_with("fan")).then(|| (slot, text(info, slot)))
            })
            .collect();
        let names = self.quadro.names.as_ref();
        let rows = TemperatureSensor::all()
            .map(NameSlot::TemperatureSensor)
            .chain([NameSlot::Flow])
            .chain(SoftwareSensor::all().map(NameSlot::SoftwareSensor))
            .zip(0..)
            .map(|(slot, raw)| {
                let key = match raw {
                    0..=3 => format!("temp{}", raw + 1),
                    4 => "flow1".to_owned(),
                    _ => format!("soft{}", raw - 4),
                };
                SourceChoice {
                    raw,
                    name: given(names, slot).unwrap_or_else(|| source(raw)).into(),
                    value: readings.remove(key.as_str()).unwrap_or_default().into(),
                }
            })
            .collect();
        sync(&self.models.quadro_sources, rows);
    }

    pub(in crate::controller) fn name_request_failed(&mut self, query: u32, message: String) {
        let writing = self.quadro.writes.iter().any(|w| w.asks(query));
        if writing || self.quadro.view == Some(DeviceView::Names) {
            self.quadro_failed(query, message);
        } else if self.quadro.query == query
            && self.quadro.target.is_some()
            && let Some(window) = self.window.upgrade()
        {
            window.global::<App>().set_channel_error(message.into());
        }
    }

    pub(in crate::controller) fn quadro_names(
        &mut self,
        serial: &str,
        query: u32,
        report: Result<String, String>,
        previous: Option<String>,
    ) {
        let names =
            |text: String| hex::decode(&text).and_then(|bytes| Names::from_report(&bytes).ok());
        let result = report.and_then(|text| {
            names(text).ok_or_else(|| tr("The service sent an invalid QUADRO names report."))
        });
        let arrived = match result {
            Ok(arrived) => arrived,
            Err(error) => return self.name_request_failed(query, error),
        };
        let previous = previous.and_then(names);
        let found = Found::Names(arrived.clone(), previous.clone());
        if self.quadro_answered(serial, query, &found) {
            return self.refresh_other_readings();
        }
        let Some(target) = self
            .quadro
            .target
            .clone()
            .filter(|t| t.serial == serial && query == self.quadro.query)
        else {
            return;
        };
        if self.quadro.names.is_some() {
            return;
        }
        self.quadro.reads.names = Some(query);
        if let Some(before) = previous {
            let after = arrived.clone();
            self.quadro
                .previous_names
                .insert(target, Edit { before, after });
        }
        self.quadro.names = Some(arrived);
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_channel_error("".into());
            if self.quadro.view == Some(DeviceView::Names) {
                app.set_reading_setup(false);
            }
        }
        self.show_names();
        self.refresh_other_readings();
    }

    /// Puts the names on the page. A name being typed stays as it is.
    pub(super) fn show_names(&self) {
        let (Some(window), Some(names), Some(target)) = (
            self.window.upgrade(),
            &self.quadro.names,
            &self.quadro.target,
        ) else {
            return;
        };
        let app = window.global::<App>();
        self.show_quadro_sources(&format!("host/{}", Source::quadro(&target.serial).prefix));
        self.show_lighting(&app);
        let previous = self.kept_names();
        let shown = app.get_channel_names();
        let rows = NameSlot::all()
            .into_iter()
            .enumerate()
            .map(|(place, slot)| {
                let (group, label) = channel(slot);
                let saved: SharedString = names.get(slot).into();
                let typed = shown.row_data(place).filter(|row| row.value != row.saved);
                ChannelName {
                    key: slot.to_string().into(),
                    group,
                    label: label.into(),
                    value: typed.as_ref().map_or(&saved, |row| &row.value).clone(),
                    problem: typed.map(|row| row.problem).unwrap_or_default(),
                    previous: previous
                        .map(|before| before.get(slot).into())
                        .unwrap_or_default(),
                    can_restore: previous.is_some_and(|before| before.get(slot) != names.get(slot)),
                    saved,
                }
            });
        if shown.row_count() == NameSlot::all().len() {
            for (place, row) in rows.enumerate() {
                if shown.row_data(place).as_ref() != Some(&row) {
                    shown.set_row_data(place, row);
                }
            }
        } else {
            let rows: Vec<_> = rows.collect();
            app.set_channel_names(ModelRc::new(slint::VecModel::from(rows)));
        }
        if self.quadro.view == Some(DeviceView::Names) {
            app.set_can_restore_setup(previous.is_some());
        }
    }

    fn kept_names(&self) -> Option<&Names> {
        let names = self.quadro.names.as_ref()?;
        let edit = self
            .quadro
            .previous_names
            .get(self.quadro.target.as_ref()?)?;
        let whole = renamed(names, &name_changes(names, &edit.before)).ok()?;
        (edit.after == *names && whole == edit.before).then_some(&edit.before)
    }

    pub(super) fn undo_names(&mut self, app: &App) {
        let (Some(before), Some(after)) = (self.quadro.names.clone(), self.kept_names().cloned())
        else {
            return;
        };
        app.set_channel_names(ModelRc::default());
        let changes = name_changes(&before, &after);
        self.write_names(Edit { before, after }, changes);
        self.send_quadro();
    }

    pub(in crate::controller) fn edit_channel(&mut self, index: i32, name: SharedString) {
        let (Some(window), Some(names)) = (self.window.upgrade(), &self.quadro.names) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_name_quadro() {
            return;
        }
        let rows = app.get_channel_names();
        let Some(mut row) = rows.row_data(index as usize) else {
            return;
        };
        let Ok(slot) = row.key.parse::<NameSlot>() else {
            return;
        };
        row.value = name;
        row.problem = if row.value == row.saved {
            SharedString::default()
        } else {
            names
                .clone()
                .set(slot, &row.value)
                .err()
                .map(|e| e.to_string().into())
                .unwrap_or_default()
        };
        rows.set_row_data(index as usize, row);
        app.set_saved_setup(false);
        self.write_later();
    }

    pub(in crate::controller) fn typed_name(&self) -> bool {
        self.window
            .upgrade()
            .is_some_and(|window| !changes(&window.global::<App>()).is_empty())
    }

    /// Why a name on the page cannot be sent.
    pub(super) fn refused_name(&self) -> Option<String> {
        self.quadro.names.as_ref()?;
        let rows = self.window.upgrade()?.global::<App>().get_channel_names();
        let refused = rows.iter().find(|row| !row.problem.is_empty())?;
        Some(refused.problem.into())
    }

    pub(super) fn queue_names(&mut self, app: &App) {
        let Some(before) = self.quadro.names.clone() else {
            return;
        };
        let changes = changes(app);
        if changes.is_empty() {
            return;
        }
        match renamed(&before, &changes) {
            Ok(after) => {
                let rows = app.get_channel_names();
                for (place, mut row) in rows.iter().enumerate() {
                    if row.value != row.saved && row.problem.is_empty() {
                        row.saved = row.value.clone();
                        rows.set_row_data(place, row);
                    }
                }
                self.write_names(Edit { before, after }, changes);
            }
            Err(error) => app.set_channel_error(error.into()),
        }
    }

    fn write_names(&mut self, edit: Edit<Names>, changes: Vec<NameChange>) {
        self.queue_step(Step::Names { edit, changes });
        self.show_names();
    }
}
