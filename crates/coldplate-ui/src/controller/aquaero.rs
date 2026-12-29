use std::rc::Rc;

use coldplate_ipc::aquaero::{
    AssignmentChange, AssignmentEdit, Control, ControllerEdit, Mode, ModeChange, ModeEdit, Names,
    Output, PointChange, PointEdit, PointField, PresetEdit, SharedAssignmentEdit,
    SharedPointChange, SharedPointEdit, SharedPresetEdit, SharedTargetEdit, Snapshot, SoftwareEdit,
    SourceEdit, StartEdit, TargetEdit, control_id, idle, parse_point_temperature, parse_preset,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::values::ValueInfo;
use coldplate_ipc::{AQUAERO_CONTROLLER_SINCE, AQUAERO_FAN_MOVE_SINCE, AquaeroStatus, Request};
use coldplate_proto::aquaero::{
    FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, TemperatureSource, USB_PRODUCT_ID,
    movable,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::{Awaiting, Controller};

mod aquabus;
mod backup;
mod changes;
mod feeds;
mod follow;
mod in_use;
mod moves;
pub(super) mod own_names;
mod software;
mod source;
mod start;
use crate::{
    App, AquaeroBank, AquaeroController, AquaeroCurve, AquaeroDestinations, AquaeroPointLimit,
    AquaeroPointOptions, AquaeroRow, AquaeroSetup, DeviceView, OtherDevice, PlotPoint, SensorFeed,
};
use changes::{
    check_point, preset_change, shared_preset_change, shared_target_change, target_change,
    undo_point, undo_preset, undo_shared_point, undo_shared_preset, undo_shared_target,
    undo_target,
};

#[derive(Clone, PartialEq, Eq)]
struct Unit {
    serial: String,
    status: AquaeroStatus,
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

fn mode_name(mode: Mode) -> String {
    match mode {
        Mode::Power => tr("Power (DC)"),
        Mode::Speed => tr("Speed (DC)"),
        Mode::Pwm => "PWM".to_owned(),
        Mode::Unknown(byte) => trf("Unknown ({0})", &[&format!("{byte:#04x}")]),
    }
}

fn output_row(name: String, output: Output) -> AquaeroRow {
    let mut mode = mode_name(output.mode);
    let other = output.flags & !(FLAG_HOLD_MINIMUM_POWER | FLAG_FUSE | FLAG_START_BOOST);
    if other != 0 {
        mode = trf("{0}, other flags {1}", &[&mode, &format!("{other:#04x}")]);
    }
    let power = trf(
        "{0} to {1}",
        &[&percent(output.min_power), &percent(output.max_power)],
    );
    let speed = trf("{0} to {1} rpm", &[&output.min_rpm, &output.max_rpm]);
    let hold = if output.flags & FLAG_HOLD_MINIMUM_POWER != 0 {
        tr("On")
    } else {
        tr("Off")
    };
    let boost = if output.flags & FLAG_START_BOOST != 0 {
        trf(
            "{0} for {1} s",
            &[&percent(output.boost_power), &output.boost_seconds],
        )
    } else {
        tr("Off")
    };
    let fuse = if output.flags & FLAG_FUSE != 0 {
        trf("{0} mA", &[&output.fuse_ma])
    } else {
        tr("Off")
    };
    row(name, [mode, power, speed, hold, boost, fuse])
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
            Some(TemperatureSource::Input(_) | TemperatureSource::Expansion(_))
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

fn control_info(control: Control, fahrenheit: bool, names: &Names) -> (String, String, String) {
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

fn controls(snapshot: &Snapshot) -> impl Iterator<Item = (u8, Control)> {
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

fn fan_rows(snapshot: &Snapshot, fahrenheit: bool, names: &Names) -> Vec<AquaeroRow> {
    controls(snapshot)
        .map(|(slot, control)| {
            let others: Vec<u8> = controls(snapshot)
                .filter(|&(n, c)| n != slot && c == control && c != Control::None)
                .map(|(n, _)| n)
                .collect();
            let (name, source, setting) = control_info(control, fahrenheit, names);
            row(
                names.fan(slot),
                [name, source, setting, slot_names(&others, names)],
            )
        })
        .collect()
}

fn assigned_slots(snapshot: &Snapshot, follows: impl Fn(Control) -> bool) -> Vec<u8> {
    controls(snapshot)
        .filter(|&(_, c)| follows(c))
        .map(|(slot, _)| slot)
        .collect()
}

fn entry(name: String, values: &[String], slots: &[u8], names: &Names) -> AquaeroController {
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

fn shared_preset(snapshot: &Snapshot, preset: u16) -> bool {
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
        note: allowed.err().unwrap_or_default().into(),
        ..row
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

fn point_supported(app: &App, field: PointField, point: u16) -> bool {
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

fn preset_name(number: u16, names: &Names) -> String {
    names.reading(&format!("preset{number}"), trf("Preset {0}", &[&number]))
}

fn assignment_choices(
    snapshot: &Snapshot,
    setup: &mut AquaeroSetup,
    can_share: bool,
    move_protocol: u32,
    fahrenheit: bool,
    own: &Names,
) {
    let can_move = move_protocol >= AQUAERO_CONTROLLER_SINCE;
    let Some(bank) = snapshot.controllers.as_deref() else {
        return;
    };
    let mut options = Vec::new();
    for (output, fan) in (1..).zip(&snapshot.outputs) {
        let mut names = vec![SharedString::from(moves::name(fan.control, own))];
        let mut details = vec![SharedString::default()];
        let mut numbers = vec![0];
        let mut shared = vec![false];
        let mut needs_update = !can_move;
        let from = match fan.control {
            Control::Preset { number, .. } => number,
            _ => 0,
        };
        let source = if from == 0 {
            Err(String::new())
        } else if shared_preset(snapshot, from) {
            snapshot.shared_preset_outputs(from).map(|_| from)
        } else {
            snapshot.assignment_source(output)
        };
        for (to, &power) in (1..).zip(&bank.presets).filter(|_| source.is_ok()) {
            let change = AssignmentChange { output, from, to };
            let single = snapshot.check_assignment_change(change).is_ok();
            let detail = if single {
                percent(power)
            } else if let Ok(group) = snapshot.shared_assignment(output, to) {
                if !can_share {
                    needs_update = true;
                    continue;
                }
                if group.to_outputs.contains(&true) {
                    // i18n: beside a preset that other fans already use; {0} is its power
                    trf("{0}, shared", &[&percent(power)])
                } else {
                    percent(power)
                }
            } else {
                continue;
            };
            names.push(preset_name(to, own).into());
            details.push(detail.into());
            numbers.push(i32::from(to));
            shared.push(!single);
        }
        for (to, control) in moves::destinations(snapshot, output, move_protocol) {
            let (name, detail) = moves::choice(control, fahrenheit, own);
            names.push(name.into());
            details.push(detail.into());
            numbers.push(i32::from(to));
            shared.push(false);
        }
        let problem = if names.len() > 1 {
            String::new()
        } else if let Err(reason) = source
            && !reason.is_empty()
        {
            reason
        } else if needs_update {
            tr("Update the Coldplate service to move this fan to another controller.")
        } else if !movable(control_id(fan.control)) {
            moves::immovable()
        } else {
            tr("No other controller is available for this fan.")
        };
        options.push(AquaeroDestinations {
            names: names.as_slice().into(),
            details: details.as_slice().into(),
            numbers: numbers.as_slice().into(),
            shared: shared.as_slice().into(),
            problem: problem.into(),
        });
    }
    let bus = bank.aquabus.into_iter().flatten();
    options.extend((5..).zip(bus).map(|(slot, control)| {
        moves::slot_choices(snapshot, slot, control, move_protocol, fahrenheit, own)
    }));
    setup.destinations = options.as_slice().into();
    let undo = moves::undo(snapshot).filter(|c| snapshot.move_since(*c) <= move_protocol);
    if let Some(change) = undo {
        setup.undo_assignment = i32::from(change.output);
    } else if can_share && let Some(change) = snapshot.previous_shared_assignment {
        if snapshot.check_shared_assignment_change(change).is_ok() {
            setup.undo_assignment = i32::from(change.output);
            setup.undo_shared_assignment = true;
        }
    } else {
        setup.undo_assignment = snapshot
            .previous_assignment
            .filter(|change| snapshot.check_assignment_change(*change).is_ok())
            .map_or(0, |change| i32::from(change.output));
    }
}

fn stored_controllers(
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
                    source::choices(snapshot, (i + 1) as u16, curve.source, fahrenheit, names)
                } else {
                    AquaeroDestinations::default()
                },
                start_limit: start.limit,
                start_note: start.note.into(),
                start_position: start::position(curve, curve.start, high).unwrap_or(-1.0),
                celsius: !uses_fahrenheit(curve.source, true),
                source: source_label(curve.source, names).into(),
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
            entry(
                names.reading(
                    &format!("two-point{}", i + 1),
                    trf("Two-point {0}", &[&(i + 1)]),
                ),
                &[source_label(source, names)],
                &slots,
                names,
            )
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
        fahrenheit,
        names,
    );
    let aquabus = bank
        .aquabus
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, &control)| {
            let (name, source, setting) = control_info(control, fahrenheit, names);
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

fn choose(rows: &ModelRc<AquaeroController>, chosen: i32, undo: Option<u16>) -> i32 {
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

const NOTICE_AQUAERO: i32 = 4;

fn target(change: ModeChange) -> String {
    mode_name(if change.pwm { Mode::Pwm } else { Mode::Power })
}

#[derive(Clone, Copy)]
enum Edit {
    Mode(ModeEdit),
    Assignment {
        edit: AssignmentEdit,
        from_power: u16,
        to_power: u16,
    },
    SharedAssignment {
        edit: SharedAssignmentEdit,
        from_power: u16,
        to_power: u16,
    },
    Controller {
        edit: ControllerEdit,
        after: Control,
    },
    Preset(PresetEdit),
    SharedPreset(SharedPresetEdit),
    Target(TargetEdit),
    SharedTarget {
        edit: SharedTargetEdit,
        source: u16,
    },
    Point(PointField, PointEdit),
    SharedPoint {
        field: PointField,
        edit: SharedPointEdit,
        source: u16,
        start: Option<i16>,
    },
    Software(SoftwareEdit),
    Start {
        edit: StartEdit,
        source: u16,
    },
    Source(SourceEdit),
}

impl Edit {
    fn live_source(self) -> Option<u16> {
        match self {
            Self::SharedPoint { edit, .. } if idle((edit.change.outputs, edit.change.aquabus)) => {
                None
            }
            Self::Start { edit, .. } if idle((edit.change.outputs, edit.change.aquabus)) => None,
            Self::Source(edit) => (!idle(edit.change.group())).then_some(edit.change.to),
            Self::SharedTarget { source, .. }
            | Self::SharedPoint { source, .. }
            | Self::Start { source, .. } => Some(source),
            _ => None,
        }
    }

    fn available(self, app: &App) -> bool {
        let can_edit_point = |field, point| {
            app.get_other_view() == DeviceView::Controllers
                && app.get_aquaero_group() == 0
                && app.get_can_edit_aquaero_point()
                && (field == PointField::Output || app.get_can_edit_aquaero_point_temperature())
                && point_supported(app, field, point)
        };
        match self {
            Self::Mode(_) => app.get_other_view() == DeviceView::Fans && app.get_can_edit_aquaero(),
            Self::Assignment { .. } => {
                app.get_other_view() == DeviceView::Fans && app.get_can_edit_aquaero_assignment()
            }
            Self::SharedAssignment { .. } => {
                app.get_other_view() == DeviceView::Fans
                    && app.get_can_edit_aquaero_shared_assignment()
            }
            Self::Controller { .. } => {
                app.get_other_view() == DeviceView::Fans && app.get_can_edit_aquaero_controller()
            }
            Self::Preset(_) | Self::SharedPreset(_) => {
                app.get_other_view() == DeviceView::Controllers
                    && app.get_aquaero_group() == 3
                    && app.get_can_edit_aquaero_preset()
                    && (matches!(self, Self::Preset(_)) || app.get_can_edit_aquaero_shared_preset())
            }
            Self::Point(field, edit) => can_edit_point(field, edit.change.point),
            Self::SharedPoint { field, edit, .. } => {
                app.get_can_edit_aquaero_shared_point() && can_edit_point(field, edit.change.point)
            }
            Self::Target(_) | Self::SharedTarget { .. } => {
                app.get_other_view() == DeviceView::Controllers
                    && app.get_aquaero_group() == 1
                    && app.get_can_edit_aquaero_target()
                    && (matches!(self, Self::Target(_)) || app.get_can_edit_aquaero_shared_target())
            }
            Self::Software(_) => software::available(app),
            Self::Start { .. } => start::available(app),
            Self::Source(_) => source::available(app),
        }
    }

    fn matches(self, snapshot: &Snapshot) -> bool {
        match self {
            Self::Mode(ModeEdit { change, .. }) => {
                let expected = if change.pwm { Mode::Pwm } else { Mode::Power };
                snapshot.outputs[usize::from(change.output) - 1].mode == expected
            }
            Self::Assignment {
                edit,
                from_power,
                to_power,
            } => {
                let change = edit.change;
                snapshot.check_assignment_change(change.inverse()).is_ok()
                    && snapshot.controllers.as_ref().is_some_and(|bank| {
                        bank.presets[usize::from(change.from - 1)] == from_power
                            && bank.presets[usize::from(change.to - 1)] == to_power
                    })
            }
            Self::SharedAssignment {
                edit,
                from_power,
                to_power,
            } => {
                let change = edit.change;
                snapshot
                    .check_shared_assignment_change(change.inverse())
                    .is_ok()
                    && snapshot.controllers.as_ref().is_some_and(|bank| {
                        bank.presets[usize::from(change.from - 1)] == from_power
                            && bank.presets[usize::from(change.to - 1)] == to_power
                    })
            }
            Self::Controller { edit, after } => {
                snapshot.fan_control(edit.change.output) == Some(after)
            }
            Self::SharedPoint {
                field,
                edit,
                source,
                start,
            } => snapshot.matches_shared_point(field, edit.change, source, start),
            Self::Point(field, PointEdit { change, .. }) => {
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return false;
                };
                let curve = &bank.curves[usize::from(change.curve - 1)];
                let point = curve.points[usize::from(change.point - 1)];
                let matches = match field {
                    PointField::Output => point.power == change.hundredths,
                    PointField::Temperature => point.temperature == Some(change.hundredths as i16),
                };
                matches
                    && snapshot.outputs[usize::from(change.output - 1)].control
                        == Control::Curve {
                            number: change.curve,
                            source: curve.source,
                            start: curve.start,
                        }
            }
            Self::Target(TargetEdit { change, .. }) => {
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return false;
                };
                let target = bank.targets[usize::from(change.pid - 1)];
                target.target == Some(change.hundredths)
                    && snapshot.outputs[usize::from(change.output - 1)].control
                        == Control::Pid {
                            number: change.pid,
                            source: target.source,
                            target: target.target,
                        }
            }
            Self::SharedTarget { edit, source } => {
                snapshot.matches_shared_target(edit.change, source)
            }
            Self::Preset(PresetEdit { change, .. }) => {
                snapshot.preset_output(change.preset) == Ok(change.output)
                    && snapshot.outputs[usize::from(change.output) - 1].control
                        == Control::Preset {
                            number: change.preset,
                            hundredths: change.hundredths,
                        }
            }
            Self::SharedPreset(SharedPresetEdit { change, .. }) => {
                snapshot.shared_preset_group(change.preset) == Ok((change.outputs, change.aquabus))
                    && snapshot.controllers.as_ref().is_some_and(|bank| {
                        bank.presets[usize::from(change.preset) - 1] == change.hundredths
                    })
            }
            Self::Software(SoftwareEdit { change, .. }) => software::matches(snapshot, change),
            Self::Start { edit, source } => snapshot.matches_start(edit.change, source),
            Self::Source(edit) => snapshot.matches_source(edit.change),
        }
    }

    fn failure(self, problem: String, names: &Names) -> String {
        let outputs = match self {
            Self::SharedAssignment { edit, .. } => edit.change.outputs(),
            Self::SharedPreset(edit) => edit.change.outputs,
            Self::SharedTarget { edit, .. } => edit.change.outputs,
            Self::SharedPoint { edit, .. } => edit.change.outputs,
            Self::Start { edit, .. } => edit.change.outputs,
            Self::Source(edit) => edit.change.outputs,
            _ => return problem,
        };
        if idle((outputs, aquabus::edit_slots(self))) {
            return problem;
        }
        let fans = aquabus::group_names(outputs, aquabus::edit_slots(self), names);
        trf("Check {0} now. {1}", &[&fans, &problem])
    }

    fn result(self, snapshot: &Snapshot, fahrenheit: bool, names: &Names) -> String {
        let result = match self {
            Self::Mode(ModeEdit { change, .. }) => trf(
                "Fan {0} now reads back as {1}. Check the fan speed.",
                &[&change.output, &target(change)],
            ),
            Self::Assignment { edit, to_power, .. } => trf(
                "Fan {0} now reads back on preset {1} at {2}. Check the fan speed. The settings may change after a restart.",
                &[&edit.change.output, &edit.change.to, &percent(to_power)],
            ),
            Self::SharedAssignment { edit, to_power, .. } => trf(
                "Fan {0} now reads back on preset {1} at {2}. Check {3}. The settings may change after a restart.",
                &[
                    &edit.change.output,
                    &edit.change.to,
                    &percent(to_power),
                    &shared_fan_names(edit.change.outputs(), names),
                ],
            ),
            // i18n: {0} is the fan's number, {1} its new controller such as PID 2, Software sensor 2, Target 35 °C
            Self::Controller { edit, after } => trf(
                "Fan {0} now reads back on {1}. Check the fan speed. The settings may change after a restart.",
                &[&edit.change.output, &moves::label(after, fahrenheit, names)],
            ),
            Self::Point(field, PointEdit { change, .. }) => trf(
                "Curve {0}, point {1} reads back as {2}. Check fan {3} under Outputs. The settings may change after a restart.",
                &[
                    &change.curve,
                    &change.point,
                    &match field {
                        PointField::Output => percent(change.hundredths),
                        PointField::Temperature => degrees(
                            snapshot.controllers.as_ref().map_or(0, |bank| {
                                bank.curves[usize::from(change.curve - 1)].source
                            }),
                            change.hundredths as i16,
                            fahrenheit,
                        ),
                    },
                    &change.output,
                ],
            ),
            Self::SharedPoint {
                field,
                edit,
                source,
                ..
            } => {
                let change = edit.change;
                let value = match field {
                    PointField::Output => percent(change.hundredths),
                    PointField::Temperature => {
                        degrees(source, change.hundredths as i16, fahrenheit)
                    }
                };
                if idle((change.outputs, change.aquabus)) {
                    // i18n: {0} is a curve's number, {1} a point's number, {2} a temperature or an output in percent
                    trf(
                        "Curve {0}, point {1} reads back as {2}. No fan uses this curve yet. The settings may change after a restart.",
                        &[&change.curve, &change.point, &value],
                    )
                } else {
                    trf(
                        "Curve {0}, point {1} reads back as {2}. Check {3} under Outputs. The settings may change after a restart.",
                        &[
                            &change.curve,
                            &change.point,
                            &value,
                            &aquabus::group_names(change.outputs, change.aquabus, names),
                        ],
                    )
                }
            }
            Self::Target(TargetEdit { change, .. }) => trf(
                "PID {0} reads back as {1}. Check fan {2} under Outputs. The settings may change after a restart.",
                &[
                    &change.pid,
                    &degrees(
                        snapshot
                            .controllers
                            .as_ref()
                            .map_or(0, |bank| bank.targets[usize::from(change.pid - 1)].source),
                        change.hundredths,
                        fahrenheit,
                    ),
                    &change.output,
                ],
            ),
            Self::SharedTarget { edit, source } => {
                let change = edit.change;
                trf(
                    "PID {0} reads back as {1}. Check {2} under Outputs. The settings may change after a restart.",
                    &[
                        &change.pid,
                        &degrees(source, change.hundredths, fahrenheit),
                        &aquabus::group_names(change.outputs, change.aquabus, names),
                    ],
                )
            }
            Self::Preset(PresetEdit { change, .. }) => trf(
                "Preset {0} reads back as {1}. Check fan {2} under Outputs. The settings may change after a restart.",
                &[&change.preset, &percent(change.hundredths), &change.output],
            ),
            Self::SharedPreset(SharedPresetEdit { change, .. }) => {
                let fans = aquabus::group_names(change.outputs, change.aquabus, names);
                trf(
                    "Preset {0} reads back as {1}. Check {2} under Outputs. The settings may change after a restart.",
                    &[&change.preset, &percent(change.hundredths), &fans],
                )
            }
            Self::Software(SoftwareEdit { change, .. }) => {
                software::result(snapshot, change, names)
            }
            Self::Start { edit, source } => start::result(edit.change, source, fahrenheit, names),
            Self::Source(edit) => source::result(edit.change, names),
        };
        if let Some(source) = self.live_source()
            && let Err(missing) = snapshot.check_input(source)
        {
            format!("{missing} {result}")
        } else {
            result
        }
    }
}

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
                    read_only,
                })
            });
        if current != self.aquaero.selected {
            self.clear_aquaero();
            self.aquaero.selected = current;
            self.read_aquaero();
        } else if self.aquaero.review.is_some_and(|edit| !edit.available(app)) {
            self.aquaero.review = None;
            self.show_aquaero();
        } else if let Some(source) = self.aquaero.review.and_then(Edit::live_source) {
            app.set_aquaero_live_input(self.live_aquaero_input(source).unwrap_or_default().into());
        }
        self.show_aquaero_sources(app);
    }

    fn aquaero_source_value(&self, source: u16) -> Option<f64> {
        let serial = &self.aquaero.selected.as_ref()?.serial;
        let device = coldplate_engine::readings::Source::aquaero_usb(serial, "aquaero");
        let slot = match TemperatureSource::from_raw(source)? {
            TemperatureSource::Software(n) => format!("soft{n}"),
            TemperatureSource::Input(n) | TemperatureSource::Expansion(n) => format!("temp{n}"),
            TemperatureSource::Virtual(n) => format!("virtual{n}"),
        };
        self.reading_raw(&format!("host/{}{slot}", device.prefix))
            .filter(|value| (value * 100.0).round() != f64::from(i16::MAX))
    }

    fn live_aquaero_input(&self, source: u16) -> Option<String> {
        if !TemperatureSource::confirmed(source) {
            return None;
        }
        let value = self.aquaero_source_value(source)?;
        let raw = i16::try_from((value * 100.0).round() as i64).ok()?;
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        Some(degrees(source, raw, fahrenheit))
    }

    pub(super) fn review_aquaero(&mut self, output: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if output == 0 {
            self.aquaero.review = None;
            self.show_aquaero();
            return;
        }
        if app.get_other_view() != DeviceView::Fans || !app.get_can_edit_aquaero() {
            return;
        }
        self.aquaero.review = self.aquaero.snapshot.as_ref().and_then(|s| {
            Some(Edit::Mode(ModeEdit {
                review: self.aquaero.query,
                change: s.other_mode(u8::try_from(output).ok()?).ok()?,
                fan_only: false,
            }))
        });
        self.show_aquaero();
    }

    pub(super) fn review_aquaero_assignment(&mut self, output: i32, preset: i32, shared: bool) {
        let (Some(window), Some(snapshot), Ok(output), Ok(to)) = (
            self.window.upgrade(),
            &self.aquaero.snapshot,
            u8::try_from(output),
            u16::try_from(preset),
        ) else {
            return;
        };
        let app = window.global::<App>();
        if self.aquaero.review.is_some()
            || app.get_other_view() != DeviceView::Fans
            || !app.get_can_edit_aquaero_assignment()
            || (shared && !app.get_can_edit_aquaero_shared_assignment())
        {
            return;
        }
        let Some(bank) = snapshot.controllers.as_deref() else {
            return;
        };
        let review = self.aquaero.query;
        let undo = output == 0 && to == 0;
        if !shared && app.get_can_edit_aquaero_controller() {
            let change = if undo {
                moves::undo(snapshot)
            } else if to >= coldplate_proto::aquaero::CONTROLLER_PID {
                moves::change(snapshot, output, to)
            } else {
                None
            };
            if let Some(change) = change
                && let Some(after) = snapshot.control_for(change.to)
            {
                self.aquaero.review = Some(Edit::Controller {
                    edit: ControllerEdit {
                        review,
                        change,
                        fan_only: false,
                    },
                    after,
                });
                self.show_aquaero();
                return;
            }
        }
        self.aquaero.review = Some(if shared {
            let change = if undo {
                snapshot.previous_shared_assignment
            } else {
                snapshot.shared_assignment(output, to).ok()
            };
            let Some(change) = change else {
                return;
            };
            if snapshot.check_shared_assignment_change(change).is_err() {
                return;
            }
            Edit::SharedAssignment {
                edit: SharedAssignmentEdit {
                    review,
                    change,
                    fans_only: false,
                },
                from_power: bank.presets[usize::from(change.from - 1)],
                to_power: bank.presets[usize::from(change.to - 1)],
            }
        } else {
            let change = if undo {
                snapshot.previous_assignment
            } else {
                snapshot
                    .assignment_source(output)
                    .ok()
                    .map(|from| AssignmentChange { output, from, to })
            };
            let Some(change) = change else {
                return;
            };
            if snapshot.check_assignment_change(change).is_err() {
                return;
            }
            Edit::Assignment {
                edit: AssignmentEdit {
                    review,
                    change,
                    fan_only: false,
                },
                from_power: bank.presets[usize::from(change.from - 1)],
                to_power: bank.presets[usize::from(change.to - 1)],
            }
        });
        self.show_aquaero();
    }

    pub(super) fn review_aquaero_point(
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
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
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

    pub(super) fn review_aquaero_controller(&mut self, number: i32, value: &str) -> SharedString {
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
                    self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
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
                    self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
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
                        || self.live_aquaero_input(*source).is_some())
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
                    && self.live_aquaero_input(*source).is_some()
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
                        || self.live_aquaero_input(*source).is_some())
            }
            Edit::Source(edit) => {
                edit.fans_only = fan_only;
                edit.slots_checked = slots_checked;
                edit.review == self.aquaero.query
                    && snapshot.check_source(*edit).is_ok()
                    && (idle(edit.change.group())
                        || self.live_aquaero_input(edit.change.to).is_some())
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
        {
            self.read_aquaero();
        }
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
        if unit.read_only && edit.is_some() {
            return;
        }
        let serial = unit.serial.clone();
        self.aquaero.pending_file = None;
        self.aquaero.snapshot = None;
        self.aquaero.review = None;
        self.aquaero.writing = edit.map(|e| (unit.clone(), e));
        self.aquaero.confirmed = None;
        self.aquaero.query = self.aquaero.query.wrapping_add(1);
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

    pub(super) fn show_aquaero(&self) {
        let (Some(window), Some(unit), Some(snapshot)) = (
            self.window.upgrade(),
            &self.aquaero.selected,
            &self.aquaero.snapshot,
        ) else {
            return;
        };
        let names = &self.aquaero_names(&unit.serial);
        let outputs: Vec<_> = snapshot
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| output_row(names.fan(i + 1), *o))
            .collect();
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        let mut mode_targets = Vec::<SharedString>::new();
        let mut problems = Vec::<SharedString>::new();
        for i in 0..snapshot.outputs.len() {
            let (after, reason) = match snapshot.other_mode((i + 1) as u8) {
                Ok(change) => (target(change), String::new()),
                Err(reason) => (String::new(), reason),
            };
            mode_targets.push(after.into());
            problems.push(reason.into());
        }
        let undo = snapshot
            .previous
            .filter(|change| snapshot.other_mode(change.output).as_ref() == Ok(change));
        let mut review_fans = Vec::new();
        let mut review_groups = Vec::new();
        let mut review_lines = Vec::new();
        let mut review_source = String::new();
        let mut review_neighbours = String::new();
        let mut review_curve = 0;
        let mut review_point = 0;
        let mut review_power = 0.0;
        let mut review_temperature = false;
        let mut review_position = 0.0;
        let mut extended = None;
        let reading = |source: u16| {
            let input = snapshot.source_reading(source)?;
            let text = trf(
                "{0} at last read: {1}",
                &[
                    &source_label(source, names),
                    &degrees(source, input, fahrenheit),
                ],
            );
            Some(text)
        };
        let note = |source: u16| {
            snapshot
                .source_note(source, |v| degrees(source, v, fahrenheit))
                .unwrap_or_default()
        };
        let mut review_note = String::new();
        let mut review_start = String::new();
        let mut review_move_details = Vec::new();
        let (review_output, review_preset, [review_title, review_before, review_after]) = match self
            .aquaero
            .review
        {
            Some(Edit::Mode(ModeEdit { change, .. })) => {
                let before = mode_name(snapshot.outputs[usize::from(change.output) - 1].mode);
                let title = trf("Fan {0} mode", &[&change.output]);
                (change.output, 0, [title, before, target(change)])
            }
            Some(Edit::Assignment {
                edit,
                from_power,
                to_power,
            }) => {
                let change = edit.change;
                let preset =
                    |number: u16, power: u16| trf("Preset {0} ({1})", &[&number, &percent(power)]);
                let changed = [
                    names.fan(change.output),
                    preset(change.from, from_power),
                    preset(change.to, to_power),
                ];
                (change.output, 0, changed)
            }
            Some(Edit::SharedAssignment {
                edit,
                from_power,
                to_power,
            }) => {
                let change = edit.change;
                let after = change.inverse();
                let members = |outputs| {
                    let numbers = shared_fans(outputs)
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>();
                    if numbers.is_empty() {
                        tr("None")
                    } else {
                        numbers.join(", ")
                    }
                };
                review_groups.push(row(
                    preset_name(change.from, names),
                    [
                        percent(from_power),
                        members(change.from_outputs),
                        members(after.to_outputs),
                    ],
                ));
                review_groups.push(row(
                    preset_name(change.to, names),
                    [
                        percent(to_power),
                        members(change.to_outputs),
                        members(after.from_outputs),
                    ],
                ));
                review_fans.extend(shared_fans(change.outputs()));
                let changed = [
                    names.fan(change.output),
                    preset_name(change.from, names),
                    preset_name(change.to, names),
                ];
                (change.output, 0, changed)
            }
            Some(Edit::Controller { edit, .. }) => {
                let Some(review) = moves::review(snapshot, edit.change, fahrenheit, names) else {
                    return;
                };
                review_groups = review.groups;
                review_move_details = review.details;
                review_note = review.note;
                (edit.change.output, 0, review.change)
            }
            Some(edit @ (Edit::Point(..) | Edit::SharedPoint { .. })) => {
                let (field, number, position, hundredths, output) = match edit {
                    Edit::Point(field, PointEdit { change, .. }) => (
                        field,
                        change.curve,
                        change.point,
                        change.hundredths,
                        change.output,
                    ),
                    Edit::SharedPoint { field, edit, .. } => {
                        let change = edit.change;
                        review_fans.extend(shared_fans(change.outputs));
                        (field, change.curve, change.point, change.hundredths, 0)
                    }
                    _ => return,
                };
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return;
                };
                let curve = &bank.curves[usize::from(number - 1)];
                let index = usize::from(position - 1);
                let point = curve.points[index];
                let Some(temp) = point.temperature else {
                    return;
                };
                if self.aquaero.review.and_then(Edit::live_source).is_some() || output > 0 {
                    let Some(input) = reading(curve.source) else {
                        return;
                    };
                    review_source = input;
                    review_note = note(curve.source);
                }
                review_curve = i32::from(number);
                review_point = i32::from(position);
                let format_point = |i: usize| match field {
                    PointField::Output => percent(curve.points[i].power),
                    PointField::Temperature => curve.points[i]
                        .temperature
                        .map_or_else(|| "—".to_owned(), |v| degrees(curve.source, v, fahrenheit)),
                };
                review_neighbours = if position == 1 || position == 16 {
                    let neighbour = if position == 1 { 2 } else { 15 };
                    trf(
                        "Point {0}: {1}",
                        &[&neighbour, &format_point(neighbour - 1)],
                    )
                } else {
                    trf(
                        "Point {0}: {1}, point {2}: {3}",
                        &[
                            &(position - 1),
                            &format_point(index - 1),
                            &(position + 1),
                            &format_point(index + 1),
                        ],
                    )
                };
                review_temperature = field == PointField::Temperature;
                let (fixed, proposed) = match field {
                    PointField::Output => {
                        review_power = f32::from(hundredths) / 10000.0;
                        (degrees(curve.source, temp, fahrenheit), percent(hundredths))
                    }
                    PointField::Temperature => {
                        let (Some(low), Some(high)) =
                            (curve.points[0].temperature, curve.points[15].temperature)
                        else {
                            return;
                        };
                        let value = hundredths as i16;
                        if value > high {
                            extended = Some((number, value));
                        }
                        review_position = f32::from(value - low) / f32::from(high.max(value) - low);
                        review_power = f32::from(point.power) / 10000.0;
                        let proposed = proposed_degrees(curve.source, value, fahrenheit);
                        (percent(point.power), proposed)
                    }
                };
                let title = match field {
                    PointField::Output => trf(
                        "Curve {0}, point {1} output at {2}",
                        &[&number, &position, &fixed],
                    ),
                    PointField::Temperature => trf(
                        "Curve {0}, point {1} temperature at {2} output",
                        &[&number, &position, &fixed],
                    ),
                };
                (output, 0, [title, format_point(index), proposed])
            }
            Some(Edit::Target(TargetEdit { change, .. })) => {
                let fan = snapshot.outputs[usize::from(change.output - 1)];
                let Control::Pid {
                    source,
                    target: Some(before),
                    ..
                } = fan.control
                else {
                    return;
                };
                let Some(input) = reading(source) else {
                    return;
                };
                review_source = input;
                review_note = note(source);
                let changed = [
                    trf("PID {0} target", &[&change.pid]),
                    degrees(source, before, fahrenheit),
                    proposed_degrees(source, change.hundredths, fahrenheit),
                ];
                (change.output, 0, changed)
            }
            Some(Edit::SharedTarget { edit, source }) => {
                let change = edit.change;
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return;
                };
                let pid = bank.targets[usize::from(change.pid) - 1];
                let (Some(before), Some(input)) = (pid.target, reading(source)) else {
                    return;
                };
                review_source = input;
                review_note = note(source);
                review_fans.extend(shared_fans(change.outputs));
                let changed = [
                    trf("PID {0} target", &[&change.pid]),
                    degrees(source, before, fahrenheit),
                    proposed_degrees(source, change.hundredths, fahrenheit),
                ];
                (0, 0, changed)
            }
            Some(Edit::Preset(PresetEdit { change, .. })) => {
                let (_, _, before) = control_info(
                    snapshot.outputs[usize::from(change.output) - 1].control,
                    fahrenheit,
                    names,
                );
                let changed = [
                    trf("Preset {0} power", &[&change.preset]),
                    before,
                    percent(change.hundredths),
                ];
                (change.output, change.preset, changed)
            }
            Some(Edit::SharedPreset(SharedPresetEdit { change, .. })) => {
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return;
                };
                review_fans.extend(shared_fans(change.outputs));
                let before = bank.presets[usize::from(change.preset) - 1];
                let changed = [
                    trf("Preset {0} power", &[&change.preset]),
                    percent(before),
                    percent(change.hundredths),
                ];
                (0, change.preset, changed)
            }
            Some(Edit::Software(SoftwareEdit { change, .. })) => {
                let Some(lines) = software::review(snapshot, change) else {
                    return;
                };
                review_lines = lines;
                let title = software::name(change.sensor, names);
                (0, 0, [title, String::new(), String::new()])
            }
            Some(Edit::Start { edit, source }) => {
                let change = edit.change;
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return;
                };
                let curve = &bank.curves[usize::from(change.curve - 1)];
                let Some(before) = curve.start else {
                    return;
                };
                if self.aquaero.review.and_then(Edit::live_source).is_some() {
                    let Some(input) = reading(source) else {
                        return;
                    };
                    review_source = input;
                    review_note = note(source);
                }
                review_start = start::review_note(snapshot, change, curve);
                review_position =
                    start::position(curve, Some(change.hundredths), curve.points[15].temperature)
                        .unwrap_or(-1.0);
                review_curve = i32::from(change.curve);
                review_fans.extend(shared_fans(change.outputs));
                let changed = [
                    // i18n: {0} is a curve's number
                    trf("Curve {0} start temperature", &[&change.curve]),
                    degrees(source, before, fahrenheit),
                    proposed_degrees(source, change.hundredths, fahrenheit),
                ];
                (0, 0, changed)
            }
            Some(Edit::Source(edit)) => {
                let change = edit.change;
                let Some(review) = source::review(snapshot, change, fahrenheit, names) else {
                    return;
                };
                if !idle(change.group()) {
                    let Some(input) = reading(change.to) else {
                        return;
                    };
                    review_source = input;
                }
                review_note = review.note;
                review_move_details = review.details;
                review_curve = i32::from(change.curve);
                review_fans.extend(shared_fans(change.outputs));
                (0, 0, review.change)
            }
            None => (0, 0, Default::default()),
        };
        let (review_slots, review_slot_details) =
            aquabus::review_slots(self.aquaero.review, snapshot);
        let app = window.global::<App>();
        if let Some(source) = self.aquaero.review.and_then(Edit::live_source) {
            app.set_aquaero_live_input(self.live_aquaero_input(source).unwrap_or_default().into());
        }
        let undo_pid = if app.get_can_edit_aquaero_shared_target()
            && snapshot.previous_shared_target.is_some()
        {
            undo_shared_target(snapshot).map(|c| c.pid)
        } else {
            undo_target(snapshot).map(|c| c.pid)
        };
        let undo_number = if app.get_can_edit_aquaero_shared_preset()
            && snapshot.previous_shared_preset.is_some()
        {
            undo_shared_preset(snapshot).map(|c| c.preset)
        } else {
            undo_preset(snapshot).map(|c| c.preset)
        };
        let undo_start = (!unit.read_only && app.get_can_edit_aquaero_start())
            .then(|| start::undo(snapshot))
            .flatten()
            .map(|c| c.curve);
        let undo_source = (!unit.read_only && app.get_can_edit_aquaero_source())
            .then(|| source::undo(snapshot))
            .flatten()
            .map(|c| c.curve);
        let mut setup =
            stored_controllers(snapshot, unit.read_only, fahrenheit, names, &app, extended);
        if let Some(curve) = undo_source.or(undo_start) {
            setup.first_curve = i32::from(curve) - 1;
        }
        if !unit.read_only && app.get_can_edit_aquaero_assignment() {
            assignment_choices(
                snapshot,
                &mut setup,
                app.get_can_edit_aquaero_shared_assignment(),
                if app.get_can_move_aquaero_fan() {
                    AQUAERO_FAN_MOVE_SINCE
                } else if app.get_can_edit_aquaero_controller() {
                    AQUAERO_CONTROLLER_SINCE
                } else {
                    0
                },
                fahrenheit,
                names,
            );
        }
        let chosen = choose(&setup.presets.rows, app.get_aquaero_preset(), undo_number);
        app.set_aquaero_preset(chosen);
        let chosen = choose(&setup.targets.rows, app.get_aquaero_target(), undo_pid);
        app.set_aquaero_target(chosen);
        app.set_aquaero_setup(AquaeroSetup {
            read_query: self.aquaero.query as i32,
            review_assignment: matches!(
                self.aquaero.review,
                Some(
                    Edit::Assignment { .. }
                        | Edit::SharedAssignment { .. }
                        | Edit::Controller { .. }
                )
            ),
            review_move: matches!(self.aquaero.review, Some(Edit::Controller { .. })),
            review_move_details: review_move_details
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>()
                .as_slice()
                .into(),
            review_groups: review_groups.as_slice().into(),
            review_lines: review_lines.as_slice().into(),
            mode_targets: mode_targets.as_slice().into(),
            mode_problems: problems.as_slice().into(),
            undo_output: undo.map_or(0, |c| i32::from(c.output)),
            undo_preset: undo_number.map_or(0, i32::from),
            undo_target: undo_pid.map_or(0, i32::from),
            undo_software: software::undo(snapshot).map_or(0, |c| i32::from(c.sensor)),
            undo_start: undo_start.map_or(0, i32::from),
            undo_source: undo_source.map_or(0, i32::from),
            review_curve_source: matches!(self.aquaero.review, Some(Edit::Source(_))),
            review_source: review_source.into(),
            review_note: review_note.into(),
            review_start: review_start.into(),
            review_neighbours: review_neighbours.into(),
            review_curve,
            review_point,
            review_power,
            review_position,
            review_temperature,
            review_output: i32::from(review_output),
            review_fans: review_fans.as_slice().into(),
            review_slots: review_slots.as_slice().into(),
            review_slot_details: review_slot_details.as_slice().into(),
            review_slot_names: review_slots
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
                .into(),
            review_preset: i32::from(review_preset),
            review_title: review_title.into(),
            review_before: review_before.into(),
            review_after: review_after.into(),
            change_result: self
                .aquaero
                .confirmed
                .map(|edit| edit.result(snapshot, fahrenheit, names))
                .unwrap_or_default()
                .into(),
            ready: true,
            firmware_note: coldplate_proto::versions::AQUAERO
                .note(snapshot.status.firmware)
                .unwrap_or_default()
                .into(),
            outputs: outputs.as_slice().into(),
            fans: fan_rows(snapshot, fahrenheit, names).as_slice().into(),
            ..setup
        });
        self.show_aquaero_sources(&app);
    }
}
