use coldplate_ipc::aquaero::{
    Control, ModeEdit, PointEdit, PointField, PresetEdit, SharedPresetEdit, SoftwareEdit,
    TargetEdit, idle,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AQUAERO_CHANGES_SINCE, AQUAERO_CONTROLLER_SINCE, AQUAERO_FAN_MOVE_SINCE};
use coldplate_proto::aquaero::NO_SOURCE;
use slint::{ComponentHandle, SharedString};

use super::{
    Controller, Edit, aquabus, assignment_choices, choose, control_info, degrees, fan_rows,
    mode_name, moves, output_row, percent, preset_name, proposed_degrees, row, shared_fans,
    software, source, source_label, start, stored_controllers, target, undo_preset,
    undo_shared_preset, undo_shared_target, undo_target,
};
use crate::{App, AquaeroSetup};

impl Controller {
    pub(in crate::controller) fn show_aquaero(&self) {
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
        let fahrenheit =
            self.play.ui.temperature == super::super::settings::TemperatureUnit::Fahrenheit;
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
            if source == NO_SOURCE {
                return Some(source_label(source, names));
            }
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
                if app.get_can_remove_aquaero_source() {
                    AQUAERO_CHANGES_SINCE
                } else if app.get_can_move_aquaero_fan() {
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
            review_sourceless: review_source == source_label(NO_SOURCE, names),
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
