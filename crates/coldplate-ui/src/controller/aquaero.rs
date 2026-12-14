use coldplate_ipc::aquaero::{
    AssignmentChange, AssignmentEdit, Control, ControllerEdit, Mode, ModeChange, ModeEdit, Output,
    PointChange, PointEdit, PointField, PresetChange, PresetEdit, SharedAssignmentEdit,
    SharedPointChange, SharedPointEdit, SharedPresetChange, SharedPresetEdit, SharedTargetChange,
    SharedTargetEdit, Snapshot, TargetChange, TargetEdit, parse_point_temperature, parse_preset,
    parse_target, software_state_name, source_name,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::values::ValueInfo;
use coldplate_ipc::{AquaeroStatus, Request};
use coldplate_proto::aquaero::{
    FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, TemperatureSource, USB_PRODUCT_ID,
};
use slint::{ComponentHandle, SharedString};

use super::{Awaiting, Controller};

mod follow;
mod moves;
use crate::{
    App, AquaeroCurve, AquaeroDestinations, AquaeroPointOptions, AquaeroRow, AquaeroSetup,
    DeviceView, OtherDevice, PlotPoint,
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
    snapshot: Option<(Snapshot, String)>,
    review: Option<Edit>,
    writing: Option<(Unit, Edit)>,
    confirmed: Option<Edit>,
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

fn output_row(number: usize, output: Output) -> AquaeroRow {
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
    row(
        trf("Fan {0}", &[&number]),
        [mode, power, speed, hold, boost, fuse],
    )
}

fn celsius(raw: i16) -> String {
    format!("{} °C", f64::from(raw) / 100.0)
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

fn control_info(control: Control, fahrenheit: bool) -> (String, String, String) {
    let blank = || "—".to_owned();
    match control {
        Control::Curve {
            number,
            source,
            start,
        } => (
            trf("Curve {0}", &[&number]),
            source_name(source),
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
            source_name(source),
            target.map_or_else(blank, |v| {
                trf("Target {0}", &[&degrees(source, v, fahrenheit)])
            }),
        ),
        Control::TwoPoint { number, source } => (
            trf("Two-point {0}", &[&number]),
            source_name(source),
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
    }
}

fn controller_rows(snapshot: &Snapshot, fahrenheit: bool) -> Vec<AquaeroRow> {
    let mut rows = Vec::new();
    for (i, output) in snapshot.outputs.iter().enumerate() {
        let control = output.control;
        let assigned = control != Control::None;
        if assigned && snapshot.outputs[..i].iter().any(|o| o.control == control) {
            continue;
        }
        let fans = snapshot
            .outputs
            .iter()
            .enumerate()
            .filter(|(n, o)| *n == i || (assigned && o.control == control))
            .map(|(n, _)| trf("Fan {0}", &[&(n + 1)]))
            .collect::<Vec<_>>()
            .join(", ");
        let (name, source, setting) = control_info(control, fahrenheit);
        rows.push(row(fans, [name, source, setting]));
    }
    rows
}

fn assigned_outputs(snapshot: &Snapshot, follows: impl Fn(Control) -> bool) -> String {
    let bus = snapshot.controllers.as_ref().and_then(|bank| bank.aquabus);
    let slots: Vec<u8> = (1..)
        .zip(
            snapshot
                .outputs
                .iter()
                .map(|o| o.control)
                .chain(bus.into_iter().flatten()),
        )
        .filter(|&(_, c)| follows(c))
        .map(|(slot, _)| slot)
        .collect();
    slot_names(&slots)
}

fn slot_names(slots: &[u8]) -> String {
    let mut names: Vec<_> = slots
        .iter()
        .filter(|&&slot| slot <= 4)
        .map(|slot| trf("Fan {0}", &[slot]))
        .collect();
    let bus: Vec<_> = slots
        .iter()
        .filter(|&&slot| slot > 4)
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
}

#[derive(Default)]
struct ControllerChoices {
    labels: Vec<SharedString>,
    numbers: Vec<i32>,
    shared: Vec<bool>,
}

impl ControllerChoices {
    fn add(&mut self, number: u16, shared: bool, choice: Result<String, String>) -> String {
        let label = match choice {
            Ok(label) => label,
            Err(reason) => return reason,
        };
        self.labels.push(label.into());
        self.numbers.push(i32::from(number));
        self.shared.push(shared);
        if shared {
            tr("Available for all listed fans")
        } else {
            tr("Available")
        }
    }
}

fn shared_fan_names(outputs: [bool; 4]) -> String {
    shared_fans(outputs)
        .map(|number| trf("Fan {0}", &[&number]))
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
        > 1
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
    let fans = if shared {
        snapshot.shared_curve_outputs(number).and_then(|outputs| {
            if !app.get_can_edit_aquaero_shared_point() {
                return Err(tr(
                    "Update the Coldplate service to change a shared aquaero curve.",
                ));
            }
            Ok(shared_fan_names(outputs))
        })
    } else {
        snapshot
            .curve_output(number)
            .map(|output| trf("Fan {0}", &[&output]))
    };
    let fans = match fans {
        Ok(fans) => fans,
        Err(reason) => {
            return AquaeroPointOptions {
                point_problem: reason.into(),
                ..Default::default()
            };
        }
    };
    let mut choices = Vec::<SharedString>::new();
    let mut ranges = Vec::<SharedString>::new();
    let mut numbers = Vec::new();
    let mut slots = [-1; 16];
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
                (percent(low), percent(high))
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
                    degrees(curve.source, low as i16, fahrenheit),
                    degrees(curve.source, high as i16, fahrenheit),
                )
            }
        };
        let Some(raw) = current.temperature else {
            continue;
        };
        slots[i] = choices.len() as i32;
        let temperature = degrees(curve.source, raw, fahrenheit);
        choices.push(
            trf(
                "Point {0} · {1} · {2}",
                &[&point, &temperature, &percent(current.power)],
            )
            .into(),
        );
        let range = if point == 16 {
            trf(
                "{0} · Enter {1} to {2} for point 16. Its output stays at 100 %.",
                &[&fans, &low, &high],
            )
        } else if point == 1 {
            trf(
                "{0} · Enter {1} to {2} for point 1, no higher than point 2.",
                &[&fans, &low, &high],
            )
        } else {
            trf(
                "{0} · Enter {1} to {2} between points {3} and {4}.",
                &[&fans, &low, &high, &(point - 1), &(point + 1)],
            )
        };
        ranges.push(range.into());
        numbers.push(i32::from(point));
    }
    if choices.is_empty() && !last_needs_update && first_notice.is_empty() {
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
        point_choices: choices.as_slice().into(),
        point_ranges: ranges.as_slice().into(),
        point_numbers: numbers.as_slice().into(),
        point_slots: slots.as_slice().into(),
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

fn assignment_choices(
    snapshot: &Snapshot,
    setup: &mut AquaeroSetup,
    can_share: bool,
    can_move: bool,
    fahrenheit: bool,
) {
    let Some(bank) = snapshot.controllers.as_deref() else {
        setup.assignment_problem =
            tr("No controller settings available. Read the settings again.").into();
        return;
    };
    let mut fans = Vec::<SharedString>::new();
    let mut options = Vec::new();
    let mut problems = Vec::new();
    let mut has_source = false;
    let mut needs_update = false;
    for (index, fan) in snapshot.outputs.iter().enumerate() {
        let output = (index + 1) as u8;
        let mut presets = Vec::<SharedString>::new();
        let mut numbers = Vec::new();
        let mut shared = Vec::new();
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
        match &source {
            Err(reason) if !reason.is_empty() && !problems.contains(reason) => {
                problems.push(reason.clone());
            }
            Ok(_) => has_source = true,
            Err(_) => {}
        }
        for (to, &power) in (1..).zip(&bank.presets).filter(|_| source.is_ok()) {
            let change = AssignmentChange { output, from, to };
            let single = snapshot.check_assignment_change(change).is_ok();
            let label = if single {
                trf("Preset {0} · {1}", &[&to, &percent(power)])
            } else if let Ok(group) = snapshot.shared_assignment(output, to) {
                if !can_share {
                    needs_update = true;
                    continue;
                }
                if group.to_outputs.contains(&true) {
                    trf("Preset {0} · {1} · Join", &[&to, &percent(power)])
                } else {
                    trf("Preset {0} · {1} · Split", &[&to, &percent(power)])
                }
            } else {
                continue;
            };
            presets.push(label.into());
            numbers.push(i32::from(to));
            shared.push(!single);
        }
        if can_move {
            for (to, label) in moves::destinations(snapshot, output, fahrenheit) {
                presets.push(label.into());
                numbers.push(i32::from(to));
                shared.push(false);
            }
        }
        if presets.is_empty() {
            continue;
        }
        fans.push(
            if from == 0 {
                trf("Fan {0} · {1}", &[&output, &moves::name(fan.control)])
            } else {
                let power = percent(bank.presets[usize::from(from - 1)]);
                trf("Fan {0} · Preset {1} · {2}", &[&output, &from, &power])
            }
            .into(),
        );
        options.push(AquaeroDestinations {
            output: i32::from(output),
            presets: presets.as_slice().into(),
            numbers: numbers.as_slice().into(),
            shared: shared.as_slice().into(),
        });
    }
    if fans.is_empty() && needs_update {
        setup.assignment_problem =
            tr("Update the Coldplate service to move a fan into or out of a shared preset.").into();
    } else if fans.is_empty() && !has_source {
        setup.assignment_problem = if problems.is_empty() && can_move {
            tr("No local fan can move to another preset, PID controller or curve.")
        } else if problems.is_empty() {
            tr("No local fan uses a preset.")
        } else {
            problems.join(" ")
        }
        .into();
    }
    setup.assignment_fans = fans.as_slice().into();
    setup.assignment_options = options.as_slice().into();
    if let Some(change) = moves::undo(snapshot).filter(|_| can_move) {
        setup.undo_assignment = i32::from(change.output);
        setup.undo_controller = true;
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
            let outputs = assigned_outputs(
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
            AquaeroCurve {
                celsius: !uses_fahrenheit(curve.source, true),
                source: source_name(curve.source).into(),
                start: temperature(curve.source, curve.start).into(),
                outputs: outputs.into(),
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
    let first = curves
        .iter()
        .position(|c| c.output_points.undo_point > 0 || c.temperature_points.undo_point > 0)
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
    let mut target_choices = ControllerChoices::default();
    let targets = bank
        .targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let outputs = assigned_outputs(
                snapshot,
                |c| matches!(c, Control::Pid {number, ..} if usize::from(number) == i + 1),
            );
            let number = (i + 1) as u16;
            let name = trf("PID {0}", &[&number]);
            let source = source_name(t.source);
            let value = temperature(t.source, t.target);
            if read_only || !app.get_can_edit_aquaero_target() {
                return row(name, [source, value, outputs]);
            }
            let shared = shared_target(snapshot, number);
            let choice = if shared {
                snapshot.shared_target_outputs(number).and_then(|_| {
                    if !app.get_can_edit_aquaero_shared_target() {
                        return Err(tr(
                            "Update the Coldplate service to change a shared aquaero PID target.",
                        ));
                    }
                    Ok(trf("PID {0} · {1} · {2}", &[&number, &outputs, &value]))
                })
            } else {
                snapshot
                    .target_output(number)
                    .map(|output| trf("PID {0} · Fan {1} · {2}", &[&number, &output, &value]))
            };
            let state = target_choices.add(number, shared, choice);
            row(name, [source, value, outputs, state])
        })
        .collect::<Vec<_>>();
    let two_point = bank
        .two_point
        .iter()
        .enumerate()
        .map(|(i, &source)| {
            let outputs = assigned_outputs(
                snapshot,
                |c| matches!(c, Control::TwoPoint {number, ..} if usize::from(number) == i + 1),
            );
            row(
                trf("Two-point {0}", &[&(i + 1)]),
                [source_name(source), outputs],
            )
        })
        .collect::<Vec<_>>();
    let mut preset_choices = ControllerChoices::default();
    let presets = bank
        .presets
        .iter()
        .enumerate()
        .map(|(i, &power)| {
            let outputs = assigned_outputs(
                snapshot,
                |c| matches!(c, Control::Preset {number, ..} if usize::from(number) == i + 1),
            );
            let number = (i + 1) as u16;
            let name = trf("Preset {0}", &[&number]);
            let value = percent(power);
            if read_only || !app.get_can_edit_aquaero_preset() {
                return row(name, [value, outputs]);
            }
            let shared = shared_preset(snapshot, number);
            let choice = if shared {
                snapshot.shared_preset_outputs(number).and_then(|_| {
                    if !app.get_can_edit_aquaero_shared_preset() {
                        return Err(tr(
                            "Update the Coldplate service to change a shared aquaero preset.",
                        ));
                    }
                    Ok(trf("Preset {0} · {1} · {2}", &[&number, &outputs, &value]))
                })
            } else {
                snapshot
                    .preset_output(number)
                    .map(|output| trf("Preset {0} · Fan {1} · {2}", &[&number, &output, &value]))
            };
            let state = preset_choices.add(number, shared, choice);
            row(name, [value, outputs, state])
        })
        .collect::<Vec<_>>();
    let software = bank
        .software
        .iter()
        .enumerate()
        .map(|(i, sensor)| {
            row(
                trf("Software sensor {0}", &[&(i + 1)]),
                [
                    software_state_name(sensor.state),
                    sensor.fallback.map_or_else(|| "—".to_owned(), celsius),
                    trf("{0} s", &[&sensor.timeout]),
                ],
            )
        })
        .collect::<Vec<_>>();
    let software_users = bank
        .software_users
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, users)| {
            let names: Vec<_> = users
                .virtual_sensors
                .iter()
                .map(|n| trf("Virtual sensor {0}", &[n]))
                .chain(
                    users
                        .controllers
                        .iter()
                        .map(|&c| control_info(c, fahrenheit).0),
                )
                .collect();
            let read_by = if names.is_empty() {
                "—".to_owned()
            } else {
                names.join(", ")
            };
            row(
                trf("Software sensor {0}", &[&(i + 1)]),
                [read_by, slot_names(&users.slots)],
            )
        })
        .collect::<Vec<_>>();
    let aquabus = bank
        .aquabus
        .iter()
        .flatten()
        .enumerate()
        .map(|(i, &control)| {
            let (name, source, setting) = control_info(control, fahrenheit);
            let value = if control == Control::None {
                "—".to_owned()
            } else {
                setting
            };
            row(trf("Fan {0}", &[&(i + 5)]), [name, source, value])
        })
        .collect::<Vec<_>>();
    AquaeroSetup {
        aquabus: aquabus.as_slice().into(),
        first_curve: first as i32,
        curves: curves.as_slice().into(),
        targets: targets.as_slice().into(),
        two_point: two_point.as_slice().into(),
        target_celsius: target_choices
            .numbers
            .iter()
            .map(|&n| !uses_fahrenheit(bank.targets[n as usize - 1].source, true))
            .collect::<Vec<_>>()
            .as_slice()
            .into(),
        target_choices: target_choices.labels.as_slice().into(),
        target_numbers: target_choices.numbers.as_slice().into(),
        shared_targets: target_choices.shared.as_slice().into(),
        preset_choices: preset_choices.labels.as_slice().into(),
        preset_numbers: preset_choices.numbers.as_slice().into(),
        shared_presets: preset_choices.shared.as_slice().into(),
        presets: presets.as_slice().into(),
        software: software.as_slice().into(),
        software_users: software_users.as_slice().into(),
        software_unclear: bank
            .software_users
            .iter()
            .flatten()
            .any(|users| users.unclear),
        ..Default::default()
    }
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
}

impl Edit {
    fn live_source(self) -> Option<u16> {
        match self {
            Self::SharedTarget { source, .. } | Self::SharedPoint { source, .. } => Some(source),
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
                snapshot.outputs[usize::from(edit.change.output - 1)].control == after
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
                snapshot.shared_preset_outputs(change.preset) == Ok(change.outputs)
                    && snapshot.controllers.as_ref().is_some_and(|bank| {
                        bank.presets[usize::from(change.preset) - 1] == change.hundredths
                    })
            }
        }
    }

    fn failure(self, problem: String) -> String {
        let outputs = match self {
            Self::SharedAssignment { edit, .. } => edit.change.outputs(),
            Self::SharedPreset(edit) => edit.change.outputs,
            Self::SharedTarget { edit, .. } => edit.change.outputs,
            Self::SharedPoint { edit, .. } => edit.change.outputs,
            _ => return problem,
        };
        trf(
            "Check {0} now. {1}",
            &[&shared_fan_names(outputs), &problem],
        )
    }

    fn result(self, snapshot: &Snapshot, fahrenheit: bool) -> String {
        let result = match self {
            Self::Mode(ModeEdit { change, .. }) => trf(
                "Fan {0} now reads back as {1}. Check the fan speed in Live Readings.",
                &[&change.output, &target(change)],
            ),
            Self::Assignment { edit, to_power, .. } => trf(
                "Fan {0} now reads back on preset {1} at {2}. Check the fan speed in Live Readings. The settings may change after a restart.",
                &[&edit.change.output, &edit.change.to, &percent(to_power)],
            ),
            Self::SharedAssignment { edit, to_power, .. } => trf(
                "Fan {0} now reads back on preset {1} at {2}. Check {3} in Live Readings. The settings may change after a restart.",
                &[
                    &edit.change.output,
                    &edit.change.to,
                    &percent(to_power),
                    &shared_fan_names(edit.change.outputs()),
                ],
            ),
            // i18n: {0} is the fan's number, {1} its new controller such as PID 2 · Software sensor 2 · Target 35 °C
            Self::Controller { edit, after } => trf(
                "Fan {0} now reads back on {1}. Check the fan speed in Live Readings. The settings may change after a restart.",
                &[&edit.change.output, &moves::label(after, fahrenheit)],
            ),
            Self::Point(field, PointEdit { change, .. }) => trf(
                "Curve {0}, point {1} reads back as {2}. Check fan {3} in Live Readings. The settings may change after a restart.",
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
                trf(
                    "Curve {0}, point {1} reads back as {2}. Check {3} in Live Readings. The settings may change after a restart.",
                    &[
                        &change.curve,
                        &change.point,
                        &match field {
                            PointField::Output => percent(change.hundredths),
                            PointField::Temperature => {
                                degrees(source, change.hundredths as i16, fahrenheit)
                            }
                        },
                        &shared_fan_names(change.outputs),
                    ],
                )
            }
            Self::Target(TargetEdit { change, .. }) => trf(
                "PID {0} reads back as {1}. Check fan {2} in Live Readings. The settings may change after a restart.",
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
                    "PID {0} reads back as {1}. Check {2} in Live Readings. The settings may change after a restart.",
                    &[
                        &change.pid,
                        &degrees(source, change.hundredths, fahrenheit),
                        &shared_fan_names(change.outputs),
                    ],
                )
            }
            Self::Preset(PresetEdit { change, .. }) => trf(
                "Preset {0} reads back as {1}. Check fan {2} in Live Readings. The settings may change after a restart.",
                &[&change.preset, &percent(change.hundredths), &change.output],
            ),
            Self::SharedPreset(SharedPresetEdit { change, .. }) => {
                let fans = shared_fan_names(change.outputs);
                trf(
                    "Preset {0} reads back as {1}. Check {2} in Live Readings. The settings may change after a restart.",
                    &[&change.preset, &percent(change.hundredths), &fans],
                )
            }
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

fn check_point(snapshot: &Snapshot, field: PointField, change: PointChange) -> Result<(), String> {
    match field {
        PointField::Output => snapshot.check_point_change(change),
        PointField::Temperature => snapshot.check_point_temperature_change(change),
    }
}

fn undo_point(
    snapshot: &Snapshot,
    curve: u16,
    field: PointField,
    app: &App,
) -> Option<PointChange> {
    snapshot
        .previous_for(field)
        .filter(|c| point_supported(app, field, c.point))
        .filter(|c| c.curve == curve && check_point(snapshot, field, *c).is_ok())
}

fn undo_shared_point(
    snapshot: &Snapshot,
    curve: u16,
    field: PointField,
    app: &App,
) -> Option<SharedPointChange> {
    snapshot
        .shared_previous_for(field)
        .filter(|c| point_supported(app, field, c.point))
        .filter(|c| c.curve == curve && snapshot.check_shared_point_change(field, *c).is_ok())
}

fn undo_target(snapshot: &Snapshot) -> Option<TargetChange> {
    snapshot
        .previous_target
        .filter(|change| snapshot.check_target_change(*change).is_ok())
}

fn undo_shared_target(snapshot: &Snapshot) -> Option<SharedTargetChange> {
    snapshot
        .previous_shared_target
        .filter(|change| snapshot.check_shared_target_change(*change).is_ok())
}

fn target_fahrenheit(snapshot: &Snapshot, pid: u16, fahrenheit: bool) -> bool {
    snapshot
        .controllers
        .as_ref()
        .and_then(|bank| bank.targets.get(usize::from(pid).checked_sub(1)?))
        .is_some_and(|t| uses_fahrenheit(t.source, fahrenheit))
}

fn shared_target_change(
    snapshot: &Snapshot,
    pid: u16,
    value: &str,
    fahrenheit: bool,
) -> Result<SharedTargetChange, String> {
    let change = SharedTargetChange {
        outputs: snapshot.shared_target_outputs(pid)?,
        pid,
        hundredths: parse_target(value, target_fahrenheit(snapshot, pid, fahrenheit))?,
    };
    snapshot.check_shared_target_change(change)?;
    Ok(change)
}

fn target_change(
    snapshot: &Snapshot,
    pid: u16,
    value: &str,
    fahrenheit: bool,
) -> Result<TargetChange, String> {
    let change = TargetChange {
        output: snapshot.target_output(pid)?,
        pid,
        hundredths: parse_target(value, target_fahrenheit(snapshot, pid, fahrenheit))?,
    };
    snapshot.check_target_change(change)?;
    Ok(change)
}

fn undo_preset(snapshot: &Snapshot) -> Option<PresetChange> {
    snapshot
        .previous_preset
        .filter(|change| snapshot.check_preset_change(*change).is_ok())
}

fn undo_shared_preset(snapshot: &Snapshot) -> Option<SharedPresetChange> {
    snapshot
        .previous_shared_preset
        .filter(|change| snapshot.check_shared_preset_change(*change).is_ok())
}

fn shared_preset_change(
    snapshot: &Snapshot,
    preset: u16,
    value: &str,
) -> Result<SharedPresetChange, String> {
    let change = SharedPresetChange {
        outputs: snapshot.shared_preset_outputs(preset)?,
        preset,
        hundredths: parse_preset(value)?,
    };
    snapshot.check_shared_preset_change(change)?;
    Ok(change)
}

fn preset_change(snapshot: &Snapshot, preset: u16, value: &str) -> Result<PresetChange, String> {
    let change = PresetChange {
        output: snapshot.preset_output(preset)?,
        preset,
        hundredths: parse_preset(value)?,
    };
    snapshot.check_preset_change(change)?;
    Ok(change)
}

impl Controller {
    pub(super) fn disconnect_aquaero(&mut self) {
        self.aquaero.devices_current = false;
        if let Some((_, edit)) = self.aquaero.writing.take() {
            let message = if matches!(edit, Edit::SharedPoint { .. }) {
                edit.failure(tr(
                    "The service disconnected during a shared curve change. Read the settings again.",
                ))
            } else if matches!(edit, Edit::SharedTarget { .. }) {
                edit.failure(tr(
                    "The service disconnected during a shared PID target change. Read the settings again.",
                ))
            } else if matches!(edit, Edit::SharedAssignment { .. }) {
                edit.failure(tr(
                    "The service disconnected during a shared fan assignment. Read the settings again.",
                ))
            } else if matches!(edit, Edit::SharedPreset(_)) {
                edit.failure(tr(
                    "The service disconnected during a shared preset change. Read the settings again.",
                ))
            } else {
                tr(
                    "The service disconnected during an aquaero change. Check the fan and read the settings again.",
                )
            };
            self.problem(&message);
        }
        self.clear_aquaero();
    }

    pub(super) fn clear_aquaero(&mut self) {
        self.aquaero.snapshot = None;
        self.aquaero.review = None;
        self.aquaero.confirmed = None;
        if self.aquaero.selected.take().is_some()
            && let Some(window) = self.window.upgrade()
        {
            window
                .global::<App>()
                .set_aquaero_setup(AquaeroSetup::default());
        }
    }

    pub(super) fn follow_aquaero(&mut self, app: &App, selected: Option<&OtherDevice>) {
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
                        DeviceView::Fans | DeviceView::Controllers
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
    }

    fn live_aquaero_input(&self, source: u16) -> Option<String> {
        let serial = &self.aquaero.selected.as_ref()?.serial;
        let device = coldplate_engine::readings::Source::aquaero_usb(serial, "aquaero");
        let slot = match TemperatureSource::from_raw(source)? {
            TemperatureSource::Software(n) => format!("soft{n}"),
            TemperatureSource::Input(n) | TemperatureSource::Expansion(n) => format!("temp{n}"),
            TemperatureSource::Virtual(_) => return None,
        };
        let value = self.reading_raw(&format!("host/{}{slot}", device.prefix))?;
        let raw = i16::try_from((value * 100.0).round() as i64).ok()?;
        if raw == i16::MAX {
            return None;
        }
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
        self.aquaero.review = self.aquaero.snapshot.as_ref().and_then(|(s, _)| {
            Some(Edit::Mode(ModeEdit {
                review: self.aquaero.query,
                change: s.other_mode(u8::try_from(output).ok()?).ok()?,
                fan_only: false,
            }))
        });
        self.show_aquaero();
    }

    pub(super) fn review_aquaero_assignment(&mut self, output: i32, preset: i32, shared: bool) {
        let (Some(window), Some((snapshot, _)), Ok(output), Ok(to)) = (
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
        let (Some(window), Some((snapshot, _)), Ok(curve), Ok(point)) = (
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
                snapshot.shared_curve_outputs(curve).and_then(|outputs| {
                    let change = SharedPointChange {
                        outputs,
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
        let (Some(window), Some((snapshot, _)), Ok(number)) = (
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
            3 if app.get_can_edit_aquaero_shared_preset() && shared_preset(snapshot, number) => {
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

    pub(super) fn apply_aquaero(&mut self, fan_only: bool) {
        let (Some(window), Some(mut edit), Some((snapshot, _))) = (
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
                edit.review == self.aquaero.query
                    && snapshot.check_shared_point(*field, *edit).is_ok()
                    && self.live_aquaero_input(*source).is_some()
            }
            Edit::Target(target) => {
                target.fan_only = fan_only;
                target.review == self.aquaero.query && snapshot.check_target(*target).is_ok()
            }
            Edit::SharedTarget { edit, source } => {
                edit.fans_only = fan_only;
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
                preset.review == self.aquaero.query && snapshot.check_shared_preset(*preset).is_ok()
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
            None => Request::ReadAquaeroSettings { serial, query },
        };
        self.send(request, Awaiting::AquaeroSettings(query));
    }

    pub(super) fn aquaero_failure(&mut self, query: u32, problem: String) {
        if query != self.aquaero.query {
            return;
        }
        let mut problem = problem;
        if let Some((unit, edit)) = self.aquaero.writing.take() {
            problem = edit.failure(problem);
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
                let time = chrono::Local::now().format("%H:%M:%S").to_string();
                self.aquaero.snapshot = Some((snapshot, time));
                self.show_aquaero();
            }
            Ok(_) => {
                self.aquaero_failure(query, tr("The aquaero changed. Read the settings again."))
            }
            Err(message) => self.aquaero_failure(query, message),
        }
    }

    pub(super) fn show_aquaero(&self) {
        let (Some(window), Some(unit), Some((snapshot, time))) = (
            self.window.upgrade(),
            &self.aquaero.selected,
            &self.aquaero.snapshot,
        ) else {
            return;
        };
        let outputs: Vec<_> = snapshot
            .outputs
            .iter()
            .enumerate()
            .map(|(i, o)| output_row(i + 1, *o))
            .collect();
        let fahrenheit = self.play.ui.temperature == super::settings::TemperatureUnit::Fahrenheit;
        let mut choices = Vec::<SharedString>::new();
        let mut problems = Vec::<SharedString>::new();
        for (i, output) in snapshot.outputs.iter().enumerate() {
            let number = (i + 1) as u8;
            let mode = mode_name(output.mode);
            let (label, reason) = match snapshot.other_mode(number) {
                Ok(change) => (
                    trf("Fan {0} · {1} → {2}", &[&number, &mode, &target(change)]),
                    String::new(),
                ),
                Err(reason) => (trf("Fan {0} · {1}", &[&number, &mode]), reason),
            };
            choices.push(label.into());
            problems.push(reason.into());
        }
        let undo = snapshot
            .previous
            .filter(|change| snapshot.other_mode(change.output).as_ref() == Ok(change));
        let mut review_fans = Vec::new();
        let mut review_groups = Vec::new();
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
                "{0} at last read · {1}",
                &[&source_name(source), &degrees(source, input, fahrenheit)],
            );
            Some(text)
        };
        let note = |source: u16| {
            snapshot
                .source_note(source, |v| degrees(source, v, fahrenheit))
                .unwrap_or_default()
        };
        let mut review_note = String::new();
        let mut review_move_details = Vec::new();
        let (review_output, review_preset, review_title) = match self.aquaero.review {
            Some(Edit::Mode(ModeEdit { change, .. })) => {
                let i = usize::from(change.output) - 1;
                let (control, _, _) = control_info(snapshot.outputs[i].control, fahrenheit);
                (change.output, 0, format!("{} · {control}", choices[i]))
            }
            Some(Edit::Assignment {
                edit,
                from_power,
                to_power,
            }) => {
                let change = edit.change;
                let fan = snapshot.outputs[usize::from(change.output - 1)];
                let title = trf(
                    "Fan {0} · {1}    Preset {2} ({3}) → Preset {4} ({5})",
                    &[
                        &change.output,
                        &mode_name(fan.mode),
                        &change.from,
                        &percent(from_power),
                        &change.to,
                        &percent(to_power),
                    ],
                );
                (change.output, 0, title)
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
                    trf("Preset {0}", &[&change.from]),
                    [
                        percent(from_power),
                        members(change.from_outputs),
                        members(after.to_outputs),
                    ],
                ));
                review_groups.push(row(
                    trf("Preset {0}", &[&change.to]),
                    [
                        percent(to_power),
                        members(change.to_outputs),
                        members(after.from_outputs),
                    ],
                ));
                review_fans.extend(shared_fans(change.outputs()));
                let title = trf(
                    "Move fan {0} from preset {1} to preset {2}",
                    &[&change.output, &change.from, &change.to],
                );
                (change.output, 0, title)
            }
            Some(Edit::Controller { edit, .. }) => {
                let Some(review) = moves::review(snapshot, edit.change, fahrenheit) else {
                    return;
                };
                review_groups = review.groups;
                review_move_details = review.details;
                review_note = review.note;
                (edit.change.output, 0, review.title)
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
                let (Some(temp), Some(input)) = (point.temperature, reading(curve.source)) else {
                    return;
                };
                review_source = input;
                review_note = note(curve.source);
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
                        "Point {0} · {1}",
                        &[&neighbour, &format_point(neighbour - 1)],
                    )
                } else {
                    trf(
                        "Point {0} · {1}    Point {2} · {3}",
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
                        let mut proposed = degrees(curve.source, value, fahrenheit);
                        if fahrenheit {
                            proposed = format!("{proposed} ({})", celsius(value));
                        }
                        (percent(point.power), proposed)
                    }
                };
                let title = if output == 0 {
                    trf(
                        "Shared Curve {0}, point {1} at {2} · {3} → {4}",
                        &[&number, &position, &fixed, &format_point(index), &proposed],
                    )
                } else {
                    let fan = snapshot.outputs[usize::from(output - 1)];
                    trf(
                        "Curve {0}, point {1} at {2} · {3} → {4} · Fan {5} · {6}",
                        &[
                            &number,
                            &position,
                            &fixed,
                            &format_point(index),
                            &proposed,
                            &output,
                            &mode_name(fan.mode),
                        ],
                    )
                };
                (output, 0, title)
            }
            Some(Edit::Target(TargetEdit { change, .. })) => {
                let fan = snapshot.outputs[usize::from(change.output - 1)];
                let Control::Pid { source, .. } = fan.control else {
                    return;
                };
                let Some(input) = reading(source) else {
                    return;
                };
                review_source = input;
                review_note = note(source);
                let (_, _, before) = control_info(fan.control, fahrenheit);
                let mut after = degrees(source, change.hundredths, fahrenheit);
                if fahrenheit {
                    after = format!("{after} ({})", celsius(change.hundredths));
                }
                let title = trf(
                    "PID {0} · {1} → {2} · Fan {3} · {4}",
                    &[
                        &change.pid,
                        &before,
                        &after,
                        &change.output,
                        &mode_name(fan.mode),
                    ],
                );
                (change.output, 0, title)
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
                let mut after = degrees(source, change.hundredths, fahrenheit);
                if fahrenheit {
                    after = format!("{after} ({})", celsius(change.hundredths));
                }
                let title = trf(
                    "Shared PID {0} Target · {1} → {2}",
                    &[&change.pid, &degrees(source, before, fahrenheit), &after],
                );
                (0, 0, title)
            }
            Some(Edit::Preset(PresetEdit { change, .. })) => {
                let fan = snapshot.outputs[usize::from(change.output) - 1];
                let (_, _, before) = control_info(fan.control, fahrenheit);
                let title = trf(
                    "Preset {0} · {1} → {2} · Fan {3} · {4}",
                    &[
                        &change.preset,
                        &before,
                        &percent(change.hundredths),
                        &change.output,
                        &mode_name(fan.mode),
                    ],
                );
                (change.output, change.preset, title)
            }
            Some(Edit::SharedPreset(SharedPresetEdit { change, .. })) => {
                let Some(bank) = snapshot.controllers.as_deref() else {
                    return;
                };
                review_fans.extend(shared_fans(change.outputs));
                let before = bank.presets[usize::from(change.preset) - 1];
                let title = trf(
                    "Shared Preset {0} · {1} → {2}",
                    &[
                        &change.preset,
                        &percent(before),
                        &percent(change.hundredths),
                    ],
                );
                (0, change.preset, title)
            }
            None => (0, 0, String::new()),
        };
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
        let mut setup = stored_controllers(snapshot, unit.read_only, fahrenheit, &app, extended);
        if !unit.read_only && app.get_can_edit_aquaero_assignment() {
            assignment_choices(
                snapshot,
                &mut setup,
                app.get_can_edit_aquaero_shared_assignment(),
                app.get_can_edit_aquaero_controller(),
                fahrenheit,
            );
        }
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
            mode_choices: choices.as_slice().into(),
            mode_problems: problems.as_slice().into(),
            undo_output: undo.map_or(0, |c| i32::from(c.output)),
            undo_preset: undo_number.map_or(0, i32::from),
            undo_target: undo_pid.map_or(0, i32::from),
            review_source: review_source.into(),
            review_note: review_note.into(),
            review_neighbours: review_neighbours.into(),
            review_curve,
            review_point,
            review_power,
            review_position,
            review_temperature,
            review_output: i32::from(review_output),
            review_fans: review_fans.as_slice().into(),
            review_preset: i32::from(review_preset),
            review_title: review_title.into(),
            change_result: self
                .aquaero
                .confirmed
                .map(|edit| edit.result(snapshot, fahrenheit))
                .unwrap_or_default()
                .into(),
            read_at: time.as_str().into(),
            firmware_note: coldplate_proto::versions::AQUAERO
                .note(snapshot.status.firmware)
                .unwrap_or_default()
                .into(),
            outputs: outputs.as_slice().into(),
            controllers: controller_rows(snapshot, fahrenheit).as_slice().into(),
            ..setup
        });
    }
}
