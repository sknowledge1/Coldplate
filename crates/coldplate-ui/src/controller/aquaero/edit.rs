use coldplate_ipc::aquaero::{
    AssignmentEdit, Control, ControllerEdit, Mode, ModeEdit, Names, PointEdit, PointField,
    PresetEdit, SharedAssignmentEdit, SharedPointEdit, SharedPresetEdit, SharedTargetEdit,
    Snapshot, SoftwareEdit, SourceEdit, StartEdit, TargetEdit, idle,
};
use coldplate_ipc::i18n::trf;

use super::{
    aquabus, degrees, moves, percent, point_supported, shared_fan_names, software, source, start,
    target,
};
use crate::{App, DeviceView};

#[derive(Clone, Copy)]
pub(super) enum Edit {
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
    pub(super) fn live_source(self) -> Option<u16> {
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

    pub(super) fn available(self, app: &App) -> bool {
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

    pub(super) fn matches(self, snapshot: &Snapshot) -> bool {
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

    pub(super) fn failure(self, problem: String, names: &Names) -> String {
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

    pub(super) fn result(self, snapshot: &Snapshot, fahrenheit: bool, names: &Names) -> String {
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
