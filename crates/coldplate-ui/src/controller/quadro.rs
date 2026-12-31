mod aquabus;
mod fans;
pub(super) mod feeds;
mod lighting;
mod names;
mod sensors;
mod system;
mod write;

use std::collections::{HashMap, HashSet};

use coldplate_engine::readings::Source;
use coldplate_ipc::Request;
use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::quadro::{EffectCopy, Target, changes, changes_animation, preview};
use coldplate_proto::quadro::{Fan, LedField, NameSlot, Names, Setting, Settings};
use slint::{ComponentHandle, ModelRc};

pub(super) use self::fans::{nearest, plot, point_with, with_curve};
pub(super) use self::write::add_unsent;
use super::{Awaiting, Controller};
use crate::{App, DeviceView, FanSetup, FlowAddress, OtherDevice, QuadroChange, SensorSetup};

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

impl Controller {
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
                ..fans::setup(&edit.after, fan)
            })
            .collect();
        app.set_fan_setups(fans.as_slice().into());
        app.set_sensor_setup(sensors::sensors(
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
}
