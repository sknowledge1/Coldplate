use coldplate_ipc::aquaero::{
    Control, Names, PointChange, PointEdit, PointField, PresetEdit, SharedPointChange,
    SharedPointEdit, SharedPresetEdit, SharedTargetEdit, Snapshot, TargetEdit, led_controller_name,
    parse_point_temperature, parse_preset,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{Model as Generation, NO_SOURCE};
use slint::{ComponentHandle, Model, ModelRc, SharedString};

use super::{
    Controller, Edit, aquabus, assigned_slots, check_point, degrees, in_use, percent,
    preset_change, row, shared_preset_change, shared_target_change, shown_hundredths, slot_names,
    software, source, source_label, start, target_change, undo_point, undo_preset,
    undo_shared_point, undo_shared_preset, undo_shared_target, undo_target, uses_fahrenheit,
};
use crate::{
    App, AquaeroBank, AquaeroController, AquaeroCurve, AquaeroDestinations, AquaeroPointLimit,
    AquaeroPointOptions, AquaeroSetup, DeviceView, PlotPoint,
};

pub(super) fn control_info(
    control: Control,
    fahrenheit: bool,
    names: &Names,
) -> (String, String, String) {
    let blank = || "—".to_owned();
    let (name, source, setting) = match control {
        Control::Curve {
            number,
            source,
            start,
        } => (
            trf("Curve {0}", &[&number]),
            source_label(source, names),
            start.map_or_else(blank, |v| {
                trf("Start at {0}", &[&degrees(source, v, fahrenheit)])
            }),
        ),
        Control::Pid {
            number,
            source,
            target,
        } => (
            trf("PID {0}", &[&number]),
            source_label(source, names),
            target.map_or_else(blank, |v| {
                trf("Target {0}", &[&degrees(source, v, fahrenheit)])
            }),
        ),
        Control::TwoPoint { number, source } => (
            trf("Two-point {0}", &[&number]),
            source_label(source, names),
            blank(),
        ),
        Control::Preset { number, hundredths } => {
            (trf("Preset {0}", &[&number]), blank(), percent(hundredths))
        }
        Control::None => (tr("No controller"), blank(), tr("100 % (reported)")),
        Control::Unknown(id) => (
            trf("Unknown ({0})", &[&format!("{id:#06x}")]),
            blank(),
            blank(),
        ),
    };
    (names.control(control, name), source, setting)
}

/// The name of a controller as the pages show it. Only an aquaero 6 has the codes of the LED
/// controller.
pub(super) fn controller_name(snapshot: &Snapshot, control: Control, names: &Names) -> String {
    match control {
        Control::Unknown(id) if snapshot.model() == Some(Generation::Aquaero6) => {
            led_controller_name(id)
        }
        _ => None,
    }
    .unwrap_or_else(|| control_info(control, false, names).0)
}

pub(super) fn controls(snapshot: &Snapshot) -> impl Iterator<Item = (u8, Control)> {
    let bus = snapshot.controllers.as_ref().and_then(|bank| bank.aquabus);
    (1..).zip(
        snapshot
            .outputs
            .each_ref()
            .map(|o| o.control)
            .into_iter()
            .chain(bus.into_iter().flatten()),
    )
}

pub(super) fn entry(
    name: String,
    values: &[String],
    slots: &[u8],
    names: &Names,
) -> AquaeroController {
    AquaeroController {
        name: name.into(),
        values: values
            .iter()
            .cloned()
            .chain([slot_names(slots, names)])
            .map(SharedString::from)
            .collect::<Vec<_>>()
            .as_slice()
            .into(),
        unused: slots.is_empty(),
        bus: slots.iter().any(|&slot| slot > 4),
        ..Default::default()
    }
}

pub(super) fn shared_preset(snapshot: &Snapshot, preset: u16) -> bool {
    if preset == 0 {
        return snapshot.previous_shared_preset.is_some();
    }
    snapshot
        .outputs
        .iter()
        .filter(|o| matches!(o.control, Control::Preset { number, .. } if number == preset))
        .count()
        > 1
}

fn shared_target(snapshot: &Snapshot, pid: u16) -> bool {
    if pid == 0 {
        return snapshot.previous_shared_target.is_some();
    }
    snapshot
        .outputs
        .iter()
        .filter(|o| matches!(o.control, Control::Pid { number, .. } if number == pid))
        .count()
        > 1
        || aquabus::target_on_bus(snapshot, pid)
}

fn bank_of(rows: &[AquaeroController]) -> AquaeroBank {
    AquaeroBank {
        rows: rows.into(),
        unused: rows.iter().filter(|row| row.unused).count() as i32,
        bus: rows.iter().any(|row| row.bus),
    }
}

fn editable(
    row: AquaeroController,
    value: i32,
    shared: bool,
    allowed: Result<(), String>,
) -> AquaeroController {
    AquaeroController {
        value,
        shared,
        editable: allowed.is_ok(),
        note: allowed.err().map_or(row.note, SharedString::from),
        ..row
    }
}

/// What to say about a controller that drives these outputs without a source.
fn sourceless(snapshot: &Snapshot, source: u16, slots: &[u8]) -> SharedString {
    if source != NO_SOURCE || slots.is_empty() {
        return SharedString::default();
    }
    snapshot
        .source_note(source, |_| String::new())
        .unwrap_or_default()
        .into()
}

fn shared_curve(snapshot: &Snapshot, curve: u16) -> bool {
    snapshot
        .outputs
        .iter()
        .filter(|o| matches!(o.control, Control::Curve { number, .. } if number == curve))
        .count()
        != 1
        || aquabus::curve_on_bus(snapshot, curve)
}

fn unused_curve(snapshot: &Snapshot, curve: u16) -> bool {
    assigned_slots(
        snapshot,
        |c| matches!(c, Control::Curve { number, .. } if number == curve),
    )
    .is_empty()
}

pub(super) fn point_supported(app: &App, field: PointField, point: u16) -> bool {
    (2..=15).contains(&point)
        || (point == 16
            && field == PointField::Temperature
            && app.get_can_edit_aquaero_last_temperature())
        || (point == 1 && field == PointField::Output && app.get_can_edit_aquaero_first_point())
}

fn point_controls(
    snapshot: &Snapshot,
    number: u16,
    fahrenheit: bool,
    curve: &coldplate_ipc::aquaero::Curve,
    field: PointField,
    app: &App,
) -> AquaeroPointOptions {
    let shared = shared_curve(snapshot, number);
    let allowed = if !app.get_can_move_aquaero_fan() && unused_curve(snapshot, number) {
        Err(tr(
            "Update the Coldplate service to change a curve that no fan uses.",
        ))
    } else if shared {
        snapshot.shared_curve_group(number).and_then(|_| {
            if !app.get_can_edit_aquaero_shared_point() {
                return Err(tr(
                    "Update the Coldplate service to change a shared aquaero curve.",
                ));
            }
            Ok(())
        })
    } else {
        snapshot.curve_output(number).map(|_| ())
    };
    if let Err(reason) = allowed {
        return AquaeroPointOptions {
            point_problem: reason.into(),
            ..Default::default()
        };
    }
    let mut points = vec![AquaeroPointLimit::default(); curve.points.len()];
    let mut first_notice = String::new();
    let mut last_needs_update = false;
    for (i, current) in curve.points.iter().enumerate() {
        let point = (i + 1) as u16;
        let (low, high) = match field {
            PointField::Output => {
                if point == 16 || current.power == 0 {
                    continue;
                }
                let (low, high) = match snapshot.point_power_range(number, point, shared) {
                    Ok(range) => range,
                    Err(reason) => {
                        if point == 1 {
                            first_notice = reason;
                        }
                        continue;
                    }
                };
                if low >= high {
                    continue;
                }
                if !point_supported(app, field, point) {
                    first_notice = tr(
                        "Update the Coldplate service to change the output at aquaero curve point 1.",
                    );
                    continue;
                }
                (i32::from(low), i32::from(high))
            }
            PointField::Temperature if i == 0 => continue,
            PointField::Temperature => {
                let range = if shared {
                    snapshot.shared_point_temperature_range(number, point)
                } else {
                    snapshot.point_temperature_range(number, point)
                };
                let Ok((low, high)) = range else {
                    continue;
                };
                if !point_supported(app, field, point) {
                    last_needs_update = true;
                    continue;
                }
                (
                    shown_hundredths(curve.source, low as i16, fahrenheit, f64::ceil),
                    shown_hundredths(curve.source, high as i16, fahrenheit, f64::floor),
                )
            }
        };
        let Some(raw) = current.temperature else {
            continue;
        };
        points[i] = AquaeroPointLimit {
            editable: true,
            value: match field {
                PointField::Output => i32::from(current.power),
                PointField::Temperature => {
                    shown_hundredths(curve.source, raw, fahrenheit, f64::round)
                }
            },
            low,
            high,
        };
    }
    let editable = points.iter().any(|point| point.editable);
    if !editable && !last_needs_update && first_notice.is_empty() {
        let reason = match field {
            PointField::Output => tr(
                "No point output can change while keeping the curve rising and each edited output above zero.",
            ),
            PointField::Temperature => tr(
                "No temperature can change. Check the point spacing, output and Start temperature. Point 16 requires 100 % output.",
            ),
        };
        return AquaeroPointOptions {
            point_problem: reason.into(),
            ..Default::default()
        };
    }
    AquaeroPointOptions {
        editable,
        points: points.as_slice().into(),
        first_notice: first_notice.into(),
        last_needs_update,
        undo_point: if shared {
            undo_shared_point(snapshot, number, field, app).map_or(0, |c| i32::from(c.point))
        } else {
            undo_point(snapshot, number, field, app).map_or(0, |c| i32::from(c.point))
        },
        ..Default::default()
    }
}

pub(super) fn preset_name(number: u16, names: &Names) -> String {
    names.reading(&format!("preset{number}"), trf("Preset {0}", &[&number]))
}

pub(super) fn stored_controllers(
    snapshot: &Snapshot,
    read_only: bool,
    fahrenheit: bool,
    names: &Names,
    app: &App,
    extended: Option<(u16, i16)>,
) -> AquaeroSetup {
    let Some(bank) = snapshot.controllers.as_deref() else {
        return AquaeroSetup::default();
    };
    let temperature = |source, value: Option<i16>| {
        value.map_or_else(|| "—".to_owned(), |v| degrees(source, v, fahrenheit))
    };
    let curves = bank
        .curves
        .iter()
        .enumerate()
        .map(|(i, curve)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::Curve {number, ..} if usize::from(number) == i + 1),
            );
            let rows = curve
                .points
                .iter()
                .enumerate()
                .map(|(index, p)| {
                    row(
                        (index + 1).to_string(),
                        [temperature(curve.source, p.temperature), percent(p.power)],
                    )
                })
                .collect::<Vec<_>>();
            let high = extended
                .filter(|(number, _)| usize::from(*number) == i + 1)
                .map(|(_, value)| value)
                .or(curve.points[15].temperature);
            let start = start::shown(
                snapshot,
                (i + 1) as u16,
                curve,
                !slots.is_empty(),
                !read_only
                    && app.get_can_edit_aquaero_start()
                    && (app.get_can_move_aquaero_fan() || !slots.is_empty()),
                fahrenheit,
            );
            AquaeroCurve {
                sources: if !read_only && app.get_can_edit_aquaero_source() {
                    source::choices(
                        snapshot,
                        (i + 1) as u16,
                        curve.source,
                        app.get_can_remove_aquaero_source(),
                        fahrenheit,
                        names,
                    )
                } else {
                    AquaeroDestinations::default()
                },
                start_limit: start.limit,
                start_note: start.note.into(),
                start_position: start::position(curve, curve.start, high).unwrap_or(-1.0),
                celsius: !uses_fahrenheit(curve.source, true),
                source: source_label(curve.source, names).into(),
                source_note: sourceless(snapshot, curve.source, &slots),
                start: temperature(curve.source, curve.start).into(),
                name: names
                    .own(&format!("curve{}", i + 1))
                    .unwrap_or_default()
                    .into(),
                outputs: slot_names(&slots, names).into(),
                bus: slots.iter().any(|&slot| slot > 4),
                axis_end: temperature(curve.source, high).into(),
                points: plot(curve, high).as_slice().into(),
                rows: rows.as_slice().into(),
                output_points: if !read_only && app.get_can_edit_aquaero_point() {
                    point_controls(
                        snapshot,
                        (i + 1) as u16,
                        fahrenheit,
                        curve,
                        PointField::Output,
                        app,
                    )
                } else {
                    AquaeroPointOptions::default()
                },
                temperature_points: if !read_only && app.get_can_edit_aquaero_point_temperature() {
                    point_controls(
                        snapshot,
                        (i + 1) as u16,
                        fahrenheit,
                        curve,
                        PointField::Temperature,
                        app,
                    )
                } else {
                    AquaeroPointOptions::default()
                },
            }
        })
        .collect::<Vec<_>>();
    let undo = curves
        .iter()
        .position(|c| c.output_points.undo_point > 0 || c.temperature_points.undo_point > 0);
    let first = undo
        .or_else(|| {
            (1..=bank.curves.len()).position(|n| {
                snapshot.outputs.iter().any(
                |o| matches!(o.control, Control::Curve {number, ..} if usize::from(number) == n),
            )
            })
        })
        .or_else(|| {
            let slots = bank.aquabus.as_ref()?;
            (1..=bank.curves.len()).position(|n| {
                slots
                    .iter()
                    .any(|c| matches!(c, Control::Curve {number, ..} if usize::from(*number) == n))
            })
        })
        .or_else(|| bank.curves.iter().position(|c| c.source != u16::MAX))
        .unwrap_or(0);
    let targets = bank
        .targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::Pid {number, ..} if usize::from(number) == i + 1),
            );
            let number = (i + 1) as u16;
            let mut target = entry(
                names.reading(&format!("pid{number}"), trf("PID {0}", &[&number])),
                &[
                    source_label(t.source, names),
                    temperature(t.source, t.target),
                ],
                &slots,
                names,
            );
            target.celsius = !uses_fahrenheit(t.source, true);
            target.note = sourceless(snapshot, t.source, &slots);
            if read_only || target.unused || !app.get_can_edit_aquaero_target() {
                return target;
            }
            let shared = shared_target(snapshot, number);
            let allowed = if !shared {
                snapshot.target_output(number).map(|_| ())
            } else if app.get_can_edit_aquaero_shared_target() {
                snapshot.shared_target_group(number).map(|_| ())
            } else {
                Err(tr(
                    "Update the Coldplate service to change a shared aquaero PID target.",
                ))
            };
            let value = t
                .target
                .map_or(0, |v| shown_hundredths(t.source, v, fahrenheit, f64::round));
            editable(target, value, shared, allowed)
        })
        .collect::<Vec<_>>();
    let two_point = bank
        .two_point
        .iter()
        .enumerate()
        .map(|(i, &source)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::TwoPoint {number, ..} if usize::from(number) == i + 1),
            );
            AquaeroController {
                note: sourceless(snapshot, source, &slots),
                ..entry(
                    names.reading(
                        &format!("two-point{}", i + 1),
                        trf("Two-point {0}", &[&(i + 1)]),
                    ),
                    &[source_label(source, names)],
                    &slots,
                    names,
                )
            }
        })
        .collect::<Vec<_>>();
    let presets = bank
        .presets
        .iter()
        .enumerate()
        .map(|(i, &power)| {
            let slots = assigned_slots(
                snapshot,
                |c| matches!(c, Control::Preset {number, ..} if usize::from(number) == i + 1),
            );
            let number = (i + 1) as u16;
            let preset = entry(preset_name(number, names), &[percent(power)], &slots, names);
            if read_only || preset.unused || !app.get_can_edit_aquaero_preset() {
                return preset;
            }
            let shared = aquabus::preset_on_bus(snapshot, number);
            let allowed = if !shared {
                snapshot.preset_output(number).map(|_| ())
            } else if app.get_can_edit_aquaero_shared_preset() {
                snapshot.shared_preset_group(number).map(|_| ())
            } else {
                Err(tr(
                    "Update the Coldplate service to change a shared aquaero preset.",
                ))
            };
            editable(preset, i32::from(power), shared, allowed)
        })
        .collect::<Vec<_>>();
    let software = software::rows(
        snapshot,
        bank,
        !read_only && app.get_can_edit_aquaero_software(),
        names,
    );
    let aquabus = bank
        .aquabus
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, &control)| {
            let (_, source, setting) = control_info(control, fahrenheit, names);
            let name = controller_name(snapshot, control, names);
            let value = if control == Control::None {
                "—".to_owned()
            } else {
                setting
            };
            AquaeroController {
                name: names.fan(i + 5).into(),
                values: [name, source, value]
                    .map(SharedString::from)
                    .as_slice()
                    .into(),
                unused: control == Control::None,
                bus: true,
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    AquaeroSetup {
        aquabus: bank_of(&aquabus),
        undo_curve: undo.map_or(0, |i| i as i32 + 1),
        first_curve: first as i32,
        curves: curves.as_slice().into(),
        in_use: in_use::rows(snapshot, fahrenheit, names).as_slice().into(),
        targets: bank_of(&targets),
        two_point: bank_of(&two_point),
        presets: bank_of(&presets),
        software: bank_of(&software),
        software_users: bank.software_users.is_some(),
        software_unclear: bank
            .software_users
            .iter()
            .flatten()
            .any(|users| users.unclear),
        ..Default::default()
    }
}

pub(super) fn choose(rows: &ModelRc<AquaeroController>, chosen: i32, undo: Option<u16>) -> i32 {
    let find = |fits: &dyn Fn(&AquaeroController) -> bool| {
        rows.iter().position(|row| fits(&row)).map(|i| i as i32 + 1)
    };
    let used = usize::try_from(chosen - 1)
        .ok()
        .and_then(|i| rows.row_data(i))
        .is_some_and(|row| !row.unused);
    if used {
        return chosen;
    }
    undo.map(i32::from)
        .or_else(|| find(&|row| row.editable))
        .or_else(|| find(&|row| !row.unused))
        .unwrap_or_default()
}

fn plot(curve: &coldplate_ipc::aquaero::Curve, high: Option<i16>) -> Vec<PlotPoint> {
    let points = &curve.points;
    let (Some(low), Some(high)) = (points[0].temperature, high) else {
        return Vec::new();
    };
    if points
        .windows(2)
        .any(|pair| pair[0].temperature >= pair[1].temperature)
        || points.iter().any(|p| p.power > 10000)
    {
        return Vec::new();
    }
    let low = f32::from(low);
    let span = f32::from(high) - low;
    points
        .iter()
        .filter_map(|p| {
            Some(PlotPoint {
                x: (f32::from(p.temperature?) - low) / span,
                y: 1.0 - f32::from(p.power) / 10000.0,
            })
        })
        .collect()
}

impl Controller {
    pub(in crate::controller) fn review_aquaero_point(
        &mut self,
        curve: i32,
        point: i32,
        temperature: bool,
        value: &str,
    ) -> SharedString {
        let (Some(window), Some(snapshot), Ok(curve), Ok(point)) = (
            self.window.upgrade(),
            &self.aquaero.snapshot,
            u16::try_from(curve),
            u16::try_from(point),
        ) else {
            return SharedString::default();
        };
        let app = window.global::<App>();
        if self.aquaero.review.is_some()
            || app.get_other_view() != DeviceView::Controllers
            || app.get_aquaero_group() != 0
            || !app.get_can_edit_aquaero_point()
            || (temperature && !app.get_can_edit_aquaero_point_temperature())
        {
            return SharedString::default();
        }
        let field = if temperature {
            PointField::Temperature
        } else {
            PointField::Output
        };
        let fahrenheit =
            self.play.ui.temperature == super::super::settings::TemperatureUnit::Fahrenheit;
        if point != 0 && !point_supported(&app, field, point) {
            return SharedString::default();
        }
        let source = snapshot
            .controllers
            .as_ref()
            .and_then(|bank| bank.curves.get(usize::from(curve).checked_sub(1)?))
            .map(|c| c.source);
        let hundredths = || match field {
            PointField::Output => parse_preset(value),
            PointField::Temperature => parse_point_temperature(
                value,
                source.is_some_and(|source| uses_fahrenheit(source, fahrenheit)),
            ),
        };
        let review = self.aquaero.query;
        let edit = if shared_curve(snapshot, curve) {
            if !app.get_can_edit_aquaero_shared_point() {
                return SharedString::default();
            }
            let Some(bank) = snapshot.controllers.as_deref() else {
                return SharedString::default();
            };
            let change = if point == 0 {
                let Some(undo) = undo_shared_point(snapshot, curve, field, &app) else {
                    return SharedString::default();
                };
                Ok(undo)
            } else {
                snapshot
                    .shared_curve_group(curve)
                    .and_then(|(outputs, aquabus)| {
                        let change = SharedPointChange {
                            outputs,
                            aquabus,
                            curve,
                            point,
                            hundredths: hundredths()?,
                        };
                        snapshot.check_shared_point_change(field, change)?;
                        Ok(change)
                    })
            };
            change.map(|change| {
                let profile = &bank.curves[usize::from(curve - 1)];
                Edit::SharedPoint {
                    field,
                    source: profile.source,
                    start: profile.start,
                    edit: SharedPointEdit {
                        review,
                        change,
                        fans_only: false,
                        slots_checked: false,
                    },
                }
            })
        } else {
            let change = if point == 0 {
                let Some(undo) = undo_point(snapshot, curve, field, &app) else {
                    return SharedString::default();
                };
                Ok(undo)
            } else {
                snapshot.curve_output(curve).and_then(|output| {
                    let change = PointChange {
                        output,
                        curve,
                        point,
                        hundredths: hundredths()?,
                    };
                    check_point(snapshot, field, change)?;
                    Ok(change)
                })
            };
            change.map(|change| {
                Edit::Point(
                    field,
                    PointEdit {
                        review,
                        change,
                        fan_only: false,
                    },
                )
            })
        };
        self.aquaero.review = match edit {
            Ok(edit) => Some(edit),
            Err(reason) => {
                self.note(&reason);
                return reason.into();
            }
        };
        self.show_aquaero();
        SharedString::default()
    }

    pub(in crate::controller) fn review_aquaero_controller(
        &mut self,
        number: i32,
        value: &str,
    ) -> SharedString {
        let (Some(window), Some(snapshot), Ok(number)) = (
            self.window.upgrade(),
            &self.aquaero.snapshot,
            u16::try_from(number),
        ) else {
            return SharedString::default();
        };
        let app = window.global::<App>();
        if app.get_other_view() != DeviceView::Controllers || self.aquaero.review.is_some() {
            return SharedString::default();
        }
        let review = self.aquaero.query;
        let edit = match app.get_aquaero_group() {
            1 if shared_target(snapshot, number) => {
                if !app.get_can_edit_aquaero_shared_target() {
                    return SharedString::default();
                }
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return SharedString::default();
                };
                let fahrenheit =
                    self.play.ui.temperature == super::super::settings::TemperatureUnit::Fahrenheit;
                let change = if number == 0 {
                    let Some(undo) = undo_shared_target(snapshot) else {
                        return SharedString::default();
                    };
                    Ok(undo)
                } else {
                    shared_target_change(snapshot, number, value, fahrenheit)
                };
                change.map(|change| Edit::SharedTarget {
                    source: bank.targets[usize::from(change.pid) - 1].source,
                    edit: SharedTargetEdit {
                        review,
                        change,
                        fans_only: false,
                        slots_checked: false,
                    },
                })
            }
            1 if app.get_can_edit_aquaero_target() => {
                let fahrenheit =
                    self.play.ui.temperature == super::super::settings::TemperatureUnit::Fahrenheit;
                let change = if number == 0 {
                    let Some(undo) = undo_target(snapshot) else {
                        return SharedString::default();
                    };
                    Ok(undo)
                } else {
                    target_change(snapshot, number, value, fahrenheit)
                };
                change.map(|change| {
                    Edit::Target(TargetEdit {
                        review,
                        change,
                        fan_only: false,
                    })
                })
            }
            3 if app.get_can_edit_aquaero_shared_preset()
                && aquabus::preset_on_bus(snapshot, number) =>
            {
                let change = if number == 0 {
                    let Some(undo) = undo_shared_preset(snapshot) else {
                        return SharedString::default();
                    };
                    Ok(undo)
                } else {
                    shared_preset_change(snapshot, number, value)
                };
                change.map(|change| {
                    Edit::SharedPreset(SharedPresetEdit {
                        review,
                        change,
                        fans_only: false,
                        slots_checked: false,
                    })
                })
            }
            3 if app.get_can_edit_aquaero_preset() => {
                let change = if number == 0 {
                    let Some(undo) = undo_preset(snapshot) else {
                        return SharedString::default();
                    };
                    Ok(undo)
                } else {
                    preset_change(snapshot, number, value)
                };
                change.map(|change| {
                    Edit::Preset(PresetEdit {
                        review,
                        change,
                        fan_only: false,
                    })
                })
            }
            _ => return SharedString::default(),
        };
        match edit {
            Ok(edit) => {
                self.aquaero.review = Some(edit);
                self.show_aquaero();
                SharedString::default()
            }
            Err(reason) => {
                self.note(&reason);
                reason.into()
            }
        }
    }
}
