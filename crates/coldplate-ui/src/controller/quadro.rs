mod aquabus;
pub(super) mod feeds;
mod lighting;
mod names;

use std::collections::{HashMap, HashSet};

use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::quadro::{
    AquabusReview, EffectCopy, Restore, Target, changes, changes_animation, made_curve, preview,
    with_curve_temperature,
};
use coldplate_ipc::{Request, SpeedScaleAction, hex};
use coldplate_proto::quadro::{
    CurvePoint, Fan, LedField, NameSlot, Names, Setting, Settings, TemperatureSensor,
};
use slint::{ComponentHandle, Model, ModelRc};

use super::{Awaiting, Controller};
use crate::{
    App, ChartData, DeviceView, FanConfig, FanSetup, FlowAddress, OtherDevice, PlotPoint,
    QuadroChange, SensorSetup, chart,
};

struct Edit<T = Settings> {
    before: T,
    after: T,
}

enum Pending {
    Settings(Edit, DeviceView),
    Names(Edit<Names>, DeviceView),
}

#[derive(Default)]
pub(super) struct Read {
    query: u32,
    target: Option<Target>,
    chart_maxima: HashMap<String, (Target, i32)>,
    view: Option<DeviceView>,
    edit: Option<Edit>,
    flow_small_fittings: bool,
    flow_other: bool,
    comparison: Option<coldplate_ipc::quadro::WindowsBackup>,
    pending: HashMap<u32, (Target, Pending)>,
    names: Option<Names>,
    names_stale: bool,
    renamed: bool,
    previous_names: HashMap<Target, Edit<Names>>,
    undo: HashMap<Target, Edit>,
    kept: HashMap<String, (Target, Edit)>,
    feeds: Vec<coldplate_ipc::quadro::Feeds>,
    pub(super) devices_current: bool,
    missing: Vec<coldplate_ipc::Request>,
    draft: Option<coldplate_ipc::quadro::Feed>,
    lights: lighting::Lights,
    aquabus: aquabus::Links,
}

impl Read {
    pub(super) fn disconnected(&mut self) -> Option<String> {
        self.feeds.clear();
        self.devices_current = false;
        self.missing.clear();
        self.chart_maxima.clear();
        if self.pending.is_empty() {
            return None;
        }
        let devices: Vec<_> = self
            .pending
            .drain()
            .map(|(_, (target, _))| Source::quadro(&target.serial).name)
            .collect();
        Some(trf(
            "Lost the connection while saving changes to {0}. Read the controller again and check the live outputs.",
            &[&devices.join(", ")],
        ))
    }
}

fn source(index: i32) -> String {
    match index {
        0..=3 => trf("Temperature input {0}", &[&(index + 1)]),
        4 => tr("Flow"),
        5..=20 => trf("Software sensor {0}", &[&(index - 4)]),
        0xffff => tr("No source"),
        _ => trf("Source {0}", &[&index]),
    }
}

fn description(setting: Setting, settings: &Settings, names: Option<&Names>) -> String {
    use Setting::*;
    let (fan, label) = match setting {
        Mode(f) => (f, tr("Mode")),
        Source(f) => (f, tr("Controller source")),
        HoldMinimumPower(f) => (f, tr("Never go below the minimum")),
        StartBoost(f) => (f, tr("Use start boost")),
        MinimumPower(f) => (f, tr("Minimum power")),
        MaximumPower(f) => (f, tr("Maximum power")),
        FallbackPower(f) => (f, tr("Fallback power")),
        ChartMaximumSpeed(f) => (f, tr("Maximum fan speed for bar graph and chart")),
        PowerPreset(f) => (f, tr("Output power")),
        TargetTemperature(f) => (f, tr("Target temperature")),
        FactorP(f) => (f, tr("Factor P")),
        FactorI(f) => (f, tr("Factor I")),
        FactorD(f) => (f, tr("Factor D")),
        ResetTime(f) => (f, tr("D reset time")),
        Hysteresis(f) => (f, tr("Hysteresis")),
        StartupTemperature(f) => (f, tr("Startup temperature")),
        CurveTemperature(f, p) => (f, trf("Point {0} temperature", &[&p.number()])),
        CurvePower(f, p) => (f, trf("Point {0} output", &[&p.number()])),
        TemperatureOffset(sensor) => {
            let input = names::numbered(names, NameSlot::TemperatureSensor(sensor));
            return format!("{input}: {}", tr("Offset"));
        }
        FlowPulsesPerLitre => return tr("Impulses per liter"),
        FlowCorrection => return tr("Flow correction"),
        LedBrightness => return tr("Strip brightness"),
        LedStripsEnabled => return tr("RGBpx strip"),
        Led(led, field) => return lighting::description(led, field, settings),
    };
    format!("{}: {label}", names::numbered(names, NameSlot::Fan(fan)))
}

fn value(setting: Setting, raw: i32, fahrenheit: bool, settings: &Settings) -> String {
    match setting {
        Setting::Mode(_) => match raw {
            0 => tr("Power preset"),
            1 => tr("Target temperature"),
            2 => tr("Curve controller"),
            // i18n: an output's mode: it does what fan {0} does
            3..=6 => trf("Follow fan {0}", &[&(raw - 2)]),
            _ => tr("Unknown mode {}").replace("{}", &raw.to_string()),
        },
        Setting::Source(_) | Setting::Led(_, LedField::Source) => source(raw),
        Setting::LedBrightness => format!("{:.1} %", f64::from(raw) * 100. / 255.),
        Setting::Led(_, LedField::FirstLed) => (raw + 1).to_string(),
        Setting::Led(led, LedField::Threshold(_)) => {
            let unit = if settings.led(led).source == 4 {
                "l/h"
            } else {
                "°C"
            };
            format!("{raw} {unit}")
        }
        Setting::TemperatureOffset(_) => format!("{:.2} K", f64::from(raw) / 100.0),
        Setting::TargetTemperature(_)
        | Setting::CurveTemperature(..)
        | Setting::StartupTemperature(_)
            if fahrenheit =>
        {
            format!("{:.2} °F", f64::from(raw) * 0.018 + 32.0)
        }
        _ if setting.kind() == coldplate_proto::quadro::Kind::Switch => {
            if raw != 0 {
                tr("On")
            } else {
                tr("Off")
            }
        }
        _ => format!("{} {}", setting.format(raw), setting.unit())
            .trim_end()
            .into(),
    }
}

fn difference_rows(
    list: &[coldplate_proto::quadro::Difference],
    before: &Settings,
    after: &Settings,
    names: Option<&Names>,
    fahrenheit: bool,
) -> Vec<QuadroChange> {
    let mut colours = HashSet::new();
    list.iter()
        .filter_map(|d| {
            let (from, to) = if let Some((led, c)) = lighting::colour(d.setting) {
                if !colours.insert((led, c)) {
                    return None;
                }
                lighting::change(
                    before.led(led).colours[c.index()],
                    after.led(led).colours[c.index()],
                )
            } else {
                (
                    value(d.setting, d.from, fahrenheit, before),
                    value(d.setting, d.to, fahrenheit, after),
                )
            };
            Some(QuadroChange {
                label: description(d.setting, after, names).into(),
                before: from.into(),
                after: to.into(),
            })
        })
        .collect()
}

fn show_review(app: &App, notes: &[String], changes: &[QuadroChange]) {
    let review: Vec<_> = notes
        .iter()
        .cloned()
        .chain(
            changes
                .iter()
                .map(|c| format!("{}   {} → {}", c.label, c.before, c.after)),
        )
        .collect();
    app.set_setup_notes(notes.join("\n").into());
    app.set_setup_changes(changes.into());
    app.set_setup_review(review.join("\n").into());
}

fn kept_fans(edit: &Edit, now: &Settings) -> Option<Settings> {
    let changes = edit.before.differences(&edit.after);
    if edit.before.differences(now).iter().any(|d| {
        d.setting.controller_output().is_some() || changes.iter().any(|c| c.setting == d.setting)
    }) {
        return None;
    }
    let mut after = now.clone();
    for change in changes {
        after.set(change.setting, change.to).ok()?;
    }
    Some(after)
}

pub(super) fn add_unsent(message: &mut String) {
    message.push(' ');
    // i18n: after a failed save; the person had already prepared another change on the same page
    message.push_str(&tr("The next change you prepared was not sent."));
}

impl Controller {
    pub(super) fn quadro_chart_max(&self, id: &str) -> Option<i32> {
        let (target, maximum) = self.quadro.chart_maxima.get(id)?;
        let (prefix, _) = id.rsplit_once("/fan")?;
        let firmware = self.reading_raw(&format!("{prefix}/firmware"))?;
        let profile = self
            .reading_raw(&format!("{prefix}/profile"))
            .map(|n| n as u8);
        (firmware as u16 == target.firmware && profile == target.profile && *maximum > 0)
            .then_some(*maximum)
    }

    pub(super) fn dropped_edit(&mut self, device: &str) {
        // i18n: {0} is a device; its settings are no longer those the person had started to change
        let message = trf(
            "{0}: The settings have changed in the meantime. Your unsaved changes were discarded.",
            &[&device],
        );
        self.problem(&message);
    }

    pub(super) fn clear_quadro(&mut self) {
        let target = self.quadro.target.take();
        if let Some(target) = &target
            && self.quadro.view == Some(DeviceView::Fans)
            && let Some(edit) = self.quadro.edit.take_if(|edit| edit.before != edit.after)
        {
            self.quadro
                .kept
                .insert(target.serial.clone(), (target.clone(), edit));
        }
        if target.is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            self.quadro.edit = None;
            self.quadro.comparison = None;
            app.set_setup_comparison("".into());
            app.set_setup_differences(ModelRc::default());
            app.set_quadro_firmware_note("".into());
            self.quadro.draft = None;
            self.quadro.lights = lighting::Lights::default();
            app.set_light_rows(ModelRc::default());
            app.set_light_controls(ModelRc::default());
            app.set_only_lighting(false);
            app.set_quadro_feed(Default::default());
            app.set_fan_inputs(ModelRc::default());
            app.set_review_outputs(ModelRc::default());
            self.quadro.view = None;
            self.quadro.names = None;
            self.quadro.names_stale = false;
            self.quadro.renamed = false;
            app.set_channel_names(ModelRc::default());
            app.set_naming(false);
            app.set_saved_name(false);
            app.set_channel_error("".into());
            app.set_fan_setups(ModelRc::default());
            app.set_sensor_setup(SensorSetup::default());
            app.set_quadro_address(FlowAddress::default());
            app.set_setup_file("".into());
            app.set_has_setup_copy(false);
            show_review(&app, &[], &[]);
            app.set_setup_error("".into());
            app.set_saved_setup(false);
            app.set_saving_setup(false);
            app.set_setup_written(false);
            app.set_can_restore_setup(false);
            app.set_setup_problem("".into());
            app.set_reading_setup(false);
        }
    }

    pub(super) fn follow_quadro(&mut self, app: &App, device: Option<&OtherDevice>) {
        let Some(device) = device.filter(|d| {
            app.get_can_read_setup()
                && app.get_service_connected()
                && d.quadro
                && d.reading.is_empty()
                && !d.serial.is_empty()
        }) else {
            self.clear_quadro();
            return;
        };
        let Some(firmware) = self.reading_raw(&format!("{}firmware", device.prefix)) else {
            self.clear_quadro();
            return;
        };
        let target = Target {
            serial: device.serial.to_string(),
            demo: app.get_demo(),
            profile: self
                .reading_raw(&format!("{}profile", device.prefix))
                .map(|n| n as u8),
            firmware: firmware as u16,
        };
        let view = Some(app.get_other_view());
        if self.quadro.target.as_ref() == Some(&target) && self.quadro.view == view {
            return;
        }
        self.clear_quadro();
        self.quadro.view = view;
        if view == Some(DeviceView::Rgbpx) {
            self.quadro.lights.attach(app);
        }
        let mut label = trf(
            "{0}, firmware {1}",
            &[&Source::quadro(&target.serial).name, &target.firmware],
        );
        if let Some(profile) = target.profile {
            label = trf("{0}, profile {1}", &[&label, &profile]);
        }
        app.set_setup_device(label.into());
        if !coldplate_proto::versions::QUADRO.knows(target.firmware) {
            app.set_quadro_firmware_note(
                trf(
                    "Coldplate does not know firmware {0} of the QUADRO. Check every output after a change.",
                    &[&target.firmware],
                )
                .into(),
            );
        }
        self.show_quadro_sources(&device.prefix);
        let busy = self
            .quadro
            .pending
            .values()
            .any(|(other, _)| other.serial == target.serial);
        self.quadro.target = Some(target);
        if busy {
            app.set_saving_setup(true);
            return;
        }
        self.quadro.query = self.quadro.query.wrapping_add(1);
        let query = self.quadro.query;
        app.set_setup_session(query as i32);
        app.set_reading_setup(true);
        if app.get_can_name_quadro() && view != Some(DeviceView::Details) {
            self.send(
                Request::ReadQuadroNames {
                    serial: device.serial.to_string(),
                    query,
                },
                Awaiting::QuadroNames(query),
            );
        } else if view == Some(DeviceView::Names) {
            app.set_reading_setup(false);
            app.set_setup_problem(
                tr("Update the Coldplate service to read and change QUADRO names.").into(),
            );
        }
        if view != Some(DeviceView::Names) {
            self.send(
                Request::ReadQuadroSettings {
                    serial: device.serial.to_string(),
                    query,
                },
                Awaiting::Quadro(query),
            );
        }
    }

    pub(super) fn quadro_channel(&self, app: &App) -> Option<(String, i32, f32)> {
        let target = self.quadro.target.as_ref()?;
        if self.quadro.view != Some(DeviceView::Fans) {
            return None;
        }
        let fan = app.get_other_fan();
        let readings = app.get_other_fans().row_data(fan as usize)?;
        let prefix = Source::quadro(&target.serial).prefix;
        let top = readings.speed_scale.top;
        Some((
            format!("{prefix}fan{}", fan + 1),
            top,
            super::CURRENT_TOP / 1000.0,
        ))
    }

    pub(super) fn read_quadro(&mut self) {
        self.clear_quadro();
        self.refresh_other_readings();
    }

    pub(super) fn quadro_changed(&mut self, serial: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let shown = &self.quadro;
        if shown
            .target
            .as_ref()
            .is_some_and(|unit| unit.serial == serial)
            && !shown
                .pending
                .values()
                .any(|(unit, _)| unit.serial == serial)
            && shown.comparison.is_none()
            && !app.get_reading_setup()
            && app.get_setup_review().is_empty()
        {
            self.read_quadro();
        }
    }

    pub(super) fn quadro_failed(&mut self, query: u32, mut message: String) {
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

    pub(super) fn quadro_written(&mut self, serial: &str, query: u32) {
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

    pub(super) fn quadro_arrived(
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
                .then(|| kept_fans(&edit, &settings))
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

    fn previous_setup(&self, app: &App) -> Option<Settings> {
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

    fn show_setup(&self, app: &App) {
        let Some(edit) = &self.quadro.edit else {
            return;
        };
        let fans: Vec<_> = Fan::all()
            .map(|fan| FanSetup {
                limits_pending: [
                    Setting::MinimumPower(fan),
                    Setting::MaximumPower(fan),
                    Setting::HoldMinimumPower(fan),
                    Setting::FallbackPower(fan),
                ]
                .into_iter()
                .any(|limit| edit.before.get(limit) != edit.after.get(limit)),
                ..setup(&edit.after, fan)
            })
            .collect();
        app.set_fan_setups(fans.as_slice().into());
        app.set_sensor_setup(sensors(
            &edit.after,
            self.quadro.flow_small_fittings,
            self.quadro.flow_other,
        ));
        self.show_lighting(app);
        self.show_quadro_feed(app);
        app.set_setup_file("".into());
        app.set_has_setup_copy(self.setup_copy().is_some_and(|path| path.is_file()));
        app.set_can_restore_setup(edit.before == edit.after && self.previous_setup(app).is_some());
        app.set_saved_setup(false);
        app.set_setup_error("".into());
        app.set_low_setup(false);
        let from = edit.before.aquabus_address();
        let to = edit.after.aquabus_address();
        app.set_quadro_address(FlowAddress {
            session: self.quadro.query as i32,
            from: i32::from(from),
            to: i32::from(to),
        });
        if from != to {
            let change = QuadroChange {
                label: tr("Aquabus address").into(),
                before: from.to_string().into(),
                after: to.to_string().into(),
            };
            show_review(app, &[], &[change]);
            return;
        }
        if let Some(led) = lighting::changed_slot(edit) {
            app.set_only_lighting(true);
            app.set_review_outputs(ModelRc::default());
            let restoring = self.kept_quadro() == Some(&edit.after);
            show_review(app, &lighting::slot_summary(edit, led, restoring), &[]);
            if !app.get_can_copy_quadro_effects()
                && EffectCopy::between(&edit.before, &edit.after).is_some()
            {
                app.set_setup_error(
                    tr("Update the Coldplate service to duplicate or remove this effect.").into(),
                );
            } else if !app.get_can_change_quadro_slot() {
                app.set_setup_error(
                    tr("Update the Coldplate service to add, duplicate or remove a single colour.")
                        .into(),
                );
            } else if lighting::slot_changes(app, &edit.before, &edit.after, self.kept_quadro())
                .is_none()
            {
                app.set_setup_error(
                    trf(
                        "Keep LED controller {0} within LEDs 1 to 90.",
                        &[&led.number()],
                    )
                    .into(),
                );
            }
            return;
        }
        let mut outputs = Vec::new();
        let list = edit.before.differences(&edit.after);
        app.set_only_lighting(!list.is_empty() && list.iter().all(|d| d.setting.is_lighting()));
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        let names = self.quadro.names.as_ref();
        let rows = difference_rows(&list, &edit.before, &edit.after, names, fahrenheit);
        let mut lines = Vec::new();
        if list
            .iter()
            .any(|d| matches!(d.setting, Setting::StartupTemperature(_)) && d.to > d.from)
        {
            lines.insert(
                0,
                tr("A higher startup temperature may delay the restart of a stopped fan or pump."),
            );
        }
        lines.extend(coldplate_ipc::quadro::changed_overlaps(
            &edit.before,
            &edit.after,
        ));
        if list.iter().any(|d| !d.setting.is_lighting())
            && let Some(line) = self
                .quadro
                .target
                .as_ref()
                .and_then(|target| self.aquabus_review_line(&target.serial))
        {
            lines.insert(0, line);
        }
        if !list.is_empty() {
            if (!app.get_can_light_quadro() && list.iter().any(|d| d.setting.is_lighting()))
                || (!app.get_can_edit_quadro_effects()
                    && changes_animation(&edit.before, &edit.after))
            {
                app.set_setup_error(
                    tr("Update the Coldplate service to change QUADRO lighting.").into(),
                );
            } else {
                match preview(&edit.before, &changes(&edit.before, &edit.after)) {
                    Ok(review) => {
                        app.set_low_setup(review.low);
                        outputs.extend(review.outputs.iter().map(|f| f.index() as i32));
                        let listed = |fans: &[Fan]| {
                            fans.iter()
                                .map(|f| names::numbered(names, NameSlot::Fan(*f)))
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        if !review.source_risks.is_empty() {
                            lines.insert(0, trn(
                                "With the new source, output {0} could stop or run below 20 %.",
                                "With the new source, outputs {0} could stop or run below 20 %.",
                                review.source_risks.len(),
                                &[&listed(&review.source_risks)],
                            ));
                        }
                        if !review.outputs.is_empty() {
                            lines.insert(
                                0,
                                trf("Affected outputs: {0}", &[&listed(&review.outputs)]),
                            );
                        }
                    }
                    Err(problem) => app.set_setup_error(problem.into()),
                }
            }
        }
        app.set_review_outputs(outputs.as_slice().into());
        show_review(app, &lines, &rows);
    }

    pub(super) fn edit_setup(&mut self, fan: i32, field: &str, value: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || app.get_other_fan() != fan
            || self.quadro.view != Some(DeviceView::Fans)
        {
            return;
        }
        let Some(fan) = Fan::new(fan as usize) else {
            return;
        };
        let Ok(setting) = format!("fan{}.{field}", fan.number()).parse::<Setting>() else {
            return;
        };
        if let Setting::ChartMaximumSpeed(fan) = setting
            && let Some(readings) = app.get_other_fans().row_data(fan.index())
            && readings.speed_scale.automatic
        {
            self.set_speed_scale(&readings.speed_scale.key, SpeedScaleAction::Manual);
        }
        let Setting::CurveTemperature(fan, point) = setting else {
            return self.set_setup(&app, setting, value);
        };
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        match with_curve_temperature(&edit.after, fan, point, value) {
            Ok(after) => edit.after = after,
            Err(problem) => return app.set_setup_error(problem.into()),
        }
        self.show_setup(&app);
    }

    pub(super) fn make_quadro_curve(
        &mut self,
        fan: i32,
        from: i32,
        to: i32,
        low: i32,
        high: i32,
        shape: i32,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || app.get_other_fan() != fan
            || self.quadro.view != Some(DeviceView::Fans)
        {
            return;
        }
        let (Some(fan), Some(edit)) = (Fan::new(fan as usize), &mut self.quadro.edit) else {
            return;
        };
        if edit.after.get(Setting::Mode(fan)) != 2 {
            return;
        }
        let made = made_curve(fan, from, to, low, high, shape).and_then(|curve| {
            let mut after = edit.after.clone();
            for (setting, value) in curve {
                after.set(setting, value).map_err(|e| e.to_string())?;
            }
            Ok(after)
        });
        match made {
            Ok(after) => edit.after = after,
            Err(problem) => {
                app.set_setup_error(problem.into());
                return;
            }
        }
        self.show_setup(&app);
    }

    pub(super) fn calibrate_setup(&mut self, input: i32, value: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || self.quadro.view != Some(DeviceView::Sensors)
        {
            return;
        }
        let setting = match input {
            4 => Setting::FlowPulsesPerLitre,
            5 => Setting::FlowCorrection,
            _ => match TemperatureSensor::new(input as usize) {
                Some(sensor) => Setting::TemperatureOffset(sensor),
                None => return,
            },
        };
        self.set_setup(&app, setting, value);
    }

    pub(super) fn set_setup_flow_sensor(&mut self, sensor: i32, coolant: i32, fittings: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup()
            || app.get_naming()
            || self.quadro.view != Some(DeviceView::Sensors)
        {
            return;
        }
        self.quadro.flow_small_fittings = fittings == 1;
        let pulses = super::flow_pulses(sensor, coolant, fittings);
        self.quadro.flow_other = pulses.is_none();
        match pulses {
            Some(pulses) => self.set_setup(&app, Setting::FlowPulsesPerLitre, pulses),
            None => self.show_setup(&app),
        }
    }

    fn set_setup(&mut self, app: &App, setting: Setting, value: i32) {
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        if let Err(error) = edit.after.set(setting, value) {
            app.set_setup_error(error.to_string().into());
            return;
        }
        self.show_setup(app);
    }

    fn setup_copy(&self) -> Option<std::path::PathBuf> {
        let target = self.quadro.target.as_ref()?;
        if target.demo || self.quadro.view != Some(DeviceView::Details) {
            return None;
        }
        Some(target.last_copy(&self.data_folder.as_ref()?.join("before-write")))
    }

    pub fn setup_file_session(&self) -> Option<u32> {
        let edit = self.quadro.edit.as_ref()?;
        (self.quadro.view == Some(DeviceView::Details)
            && edit.before == edit.after
            && self.quadro.comparison.is_none())
        .then_some(self.quadro.query)
    }

    pub fn setup_backup(&self) -> Option<(u32, Result<Vec<u8>, String>)> {
        Some((
            self.setup_file_session()?,
            self.quadro
                .target
                .as_ref()?
                .backup(&self.quadro.edit.as_ref()?.before),
        ))
    }

    pub fn setup_backup_saved(&self, session: u32, name: &str) {
        if self.setup_file_session() == Some(session)
            && let Some(window) = self.window.upgrade()
        {
            window
                .global::<App>()
                .set_setup_file(trf("Settings saved to {0}.", &[&name]).into());
        }
    }

    pub(super) fn open_setup_copy(&mut self) {
        if let (Some(session), Some(path)) = (self.setup_file_session(), self.setup_copy())
            && let Err(message) = coldplate_ipc::quadro::read_file(&path)
                .and_then(|bytes| self.offer_setup_json(session, &bytes))
        {
            self.problem(&message);
        }
    }

    pub fn offer_setup_file(&mut self, session: u32, path: &std::path::Path) -> Result<(), String> {
        let bytes = coldplate_ipc::quadro::read_file(path)?;
        if !coldplate_ipc::quadro::is_windows_xml(&bytes) {
            return self.offer_setup_json(session, &bytes);
        }
        let changed = || tr("The selected QUADRO or its settings changed. Open the backup again.");
        if self.setup_file_session() != Some(session) {
            return Err(changed());
        }
        let target = self.quadro.target.clone().ok_or_else(changed)?;
        let backup = target.windows_backup(&bytes)?;
        self.read_quadro();
        if self.quadro.target.as_ref() != Some(&target)
            || self.quadro.view != Some(DeviceView::Details)
        {
            return Err(changed());
        }
        self.quadro.comparison = Some(backup);
        Ok(())
    }

    pub(super) fn show_quadro_comparison(&self) {
        let (Some(window), Some(backup), Some(edit)) = (
            self.window.upgrade(),
            &self.quadro.comparison,
            &self.quadro.edit,
        ) else {
            return;
        };
        let app = window.global::<App>();
        let current = &edit.before;
        let summary = match backup.summary(current) {
            Ok(text) => text,
            Err(error) => {
                app.set_setup_comparison(
                    trf("Cannot compare these settings. {0}", &[&error]).into(),
                );
                app.set_setup_differences(ModelRc::default());
                return;
            }
        };
        let list = current.differences(&backup.settings);
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        let names = self.quadro.names.as_ref();
        let rows = difference_rows(&list, current, &backup.settings, names, fahrenheit);
        app.set_setup_comparison(summary.into());
        app.set_setup_differences(rows.as_slice().into());
    }

    fn offer_setup_json(&mut self, session: u32, bytes: &[u8]) -> Result<(), String> {
        let Some(window) = self.window.upgrade() else {
            return Ok(());
        };
        let app = window.global::<App>();
        if !app.get_can_edit_setup() {
            return Err(tr(
                "Update the Coldplate service to restore QUADRO JSON backups.",
            ));
        }
        if self.setup_file_session() != Some(session) {
            return Err(tr(
                "The selected QUADRO or its settings changed. Open the backup again.",
            ));
        }
        let (Some(edit), Some(target)) = (&mut self.quadro.edit, &self.quadro.target) else {
            return Ok(());
        };
        let restored = target.restore(bytes, &edit.before).map_err(|error| {
            match (target.backup_profile(bytes), target.profile) {
                (Some(saved), Some(active)) if saved != active => {
                    // i18n: {0} is the profile in the backup and {1} the active profile reported by the QUADRO
                    trf(
                        "This backup is for profile {0}. Profile {1} is active. Coldplate cannot switch QUADRO profiles. Read the settings again when profile {0} is active.",
                        &[&saved, &active],
                    )
                }
                _ => error,
            }
        })?;
        if !app.get_can_edit_quadro_effects() && changes_animation(&edit.before, &restored.settings)
        {
            return Err(tr(
                "Update the Coldplate service to change QUADRO lighting.",
            ));
        }
        let same = restored.settings == edit.before;
        let kept = kept_note(&restored);
        edit.after = restored.settings;
        self.show_setup(&app);
        let mut notice = if same {
            tr("All supported settings already match. Nothing will be written.")
        } else {
            tr("Review the changes before saving them.")
        };
        if restored.unknown != 0 {
            notice.push(' ');
            notice.push_str(&trn(
                "The device keeps {n} differing byte that Coldplate does not recognise.",
                "The device keeps {n} differing bytes that Coldplate does not recognise.",
                restored.unknown,
                &[],
            ));
        }
        notice.push_str(&kept);
        app.set_setup_file(notice.into());
        Ok(())
    }

    pub(super) fn edit_quadro_address(&mut self, value: i32) {
        let (Some(window), Some(edit), Ok(to)) = (
            self.window.upgrade(),
            &mut self.quadro.edit,
            u8::try_from(value),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let from = edit.before.aquabus_address();
        if !app.get_can_edit_quadro_aquabus()
            || self.quadro.view != Some(DeviceView::Details)
            || (edit.before != edit.after && edit.after.aquabus_address() == from)
        {
            return;
        }
        if from == to {
            edit.after = edit.before.clone();
        } else if let Ok(after) = (AquabusReview { from, to }).apply(&edit.before) {
            edit.after = after;
        }
        self.show_setup(&app);
    }

    pub(super) fn restore_setup(&mut self, undo: bool) {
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

    pub(super) fn apply_setup(&mut self, allow_low: bool, address: Option<FlowAddress>) {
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

    fn queue_setup(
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

fn kept_note(restored: &Restore) -> String {
    let mut lines = Vec::new();
    if let Some((device, backup)) = restored.address {
        // i18n: {0} is the aquabus address of the QUADRO, {1} the address in the backup
        lines.push(trf(
            "Aquabus address {0}, in the backup {1}. Change it under Aquabus Address.",
            &[&device, &backup],
        ));
    }
    for (led, device, backup) in &restored.lighting {
        lines.push(lighting::kept_line(*led, device, backup));
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.insert(0, tr("The QUADRO keeps these values."));
    lines.iter().map(|line| format!("\n{line}")).collect()
}

fn sensors(settings: &Settings, small_fittings: bool, other: bool) -> SensorSetup {
    let offsets: Vec<_> = TemperatureSensor::all()
        .map(|sensor| settings.get(Setting::TemperatureOffset(sensor)))
        .collect();
    let pulses = settings.get(Setting::FlowPulsesPerLitre);
    let flow = super::flow_choice(pulses, small_fittings, other);
    SensorSetup {
        offsets: offsets.as_slice().into(),
        pulses,
        correction: settings.get(Setting::FlowCorrection),
        flow_sensors: super::flow_sensor_names().as_slice().into(),
        flow_sensor: flow.sensor,
        coolant: flow.coolant,
        fittings: flow.fittings,
        minds_fittings: flow.minds_fittings,
        address: i32::from(settings.aquabus_address()),
    }
}

fn setup(settings: &Settings, fan: Fan) -> FanSetup {
    let get = |setting| settings.get(setting);
    let config = super::fan_controls::quadro(settings, fan);
    if config.mode != 2 {
        return FanSetup {
            fan: config,
            ..Default::default()
        };
    }
    let temperatures: Vec<_> = CurvePoint::all()
        .map(|p| get(Setting::CurveTemperature(fan, p)))
        .collect();
    let powers: Vec<_> = CurvePoint::all()
        .map(|p| get(Setting::CurvePower(fan, p)))
        .collect();
    with_curve(config, temperatures, powers)
}

pub(super) fn with_curve(config: FanConfig, temperatures: Vec<i32>, powers: Vec<i32>) -> FanSetup {
    let low = temperatures.iter().copied().min().unwrap_or_default();
    let high = temperatures.iter().copied().max().unwrap_or_default();
    let points: Vec<_> = temperatures
        .iter()
        .zip(&powers)
        .map(|(&temperature, &power)| PlotPoint {
            x: (temperature - low) as f32 / (high - low).max(1) as f32,
            y: 1.0 - power as f32 / 10_000.0,
        })
        .collect();
    FanSetup {
        fan: config,
        low,
        high,
        temperatures: temperatures.as_slice().into(),
        powers: powers.as_slice().into(),
        points: points.as_slice().into(),
        ..Default::default()
    }
}

pub(super) fn plot(points: ModelRc<PlotPoint>, width: f32, height: f32) -> ChartData {
    let points: Vec<_> = points.iter().map(|p| (p.x, p.y)).collect();
    let (area, line) = chart::curve(&points, width, height);
    ChartData {
        area: area.into(),
        line: line.into(),
        width,
        height,
        ..Default::default()
    }
}

pub(super) fn point_with(
    temperatures: ModelRc<i32>,
    powers: ModelRc<i32>,
    from: i32,
    temperature: i32,
    power: i32,
) -> i32 {
    temperatures
        .iter()
        .zip(powers.iter())
        .zip(0..)
        .filter(|&(point, _)| point == (temperature, power))
        .map(|(_, at): (_, i32)| at)
        .min_by_key(|at| at.abs_diff(from))
        .unwrap_or(-1)
}

pub(super) fn nearest(points: ModelRc<PlotPoint>, x: f32, y: f32) -> i32 {
    let distance = |point: &PlotPoint| (point.x - x).powi(2) + (point.y - y).powi(2);
    points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)))
        .map_or(0, |(i, _)| i as i32)
}
