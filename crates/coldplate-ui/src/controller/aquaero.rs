use std::rc::Rc;

use coldplate_ipc::aquaero::{
    Control, Mode, Names, PointField, PresetEdit, Snapshot, TargetEdit, idle,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::values::ValueInfo;
use coldplate_ipc::{AquaeroStatus, Request};
use coldplate_proto::aquaero::{NO_SOURCE, TemperatureSource, USB_PRODUCT_ID};
use slint::{ComponentHandle, Model, SharedString, VecModel};

use super::{Awaiting, Controller};

mod aquabus;
mod backup;
mod changes;
mod controllers;
mod edit;
mod fans;
mod feeds;
mod follow;
mod in_use;
mod moves;
pub(super) mod own_names;
mod show;
mod software;
mod source;
mod start;
mod stored_names;
use crate::{App, AquaeroRow, AquaeroSetup, DeviceView, OtherDevice, SensorFeed};
use changes::{
    check_point, preset_change, shared_preset_change, shared_target_change, target_change,
    undo_point, undo_preset, undo_shared_point, undo_shared_preset, undo_shared_target,
    undo_target,
};

use controllers::{
    choose, control_info, controller_name, controls, entry, point_supported, preset_name,
    shared_preset, stored_controllers,
};
use edit::Edit;
use fans::{assignment_choices, fan_rows, mode_name, output_row, target};

#[derive(Clone, PartialEq, Eq)]
struct Unit {
    serial: String,
    status: AquaeroStatus,
    profile: Option<u8>,
    read_only: bool,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) devices_current: bool,
    selected: Option<Unit>,
    query: u32,
    snapshot: Option<Snapshot>,
    review: Option<Edit>,
    pending_file: Option<backup::Settings>,
    writing: Option<(Unit, Edit)>,
    confirmed: Option<Edit>,
    pub(super) feeds: Vec<coldplate_ipc::aquaero::Feeds>,
    pub(super) names: std::collections::BTreeMap<String, Names>,
    stored: stored_names::Stored,
    feed_draft: Option<coldplate_ipc::quadro::Feed>,
    source_readings: Rc<VecModel<SharedString>>,
}

pub(super) fn slot(id: &str) -> Option<&str> {
    id.strip_prefix("host/aquaero/").or_else(|| {
        let (_, slot) = id.strip_prefix("host/aquaero-usb/")?.split_once('/')?;
        Some(slot)
    })
}

impl Controller {
    pub(super) fn aquaero_readings(&self, serial: &str, prefix: &str) -> Vec<(&str, &ValueInfo)> {
        let devices = || self.seen.iter().filter(|d| d.product == USB_PRODUCT_ID);
        let mut matching = devices().filter(|d| d.serial == serial);
        let Some(device) = matching.next() else {
            return Vec::new();
        };
        if serial.trim().is_empty()
            || device.unreachable
            || !device.reading_problem().is_empty()
            || matching.next().is_some()
        {
            return Vec::new();
        }
        let mut readings = Vec::new();
        let mut aliases = Vec::new();
        let mut shared = device.aquaero_monitor.is_none()
            && device.aquaero_source.is_empty()
            && devices().all(|d| d.serial == serial || !d.reading_problem().is_empty());
        for info in &self.catalogue {
            if let Some(slot) = info.id.strip_prefix(prefix) {
                readings.push((slot, info));
            } else if info.id.starts_with("host/aquaero-usb/") {
                shared = false;
            } else if let Some(slot) = info.id.strip_prefix("host/aquaero/") {
                aliases.push((slot, info));
            }
        }
        if !shared || aliases.iter().map(|r| r.0).eq(readings.iter().map(|r| r.0)) {
            return readings;
        }
        let mut scoped: std::collections::HashMap<_, _> = readings.iter().copied().collect();
        for (slot, info) in &mut aliases {
            if let Some(own) = scoped.remove(*slot) {
                *info = own;
            }
        }
        aliases.extend(
            readings
                .into_iter()
                .filter(|(slot, _)| scoped.contains_key(slot)),
        );
        aliases
    }
}

fn row<const N: usize>(name: String, values: [String; N]) -> AquaeroRow {
    AquaeroRow {
        name: name.into(),
        values: values.map(SharedString::from).as_slice().into(),
    }
}

fn percent(value: u16) -> String {
    if value > 10000 {
        trf("Unknown ({0})", &[&format!("{value:#06x}")])
    } else {
        format!("{} %", f64::from(value) / 100.0)
    }
}

fn celsius(raw: i16) -> String {
    format!("{} °C", f64::from(raw) / 100.0)
}

fn source_label(source: u16, names: &Names) -> String {
    if source == u16::MAX {
        tr("No source")
    } else {
        names.source(source)
    }
}

fn uses_fahrenheit(source: u16, fahrenheit: bool) -> bool {
    fahrenheit
        && matches!(
            TemperatureSource::from_raw(source),
            Some(
                TemperatureSource::Input(_)
                    | TemperatureSource::Expansion(_)
                    | TemperatureSource::Amplifier(_)
            )
        )
}

fn degrees(source: u16, v: i16, fahrenheit: bool) -> String {
    let c = f64::from(v) / 100.0;
    if uses_fahrenheit(source, fahrenheit) {
        format!("{:.2} °F", c * 1.8 + 32.0)
    } else {
        celsius(v)
    }
}

fn shown_hundredths(source: u16, raw: i16, fahrenheit: bool, round: fn(f64) -> f64) -> i32 {
    let value = f64::from(raw);
    if uses_fahrenheit(source, fahrenheit) {
        round(value * 1.8 + 3200.0) as i32
    } else {
        i32::from(raw)
    }
}

fn proposed_degrees(source: u16, value: i16, fahrenheit: bool) -> String {
    let display = degrees(source, value, fahrenheit);
    if uses_fahrenheit(source, fahrenheit) {
        format!("{display} ({})", celsius(value))
    } else {
        display
    }
}

fn assigned_slots(snapshot: &Snapshot, follows: impl Fn(Control) -> bool) -> Vec<u8> {
    controls(snapshot)
        .filter(|&(_, c)| follows(c))
        .map(|(slot, _)| slot)
        .collect()
}

fn slot_names(slots: &[u8], own: &Names) -> String {
    let named = |slot: u8| own.own(&format!("fan{slot}")).is_some();
    let mut names: Vec<_> = slots
        .iter()
        .filter(|&&slot| slot <= 4 || named(slot))
        .map(|&slot| match slot {
            1..=4 => own.fan(slot),
            _ => own.reading(&format!("fan{slot}"), trf("aquabus {0}", &[&slot])),
        })
        .collect();
    let bus: Vec<_> = slots
        .iter()
        .filter(|&&slot| slot > 4 && !named(slot))
        .map(u8::to_string)
        .collect();
    if !bus.is_empty() {
        // i18n: {0} lists fan slots, such as "5, 6, 7".
        names.push(trf("aquabus {0}", &[&bus.join(", ")]));
    }
    if names.is_empty() {
        "—".into()
    } else {
        names.join(", ")
    }
}

fn shared_fan_names(outputs: [bool; 4], names: &Names) -> String {
    shared_fans(outputs)
        .map(|number| names.fan(number))
        .collect::<Vec<_>>()
        .join(", ")
}

fn shared_fans(outputs: [bool; 4]) -> impl Iterator<Item = i32> {
    outputs
        .into_iter()
        .zip(1..)
        .filter_map(|(used, number)| used.then_some(number))
}

const NOTICE_AQUAERO: i32 = 4;

impl Controller {
    pub(super) fn disconnect_aquaero(&mut self) {
        self.aquaero.devices_current = false;
        self.aquaero.feeds.clear();
        if let Some((unit, edit)) = self.aquaero.writing.take() {
            let names = self.aquaero_names(&unit.serial);
            let message = if matches!(edit, Edit::SharedPoint { .. }) {
                edit.failure(tr(
                    "The service disconnected during a shared curve change. Read the settings again.",
                ), &names)
            } else if matches!(edit, Edit::SharedTarget { .. }) {
                edit.failure(tr(
                    "The service disconnected during a shared PID target change. Read the settings again.",
                ), &names)
            } else if matches!(edit, Edit::SharedAssignment { .. }) {
                edit.failure(tr(
                    "The service disconnected during a shared fan assignment. Read the settings again.",
                ), &names)
            } else if matches!(edit, Edit::SharedPreset(_)) {
                edit.failure(tr(
                    "The service disconnected during a shared preset change. Read the settings again.",
                ), &names)
            } else if matches!(edit, Edit::Start { .. }) {
                edit.failure(
                    tr("The service disconnected during a curve change. Read the settings again."),
                    &names,
                )
            } else if matches!(edit, Edit::Software(_)) {
                software::unconfirmed()
            } else {
                tr(
                    "The service disconnected during an aquaero change. Check the fan and read the settings again.",
                )
            };
            self.problem(&message);
        }
        self.stored_names_lost();
        self.clear_aquaero();
        self.aquaero.names.clear();
    }

    pub(super) fn clear_aquaero(&mut self) {
        self.aquaero.pending_file = None;
        self.aquaero.snapshot = None;
        self.aquaero.review = None;
        self.aquaero.confirmed = None;
        self.aquaero.feed_draft = None;
        if self.aquaero.selected.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            let app = window.global::<App>();
            app.set_aquaero_setup(AquaeroSetup::default());
            app.set_aquaero_feed(SensorFeed::default());
            self.show_aquaero_sources(&app);
            self.close_stored_names();
        }
    }

    pub(super) fn follow_aquaero(&mut self, app: &App, selected: Option<&OtherDevice>) {
        if app.get_other_view() != DeviceView::Controllers {
            self.aquaero.feed_draft = None;
        }
        let current = selected
            .filter(|d| {
                self.aquaero.devices_current
                    && d.aquaero
                    && (!d.aquaero_monitor || d.aquaero_read_only)
                    && d.reading.is_empty()
                    && !d.serial.trim().is_empty()
                    && app.get_service_connected()
                    && app.get_can_read_aquaero()
                    && matches!(
                        app.get_other_view(),
                        DeviceView::Fans | DeviceView::Controllers | DeviceView::Names
                    )
            })
            .and_then(|d| {
                self.seen
                    .iter()
                    .find(|s| s.product == USB_PRODUCT_ID && s.serial == d.serial.as_str())
            })
            .and_then(|s| {
                let (status, read_only) = match (s.aquaero, s.aquaero_monitor, s.aquaero_read_only)
                {
                    (Some(status), None, false) => (status, false),
                    (None, Some(status), true) => (status, true),
                    _ => return None,
                };
                Some(Unit {
                    serial: s.serial.clone(),
                    status,
                    profile: s.aquaero_profile,
                    read_only,
                })
            });
        if current != self.aquaero.selected {
            self.clear_aquaero();
            self.aquaero.selected = current;
            if app.get_other_view() != DeviceView::Names || !self.has_stored_names() {
                self.read_aquaero();
            }
        } else if self.aquaero.review.is_some_and(|edit| !edit.available(app)) {
            self.aquaero.review = None;
            self.show_aquaero();
        } else if let Some(source) = self.aquaero.review.and_then(Edit::live_source) {
            app.set_aquaero_live_input(self.live_aquaero_input(source).unwrap_or_default().into());
        }
        self.follow_stored_names(app);
        self.show_aquaero_sources(app);
    }

    fn aquaero_source_value(&self, source: u16) -> Option<f64> {
        let serial = &self.aquaero.selected.as_ref()?.serial;
        let device = coldplate_engine::readings::Source::aquaero_usb(serial, "aquaero");
        let slot = match TemperatureSource::from_raw(source)? {
            TemperatureSource::Software(n) => format!("soft{n}"),
            TemperatureSource::Input(n) | TemperatureSource::Expansion(n) => format!("temp{n}"),
            TemperatureSource::Virtual(n) => format!("virtual{n}"),
            TemperatureSource::Amplifier(n) => format!("amplifier{n}"),
        };
        self.reading_raw(&format!("host/{}{slot}", device.prefix))
            .filter(|value| (value * 100.0).round() != f64::from(i16::MAX))
    }

    fn live_aquaero_input(&self, source: u16) -> Option<String> {
        if !self.aquaero.snapshot.as_ref()?.takes_source(source) {
            return None;
        }
        let value = self.aquaero_source_value(source)?;
        let raw = i16::try_from((value * 100.0).round() as i64).ok()?;
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        Some(degrees(source, raw, fahrenheit))
    }

    /// A controller without a source has nothing that could stop reporting.
    fn has_live_input(&self, source: u16) -> bool {
        source == NO_SOURCE || self.live_aquaero_input(source).is_some()
    }

    pub(super) fn apply_aquaero(&mut self, fan_only: bool, slots_checked: bool) {
        let (Some(window), Some(mut edit), Some(snapshot)) = (
            self.window.upgrade(),
            self.aquaero.review,
            &self.aquaero.snapshot,
        ) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_service_connected() || !edit.available(&app) {
            return;
        }
        let valid = match &mut edit {
            Edit::Mode(mode) => {
                mode.fan_only = fan_only;
                mode.review == self.aquaero.query && snapshot.check_mode(*mode).is_ok()
            }
            Edit::Assignment { edit, .. } => {
                edit.fan_only = fan_only;
                edit.review == self.aquaero.query && snapshot.check_assignment(*edit).is_ok()
            }
            Edit::SharedAssignment { edit, .. } => {
                edit.fans_only = fan_only;
                edit.review == self.aquaero.query && snapshot.check_shared_assignment(*edit).is_ok()
            }
            Edit::Controller { edit, .. } => {
                edit.fan_only = fan_only;
                edit.review == self.aquaero.query && snapshot.check_controller(*edit).is_ok()
            }
            Edit::Point(field, point) => {
                point.fan_only = fan_only;
                point.review == self.aquaero.query
                    && match field {
                        PointField::Output => snapshot.check_point(*point).is_ok(),
                        PointField::Temperature => snapshot.check_point_temperature(*point).is_ok(),
                    }
            }
            Edit::SharedPoint {
                field,
                edit,
                source,
                ..
            } => {
                edit.fans_only = fan_only;
                edit.slots_checked = slots_checked;
                edit.review == self.aquaero.query
                    && snapshot.check_shared_point(*field, *edit).is_ok()
                    && (idle((edit.change.outputs, edit.change.aquabus))
                        || self.has_live_input(*source))
            }
            Edit::Target(target) => {
                target.fan_only = fan_only;
                target.review == self.aquaero.query && snapshot.check_target(*target).is_ok()
            }
            Edit::SharedTarget { edit, source } => {
                edit.fans_only = fan_only;
                edit.slots_checked = slots_checked;
                edit.review == self.aquaero.query
                    && snapshot.check_shared_target(*edit).is_ok()
                    && self.has_live_input(*source)
            }
            Edit::Preset(preset) => {
                preset.fan_only = fan_only;
                preset.review == self.aquaero.query && snapshot.check_preset(*preset).is_ok()
            }
            Edit::SharedPreset(preset) => {
                preset.fans_only = fan_only;
                preset.slots_checked = slots_checked;
                preset.review == self.aquaero.query && snapshot.check_shared_preset(*preset).is_ok()
            }
            Edit::Software(edit) => {
                edit.outputs_checked = fan_only;
                edit.review == self.aquaero.query && snapshot.check_software(*edit).is_ok()
            }
            Edit::Start { edit, source } => {
                edit.fans_only = fan_only;
                edit.slots_checked = slots_checked;
                edit.review == self.aquaero.query
                    && snapshot.check_start(*edit).is_ok()
                    && (idle((edit.change.outputs, edit.change.aquabus))
                        || self.has_live_input(*source))
            }
            Edit::Source(edit) => {
                edit.fans_only = fan_only;
                edit.slots_checked = slots_checked;
                edit.review == self.aquaero.query
                    && snapshot.check_source(*edit).is_ok()
                    && (idle(edit.change.group()) || self.has_live_input(edit.change.to))
            }
        };
        if !valid {
            return;
        }
        self.request_aquaero(Some(edit));
    }

    pub(super) fn read_aquaero(&mut self) {
        self.request_aquaero(None);
    }

    pub(super) fn aquaero_changed(&mut self, serial: &str) {
        let shown = &self.aquaero;
        if shown
            .selected
            .as_ref()
            .is_some_and(|unit| unit.serial == serial)
            && shown.snapshot.is_some()
            && shown.review.is_none()
            && shown.writing.is_none()
            && !self.renew_stored_names()
        {
            self.read_aquaero();
        }
    }

    /// What the page shows waits for the answer.
    fn start_aquaero_query(&mut self) {
        self.aquaero.pending_file = None;
        self.aquaero.snapshot = None;
        self.aquaero.review = None;
        self.aquaero.confirmed = None;
        self.aquaero.query = self.aquaero.query.wrapping_add(1);
    }

    fn request_aquaero(&mut self, edit: Option<Edit>) {
        let (Some(window), Some(unit)) = (self.window.upgrade(), &self.aquaero.selected) else {
            return;
        };
        if let Some((target, _)) = &self.aquaero.writing {
            window.global::<App>().set_aquaero_setup(AquaeroSetup {
                reading: target != unit,
                writing: target == unit,
                ..Default::default()
            });
            return;
        }
        if self.aquaero.stored.asked().is_some() {
            window.global::<App>().set_aquaero_setup(AquaeroSetup {
                reading: true,
                ..Default::default()
            });
            return;
        }
        if unit.read_only && edit.is_some() {
            return;
        }
        let serial = unit.serial.clone();
        let writing = edit.map(|e| (unit.clone(), e));
        self.start_aquaero_query();
        self.aquaero.writing = writing;
        let query = self.aquaero.query;
        window.global::<App>().set_aquaero_setup(AquaeroSetup {
            reading: edit.is_none(),
            writing: edit.is_some(),
            ..Default::default()
        });
        let request = match edit {
            Some(Edit::Mode(edit)) => Request::SetAquaeroMode {
                serial,
                query,
                edit,
            },
            Some(Edit::Assignment { edit, .. }) => Request::SetAquaeroAssignment {
                serial,
                query,
                edit,
            },
            Some(Edit::SharedAssignment { edit, .. }) => Request::SetAquaeroSharedAssignment {
                serial,
                query,
                edit,
            },
            Some(Edit::Controller { edit, .. }) => Request::SetAquaeroController {
                serial,
                query,
                edit,
            },
            Some(Edit::Point(PointField::Temperature, edit)) => {
                Request::SetAquaeroPointTemperature {
                    serial,
                    query,
                    edit,
                }
            }
            Some(Edit::Point(PointField::Output, edit)) => Request::SetAquaeroPoint {
                serial,
                query,
                edit,
            },
            Some(Edit::SharedPoint {
                field: PointField::Temperature,
                edit,
                ..
            }) => Request::SetAquaeroSharedPointTemperature {
                serial,
                query,
                edit,
            },
            Some(Edit::SharedPoint {
                field: PointField::Output,
                edit,
                ..
            }) => Request::SetAquaeroSharedPoint {
                serial,
                query,
                edit,
            },
            Some(Edit::Target(edit)) => Request::SetAquaeroTarget {
                serial,
                query,
                edit,
            },
            Some(Edit::SharedTarget { edit, .. }) => Request::SetAquaeroSharedTarget {
                serial,
                query,
                edit,
            },
            Some(Edit::Preset(edit)) => Request::SetAquaeroPreset {
                serial,
                query,
                edit,
            },
            Some(Edit::SharedPreset(edit)) => Request::SetAquaeroSharedPreset {
                serial,
                query,
                edit,
            },
            Some(Edit::Software(edit)) => Request::SetAquaeroSoftware {
                serial,
                query,
                edit,
            },
            Some(Edit::Start { edit, .. }) => Request::SetAquaeroStart {
                serial,
                query,
                edit,
            },
            Some(Edit::Source(edit)) => Request::SetAquaeroSource {
                serial,
                query,
                edit,
            },
            None => Request::ReadAquaeroSettings { serial, query },
        };
        self.send(request, Awaiting::AquaeroSettings(query));
    }

    pub(super) fn aquaero_failure(&mut self, query: u32, problem: String) {
        if query != self.aquaero.query {
            return;
        }
        self.aquaero.pending_file = None;
        let was_names = self.stored_names_failed(&problem);
        let mut problem = problem;
        if let Some((unit, edit)) = self.aquaero.writing.take() {
            problem = edit.failure(problem, &self.aquaero_names(&unit.serial));
            if Some(&unit) != self.aquaero.selected.as_ref() {
                self.problem(&problem);
                self.read_aquaero();
                return;
            }
        }
        if self.aquaero.selected.is_some()
            && let Some(window) = self.window.upgrade()
        {
            self.aquaero.snapshot = None;
            if was_names && window.global::<App>().get_other_view() != DeviceView::Names {
                self.read_aquaero();
                return;
            }
            window.global::<App>().set_aquaero_setup(AquaeroSetup {
                problem: problem.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn aquaero_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Snapshot, String>,
    ) {
        if query != self.aquaero.query {
            return;
        }
        let unit = self
            .aquaero
            .writing
            .as_ref()
            .map(|(unit, _)| unit)
            .or(self.aquaero.stored.asked())
            .or(self.aquaero.selected.as_ref());
        let Some(expected) = unit else {
            return;
        };
        if expected.serial != serial {
            return;
        }
        self.aquaero.review = None;
        match result {
            Ok(mut snapshot) if snapshot.status == expected.status => {
                if expected.read_only {
                    snapshot.writable = false;
                    snapshot.revision = None;
                }
                if let Some((unit, change)) = &self.aquaero.writing {
                    if !change.matches(&snapshot) {
                        let problem = if matches!(change, Edit::SharedPoint { .. }) {
                            tr(
                                "The aquaero did not confirm the shared curve change. Read the settings again.",
                            )
                        } else if matches!(change, Edit::SharedTarget { .. }) {
                            tr(
                                "The aquaero did not confirm the shared PID target change. Read the settings again.",
                            )
                        } else if matches!(change, Edit::SharedAssignment { .. }) {
                            tr(
                                "The aquaero did not confirm the shared fan assignment. Read the settings again.",
                            )
                        } else if matches!(change, Edit::SharedPreset(_)) {
                            tr(
                                "The aquaero did not confirm the shared preset change. Read the settings again.",
                            )
                        } else if matches!(change, Edit::Software(_)) {
                            software::unconfirmed()
                        } else {
                            tr(
                                "The aquaero did not confirm the change. Check the fan and read the settings again.",
                            )
                        };
                        self.aquaero_failure(query, problem);
                        return;
                    }
                    let result = change.result(
                        &snapshot,
                        self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit,
                        &self.aquaero_names(&unit.serial),
                    );
                    let on_page = Some(unit) == self.aquaero.selected.as_ref();
                    self.aquaero.confirmed = Some(*change);
                    self.aquaero.writing = None;
                    if !on_page {
                        self.show_notice_text(NOTICE_AQUAERO, &result);
                        self.read_aquaero();
                        return;
                    }
                }
                let other = self
                    .aquaero
                    .stored
                    .asked()
                    .is_some_and(|unit| Some(unit) != self.aquaero.selected.as_ref());
                self.stored_names_answered(&mut snapshot);
                if other {
                    self.aquaero.stored = stored_names::Stored::default();
                    self.read_aquaero();
                    return;
                }
                self.aquaero.snapshot = Some(snapshot);
                if let Some(file) = self.aquaero.pending_file.take()
                    && let Err(message) = self.preview_aquaero_file(file)
                {
                    self.problem(&message);
                }
                self.show_aquaero();
                if let Some(window) = self.window.upgrade() {
                    let app = window.global::<App>();
                    let selected = usize::try_from(app.get_other_selected()).ok();
                    let device = selected.and_then(|at| app.get_other_devices().row_data(at));
                    self.show_aquaero_names(&app, device.as_ref());
                }
            }
            Ok(_) => {
                self.aquaero_failure(query, tr("The aquaero changed. Read the settings again."))
            }
            Err(message) => self.aquaero_failure(query, message),
        }
    }
}
