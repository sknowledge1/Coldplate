mod aquabus;
mod fans;
pub(super) mod feeds;
mod lighting;
mod names;
mod overrides;
mod sensors;
mod system;
mod write;

use std::collections::{HashMap, HashSet};

use coldplate_engine::readings::Source;
use coldplate_ipc::Request;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::Target;
use coldplate_proto::quadro::{Fan, LedField, NameSlot, Names, Setting, Settings};
use slint::{ComponentHandle, ModelRc};

pub(super) use self::fans::{nearest, plot, point_with, with_curve};
pub(super) use self::write::add_unsent;
use super::{Awaiting, Controller};
use crate::{App, DeviceView, OtherDevice, QuadroChange, SensorSetup};

#[derive(Clone)]
struct Edit<T = Settings> {
    before: T,
    after: T,
}

impl<T: Clone> Edit<T> {
    fn unchanged(now: &T) -> Self {
        Self {
            before: now.clone(),
            after: now.clone(),
        }
    }
}

#[derive(Default)]
pub(super) struct Read {
    /// The number of the read the page shows.
    query: u32,
    /// The last number given to a request.
    last: u32,
    reads: write::Reads,
    pause: slint::Timer,
    writes: Vec<write::Writes>,
    /// A change did not reach the QUADRO, and the page said so.
    lost: bool,
    /// Closing has waited long enough for the last change.
    gave_up: bool,
    target: Option<Target>,
    chart_maxima: HashMap<String, (Target, i32)>,
    view: Option<DeviceView>,
    edit: Option<Edit>,
    flow_small_fittings: bool,
    flow_other: bool,
    comparison: Option<coldplate_ipc::quadro::WindowsBackup>,
    /// A backup on show, before it is restored.
    copy: Option<Settings>,
    names: Option<Names>,
    previous_names: HashMap<Target, Edit<Names>>,
    undo: HashMap<Target, Edit>,
    feeds: Vec<coldplate_ipc::quadro::Sources>,
    /// The service sends other values than temperatures to software sensors.
    pub(super) feeds_units: bool,
    /// The service knows multipliers and offsets that older ones cannot store.
    pub(super) feeds_wide: bool,
    pub(super) devices_current: bool,
    missing: Vec<coldplate_ipc::Request>,
    feeding: HashMap<String, feeds::Feeding>,
    lights: lighting::Lights,
    aquabus: aquabus::Links,
    pub(super) overrides: overrides::Overrides,
}

impl Read {
    pub(super) fn disconnected(&mut self, typed: bool) -> Option<String> {
        self.feeds.clear();
        self.overrides.forget();
        self.devices_current = false;
        self.missing.clear();
        self.chart_maxima.clear();
        let edit = self.edit.take();
        let unsent = typed || edit.is_some_and(|edit| edit.before != edit.after);
        let unsent = self.target.iter().filter(|_| unsent);
        let unsent = unsent.map(|target| target.serial.clone());
        let mut serials: Vec<_> = self
            .writes
            .drain(..)
            .map(|writes| writes.target.serial)
            .chain(self.feeding.drain().map(|(serial, _)| serial))
            .chain(unsent)
            .collect();
        self.pause.stop();
        self.names = None;
        serials.sort();
        serials.dedup();
        if serials.is_empty() {
            return None;
        }
        self.lost = true;
        let devices: Vec<_> = serials
            .iter()
            .map(|serial| Source::quadro(serial).name)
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
        self.settle_quadro();
        let target = self.quadro.target.take();
        if target.is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            self.quadro.edit = None;
            self.quadro.reads = write::Reads::default();
            self.quadro.comparison = None;
            app.set_setup_comparison("".into());
            app.set_setup_differences(ModelRc::default());
            self.quadro.lights = lighting::Lights::default();
            app.set_light_rows(ModelRc::default());
            app.set_light_controls(ModelRc::default());
            app.set_quadro_feed(Default::default());
            app.set_fan_inputs(ModelRc::default());
            self.quadro.view = None;
            self.quadro.names = None;
            app.set_channel_names(ModelRc::default());
            app.set_channel_error("".into());
            app.set_fan_setups(ModelRc::default());
            app.set_sensor_setup(SensorSetup::default());
            app.set_quadro_address(0);
            app.set_setup_file("".into());
            app.set_has_setup_copy(false);
            self.offer_quadro_copy(&app, None);
            app.set_setup_error("".into());
            app.set_saved_setup(false);
            app.set_saving_setup(false);
            app.set_can_restore_setup(false);
            app.set_setup_problem("".into());
            app.set_reading_setup(false);
        }
    }

    /// The firmware and the profile a QUADRO reports now.
    fn quadro_version(&self, prefix: &str) -> Option<(u16, Option<u8>)> {
        let number = |name| self.reading_raw(&format!("{prefix}{name}"));
        Some((
            number("firmware")? as u16,
            number("profile").map(|profile| profile as u8),
        ))
    }

    pub(super) fn follow_quadro(&mut self, app: &App, device: Option<&OtherDevice>) {
        self.follow_quadro_override(app, device.map(|device| device.serial.as_str()));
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
        let Some((firmware, profile)) = self.quadro_version(&device.prefix) else {
            self.clear_quadro();
            return;
        };
        let target = Target {
            serial: device.serial.to_string(),
            demo: app.get_demo(),
            profile,
            firmware,
        };
        let view = Some(app.get_other_view());
        if self.quadro.target.as_ref() == Some(&target) && self.quadro.view == view {
            return;
        }
        self.settle_quadro();
        let known = self.quadro_writes().filter(|w| w.target == target);
        let known = known.map(|writes| {
            let names = writes.names().or(self.quadro.names.as_ref()).cloned();
            let now = self.quadro.edit.as_ref().map(|edit| &edit.before);
            (writes.settings().or(now).cloned(), names)
        });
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
        self.show_quadro_sources(&device.prefix);
        self.quadro.target = Some(target);
        self.show_quadro_overrides();
        self.quadro.last = self.quadro.last.wrapping_add(1);
        let query = self.quadro.last;
        self.quadro.query = query;
        app.set_setup_session(query as i32);
        if let Some((settings, names)) = known {
            self.quadro.edit = settings.as_ref().map(Edit::unchanged);
            self.quadro.names = names;
            self.show_names();
            self.show_setup(app);
        }
        self.read_missing(app);
    }

    /// Asks for what the page needs. During a write that has to wait.
    pub(super) fn read_missing(&mut self, app: &App) {
        let (Some(target), Some(view)) = (&self.quadro.target, self.quadro.view) else {
            return;
        };
        let serial = target.serial.clone();
        let query = self.quadro.query;
        let writing = self.quadro_writes().is_some();
        let names = self.quadro.names.is_none() && view != DeviceView::Details;
        let settings = self.quadro.edit.is_none() && view != DeviceView::Names;
        app.set_reading_setup(settings || (names && view == DeviceView::Names));
        if names && !app.get_can_name_quadro() {
            if view == DeviceView::Names {
                app.set_reading_setup(false);
                app.set_setup_problem(
                    tr("Update the Coldplate service to read and change QUADRO names.").into(),
                );
            }
        } else if names && !writing {
            let serial = serial.clone();
            self.send(
                Request::ReadQuadroNames { serial, query },
                Awaiting::QuadroNames(query),
            );
        }
        if settings && !writing {
            self.send(
                Request::ReadQuadroSettings { serial, query },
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
            && !shown.pause.running()
            && shown
                .edit
                .as_ref()
                .is_none_or(|edit| edit.before == edit.after)
            && self.quadro_writes().is_none()
            && shown.comparison.is_none()
            && !app.get_reading_setup()
            && shown.copy.is_none()
        {
            self.read_quadro();
        }
    }

    fn show_setup(&self, app: &App) {
        let Some(edit) = &self.quadro.edit else {
            return;
        };
        let fans: Vec<_> = Fan::all()
            .map(|fan| fans::setup(&edit.after, fan))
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
        app.set_saved_setup(false);
        app.set_quadro_address(edit.after.aquabus_address().into());
        let problem = if edit.before == edit.after {
            String::new()
        } else {
            self.quadro_step(app, edit).err().unwrap_or_default()
        };
        app.set_setup_error(problem.into());
        self.show_quadro_state();
    }

    fn set_setup(&mut self, app: &App, setting: Setting, value: i32) {
        let Some(edit) = &mut self.quadro.edit else {
            return;
        };
        if let Err(error) = edit.after.set(setting, value) {
            app.set_setup_error(error.to_string().into());
            return;
        }
        self.write_soon(app);
    }
}
