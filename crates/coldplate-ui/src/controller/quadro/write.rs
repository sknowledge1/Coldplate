use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{AquabusReview, Target, changes, changes_animation, preview};
use coldplate_ipc::{Request, hex};
use coldplate_proto::quadro::{Fan, Setting, Settings};
use slint::{ComponentHandle, Model, ModelRc};

use super::super::{Awaiting, Controller};
use super::{Edit, Pending, fans, lighting, show_review};
use crate::{App, DeviceView, FlowAddress};

impl Controller {
    pub(in crate::controller) fn quadro_failed(&mut self, query: u32, mut message: String) {
        let unsent = |edit: &Edit| edit.before != edit.after;
        if self.quadro.query == query && self.quadro.edit.as_ref().is_some_and(unsent) {
            add_unsent(&mut message);
        }
        let mut naming = self.quadro.view == Some(DeviceView::Names);
        if let Some((target, pending)) = self.quadro.pending.remove(&query) {
            naming |= matches!(pending, Pending::Names(..));
            self.problem(&trf(
                "{0}: {1}",
                &[&Source::quadro(&target.serial).name, &message],
            ));
            if self
                .quadro
                .target
                .as_ref()
                .is_none_or(|t| t.serial != target.serial)
            {
                return;
            }
        } else if self.quadro.query != query || self.quadro.target.is_none() {
            return;
        }
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            self.quadro.edit = None;
            self.quadro.comparison = None;
            if naming {
                self.quadro.names = None;
                app.set_channel_names(ModelRc::default());
            }
            app.set_reading_setup(false);
            app.set_saving_setup(false);
            app.set_setup_written(false);
            show_review(&app, &[], &[]);
            app.set_setup_error("".into());
            app.set_low_setup(false);
            app.set_fan_setups(ModelRc::default());
            app.set_fan_inputs(ModelRc::default());
            app.set_setup_problem(message.into());
        }
    }

    pub(in crate::controller) fn quadro_written(&mut self, serial: &str, query: u32) {
        let Some((target, Pending::Settings(edit, DeviceView::Fans))) =
            self.quadro.pending.get(&query)
        else {
            return;
        };
        if target.serial != serial
            || self.quadro.target.as_ref() != Some(target)
            || self.quadro.view != Some(DeviceView::Fans)
            || self.quadro.query != query
            || self.quadro.edit.is_some()
        {
            return;
        }
        let settings = edit.after.clone();
        self.quadro.edit = Some(Edit {
            before: settings.clone(),
            after: settings,
        });
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_setup_session(query as i32);
            app.set_setup_written(true);
            self.show_setup(&app);
        }
    }

    pub(in crate::controller) fn quadro_arrived(
        &mut self,
        serial: &str,
        query: u32,
        report: Result<String, String>,
        previous: Option<String>,
    ) {
        let pending = self.quadro.pending.get(&query);
        let target = match pending {
            Some((target, Pending::Settings(..))) => Some(target),
            None if self.quadro.view != Some(DeviceView::Names)
                && query == self.quadro.query
                && self.quadro.edit.is_none() =>
            {
                self.quadro.target.as_ref()
            }
            _ => None,
        };
        let Some(target) = target.filter(|t| t.serial == serial).cloned() else {
            return;
        };
        let parsed = report.and_then(|text| {
            hex::decode(&text)
                .and_then(|bytes| Settings::from_report(&bytes).ok())
                .ok_or_else(|| tr("The service sent settings this version does not understand."))
        });
        let settings = match parsed {
            Err(problem) => return self.quadro_failed(query, problem),
            Ok(settings) => settings,
        };
        if matches!(pending, Some((_, Pending::Settings(e, _))) if e.after != settings) {
            return self.quadro_failed(
                query,
                tr("The QUADRO read-back differs from the settings you approved. Read the settings again."),
            );
        }
        let prefix = Source::quadro(serial).prefix;
        for fan in Fan::all() {
            let id = format!("host/{prefix}fan{}/speed", fan.number());
            let maximum = settings.get(Setting::ChartMaximumSpeed(fan));
            self.quadro
                .chart_maxima
                .insert(id, (target.clone(), maximum));
        }
        self.refresh_other_readings();
        self.refresh_quick_view();
        self.refresh_elements();
        let saved = self.quadro.pending.remove(&query);
        let written_on = if let Some((device, Pending::Settings(edit, view))) = saved {
            self.quadro.undo.insert(device, edit);
            Some(view)
        } else {
            if let Some(before) = previous
                .and_then(|text| hex::decode(&text))
                .and_then(|bytes| Settings::from_report(&bytes).ok())
            {
                let after = settings.clone();
                self.quadro
                    .undo
                    .insert(target.clone(), Edit { before, after });
            }
            None
        };
        if self.quadro.target.as_ref() != Some(&target)
            || self.quadro.view == Some(DeviceView::Names)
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
        if query != self.quadro.query {
            self.read_quadro();
            return;
        }
        let prepared = self
            .quadro
            .edit
            .take()
            .filter(|edit| edit.before == settings && edit.after != settings);
        let kept = (self.quadro.view == Some(DeviceView::Fans))
            .then(|| self.quadro.kept.remove(serial))
            .flatten();
        let prepared = prepared.or_else(|| {
            let (from, edit) = kept?;
            let after = (from == target)
                .then(|| fans::kept_fans(&edit, &settings))
                .flatten();
            if after.is_none() {
                self.dropped_edit(&Source::quadro(serial).name);
            }
            Some(Edit {
                before: settings.clone(),
                after: after?,
            })
        });
        let drafting = prepared.is_some();
        self.quadro.edit = Some(prepared.unwrap_or_else(|| Edit {
            before: settings.clone(),
            after: settings,
        }));
        self.quadro.flow_small_fittings = false;
        self.quadro.flow_other = false;
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_reading_setup(false);
            app.set_saving_setup(false);
            app.set_setup_session(query as i32);
            self.show_setup(&app);
            self.show_quadro_comparison();
            let renamed = std::mem::take(&mut self.quadro.renamed);
            app.set_saved_name(renamed);
            app.set_saved_setup((written_on.is_some() || renamed) && !drafting);
            if app.get_can_name_quadro()
                && matches!(written_on, Some(DeviceView::Fans | DeviceView::Sensors))
            {
                self.quadro.names_stale = true;
                app.set_channel_names(ModelRc::default());
                let serial = serial.to_owned();
                self.send(
                    Request::ReadQuadroNames { serial, query },
                    Awaiting::QuadroNames(query),
                );
            } else {
                app.set_setup_written(false);
            }
        }
    }

    pub(super) fn previous_setup(&self, app: &App) -> Option<Settings> {
        let target = self.quadro.target.as_ref()?;
        let current = &self.quadro.edit.as_ref()?.before;
        let address =
            self.quadro.view == Some(DeviceView::Details) && app.get_can_edit_quadro_aquabus();
        let lighting = self.quadro.view == Some(DeviceView::Rgbpx);
        let slots = lighting && app.get_can_change_quadro_slot();
        if (address || slots)
            && !target.demo
            && let Some(folder) = &self.data_folder
            && let Ok(bytes) =
                coldplate_ipc::quadro::read_file(&target.last_copy(&folder.join("before-write")))
        {
            if address && let Some(saved) = target.previous_address(&bytes, current) {
                return Some(saved);
            }
            if slots
                && let Some(saved) = target.previous_slot(&bytes, current)
                && lighting::slot_changes(app, current, &saved, self.kept_quadro()).is_some()
            {
                return Some(saved);
            }
        }
        let previous = self
            .quadro
            .undo
            .get(target)
            .filter(|e| e.after == *current)?;
        if !app.get_can_edit_quadro_effects() && changes_animation(current, &previous.before) {
            return None;
        }
        if lighting::changed_slot(previous).is_some() {
            let kept = Some(&previous.before);
            return (slots
                && lighting::slot_changes(app, current, &previous.before, kept).is_some())
            .then(|| previous.before.clone());
        }
        if lighting
            && !previous
                .before
                .differences(current)
                .iter()
                .all(|d| d.setting.is_lighting())
        {
            return None;
        }
        let changed = previous.before.aquabus_address() != current.aquabus_address();
        (address || !changed).then(|| previous.before.clone())
    }

    pub(in crate::controller) fn restore_setup(&mut self, undo: bool) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if self.quadro.view == Some(DeviceView::Names) || app.get_naming() {
            return self.restore_names(undo);
        }
        if self.quadro.comparison.is_some() {
            if !undo {
                self.quadro.comparison = None;
                app.set_setup_comparison("".into());
                app.set_setup_differences(ModelRc::default());
            }
            return;
        }
        let after = if undo {
            self.previous_setup(&app)
        } else {
            self.quadro.edit.as_ref().map(|edit| edit.before.clone())
        };
        let (Some(edit), Some(after)) = (&mut self.quadro.edit, after) else {
            return;
        };
        edit.after = after;
        self.quadro.flow_small_fittings = false;
        self.quadro.flow_other = false;
        if let Some(led) = lighting::changed_slot(edit) {
            app.set_light_index(led.index() as i32);
        }
        self.show_setup(&app);
    }

    pub(in crate::controller) fn apply_setup(
        &mut self,
        allow_low: bool,
        address: Option<FlowAddress>,
    ) {
        let Some(view) = self.quadro.view else { return };
        let naming = |window: crate::AppWindow| window.global::<App>().get_naming();
        if view == DeviceView::Names || self.window.upgrade().is_some_and(naming) {
            return self.apply_names();
        }
        let (Some(window), Some(target), Some(edit)) = (
            self.window.upgrade(),
            &self.quadro.target,
            &self.quadro.edit,
        ) else {
            return;
        };
        if (edit.before.aquabus_address() != edit.after.aquabus_address()) != address.is_some() {
            return;
        }
        let app = window.global::<App>();
        let (changes, aquabus_review) = if let Some(address) = address {
            let review = AquabusReview {
                from: edit.before.aquabus_address(),
                to: edit.after.aquabus_address(),
            };
            if !app.get_can_edit_quadro_aquabus()
                || allow_low
                || address.session != self.quadro.query as i32
                || address.from != i32::from(review.from)
                || address.to != i32::from(review.to)
                || !review
                    .apply(&edit.before)
                    .is_ok_and(|settings| settings == edit.after)
            {
                return;
            }
            (vec![review.change()], Some(review))
        } else if lighting::changed_slot(edit).is_some() {
            let kept = self.kept_quadro();
            let Some(changes) = lighting::slot_changes(&app, &edit.before, &edit.after, kept)
            else {
                return;
            };
            if view != DeviceView::Rgbpx || allow_low {
                return;
            }
            (changes, None)
        } else {
            let changes = changes(&edit.before, &edit.after);
            if (!app.get_can_edit_quadro_effects() && changes_animation(&edit.before, &edit.after))
                || !preview(&edit.before, &changes)
                    .is_ok_and(|review| review.settings == edit.after)
            {
                return;
            }
            (changes, None)
        };
        if window.get_page() != crate::Page::OtherDevice
            || app.get_other_view() != view
            || !app.get_can_edit_setup()
            || !app.get_service_connected()
            || app.get_setup_written()
            || changes.is_empty()
            || !app.get_setup_error().is_empty()
            || (app.get_low_setup() && !allow_low)
            || app
                .get_other_devices()
                .row_data(app.get_other_selected() as usize)
                .is_none_or(|d| !d.quadro || d.serial.as_str() != target.serial)
        {
            return;
        }
        let read = self.quadro.query;
        let query = read.wrapping_add(1);
        let request = Request::ApplyQuadroSettings {
            serial: target.serial.clone(),
            read,
            query,
            changes,
            allow_low,
            aquabus_review,
        };
        let Some(edit) = self.quadro.edit.take() else {
            return;
        };
        self.queue_setup(
            query,
            target.clone(),
            Pending::Settings(edit, view),
            request,
            &app,
        );
    }

    pub(super) fn queue_setup(
        &mut self,
        query: u32,
        target: Target,
        edit: Pending,
        request: Request,
        app: &App,
    ) {
        self.quadro.query = query;
        self.quadro.pending.insert(query, (target, edit));
        app.set_saving_setup(true);
        show_review(app, &[], &[]);
        app.set_naming(false);
        app.set_can_restore_setup(false);
        let awaiting = if matches!(request, Request::ApplyQuadroNames { .. }) {
            Awaiting::QuadroNames(query)
        } else {
            Awaiting::Quadro(query)
        };
        self.send(request, awaiting);
    }
}

pub(in crate::controller) fn add_unsent(message: &mut String) {
    message.push(' ');
    // i18n: after a failed save; the person had already prepared another change on the same page
    message.push_str(&tr("The next change you prepared was not sent."));
}
