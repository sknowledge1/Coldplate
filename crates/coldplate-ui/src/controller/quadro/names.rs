use std::collections::HashMap;

use coldplate_engine::readings::Source;
use coldplate_ipc::quadro::{NameChange, name_changes, renamed};
use coldplate_ipc::{
    Request, hex,
    i18n::{tr, trf},
    values::{NO_VALUE, ValueInfo},
};
use coldplate_proto::quadro::{NameSlot, Names, SoftwareSensor, TemperatureSensor};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use super::{Controller, Edit, Pending, show_review, source};
use crate::controller::sync;
use crate::{App, ChannelName, DeviceView, QuadroChange, SourceChoice};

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
        .filter(|row| row.value != row.saved)
        .map(|row| NameChange {
            slot: row.key.to_string(),
            name: row.value.to_string(),
        })
        .collect()
}

fn quoted(name: &str) -> SharedString {
    if name.is_empty() {
        tr("default label").into()
    } else {
        // i18n: {0} is a name the user gave, in the quotation marks of the language
        trf("“{0}”", &[&name]).into()
    }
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
        if self.quadro.pending.contains_key(&query) || self.quadro.view == Some(DeviceView::Names) {
            self.quadro_failed(query, message);
        } else if self.quadro.query == query
            && self.quadro.target.is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            app.set_setup_written(false);
            app.set_channel_error(message.into());
        }
    }

    pub(in crate::controller) fn quadro_names(
        &mut self,
        serial: &str,
        query: u32,
        report: Result<String, String>,
        previous: Option<String>,
    ) {
        let pending = self.quadro.pending.get(&query);
        let expected = match pending {
            Some((target, Pending::Names(..))) => Some(target),
            None if self.quadro.query == query
                && (self.quadro.names.is_none() || self.quadro.names_stale) =>
            {
                self.quadro.target.as_ref()
            }
            _ => None,
        };
        let Some(target) = expected.filter(|t| t.serial == serial).cloned() else {
            return;
        };
        let result = report.and_then(|text| {
            hex::decode(&text)
                .and_then(|bytes| Names::from_report(&bytes).ok())
                .ok_or_else(|| tr("The service sent an invalid QUADRO names report."))
        });
        let names = match result {
            Ok(names) => names,
            Err(error) => return self.name_request_failed(query, error),
        };
        if matches!(pending, Some((_, Pending::Names(e, _))) if e.after != names) {
            return self.name_request_failed(
                query,
                tr("The QUADRO names differ from the ones you approved. Read the names again."),
            );
        }
        let mut written_on = None;
        if let Some((device, Pending::Names(edit, view))) = self.quadro.pending.remove(&query) {
            written_on = Some(view);
            self.quadro.previous_names.insert(device, edit);
        } else if let Some(before) = previous
            .and_then(|text| hex::decode(&text))
            .and_then(|bytes| Names::from_report(&bytes).ok())
        {
            let after = names.clone();
            self.quadro
                .previous_names
                .insert(target.clone(), Edit { before, after });
        }
        if self.quadro.target.as_ref() != Some(&target)
            || self.quadro.query != query
            || (written_on.is_some() && self.quadro.view != written_on)
        {
            if self
                .quadro
                .target
                .as_ref()
                .is_some_and(|t| t.serial == serial)
            {
                self.read_quadro();
            }
            return;
        }
        if written_on.is_some_and(|view| view != DeviceView::Names) {
            self.read_quadro();
            self.quadro.renamed = true;
            return;
        }
        self.quadro.names = Some(names);
        self.quadro.names_stale = false;
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        self.show_quadro_sources(&format!("host/{}", Source::quadro(serial).prefix));
        self.show_lighting(&app);
        app.set_setup_written(false);
        app.set_channel_error("".into());
        if self.quadro.view == Some(DeviceView::Names) {
            app.set_reading_setup(false);
            app.set_saving_setup(false);
            self.restore_names(false);
            app.set_saved_setup(written_on.is_some());
        } else if matches!(
            self.quadro.view,
            Some(DeviceView::Fans | DeviceView::Sensors)
        ) {
            self.restore_names(false);
        }
        self.refresh_other_readings();
    }

    pub(super) fn restore_names(&self, undo: bool) {
        let (Some(window), Some(before), Some(target)) = (
            self.window.upgrade(),
            &self.quadro.names,
            &self.quadro.target,
        ) else {
            return;
        };
        let app = window.global::<App>();
        let previous = self
            .quadro
            .previous_names
            .get(target)
            .filter(|edit| edit.after == *before)
            .filter(|edit| {
                renamed(before, &name_changes(before, &edit.before))
                    .is_ok_and(|restored| restored == edit.before)
            });
        let draft = if undo {
            let Some(previous) = previous else { return };
            &previous.before
        } else {
            before
        };
        let rows: Vec<_> = NameSlot::all()
            .into_iter()
            .map(|slot| {
                let (group, label) = channel(slot);
                ChannelName {
                    key: slot.to_string().into(),
                    group,
                    label: label.into(),
                    saved: before.get(slot).into(),
                    value: draft.get(slot).into(),
                    problem: SharedString::default(),
                    previous: previous
                        .map(|edit| edit.before.get(slot).into())
                        .unwrap_or_default(),
                    can_restore: previous
                        .is_some_and(|edit| edit.before.get(slot) != before.get(slot)),
                }
            })
            .collect();
        app.set_channel_names(ModelRc::new(slint::VecModel::from(rows)));
        if self.quadro.view == Some(DeviceView::Names) {
            app.set_can_restore_setup(previous.is_some());
        } else if !app.get_naming() {
            return;
        }
        self.review_names(&app);
    }

    pub(in crate::controller) fn edit_channel(&mut self, index: i32, name: SharedString) {
        let (Some(window), Some(names)) = (self.window.upgrade(), &self.quadro.names) else {
            return;
        };
        let app = window.global::<App>();
        let free = match self.quadro.view {
            Some(DeviceView::Names) => true,
            Some(DeviceView::Fans | DeviceView::Sensors) => {
                app.get_naming()
                    || (self
                        .quadro
                        .edit
                        .as_ref()
                        .is_some_and(|edit| edit.before == edit.after)
                        && !app.get_quadro_feed().dirty)
            }
            _ => false,
        };
        if !free || app.get_saving_setup() || !app.get_can_name_quadro() {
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
        self.review_names(&app);
    }

    fn review_names(&self, app: &App) {
        let mut changes = Vec::new();
        let mut problem = String::new();
        for row in app
            .get_channel_names()
            .iter()
            .filter(|row| row.value != row.saved)
        {
            if !row.problem.is_empty() && problem.is_empty() {
                problem = trf("{0}: {1}", &[&row.label, &row.problem]);
            }
            changes.push(QuadroChange {
                label: row.label,
                before: quoted(&row.saved),
                after: quoted(&row.value),
            });
        }
        if self.quadro.view != Some(DeviceView::Names) {
            app.set_naming(!changes.is_empty());
            app.set_only_lighting(false);
            app.set_review_outputs(ModelRc::default());
        }
        show_review(app, &[], &changes);
        app.set_setup_error(problem.into());
        app.set_saved_setup(false);
        app.set_low_setup(false);
    }

    pub(super) fn apply_names(&mut self) {
        let (Some(window), Some(before), Some(target)) = (
            self.window.upgrade(),
            &self.quadro.names,
            &self.quadro.target,
        ) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_name_quadro()
            || !app.get_service_connected()
            || app.get_saving_setup()
            || !app.get_setup_error().is_empty()
            || app
                .get_other_devices()
                .row_data(app.get_other_selected() as usize)
                .is_none_or(|d| !d.quadro || d.serial.as_str() != target.serial)
        {
            return;
        }
        let changes = changes(&app);
        let after = match renamed(before, &changes) {
            Ok(after) => after,
            Err(error) => return app.set_setup_error(error.into()),
        };
        let read = self.quadro.query;
        let query = read.wrapping_add(1);
        let request = Request::ApplyQuadroNames {
            serial: target.serial.clone(),
            read,
            query,
            changes,
        };
        let edit = Edit {
            before: before.clone(),
            after,
        };
        let Some(view) = self.quadro.view else { return };
        let pending = Pending::Names(edit, view);
        self.queue_setup(query, target.clone(), pending, request, &app);
    }
}
