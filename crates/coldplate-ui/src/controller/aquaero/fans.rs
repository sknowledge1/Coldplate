use coldplate_ipc::AQUAERO_CONTROLLER_SINCE;
use coldplate_ipc::aquaero::{
    AssignmentChange, AssignmentEdit, Control, ControllerEdit, Mode, ModeChange, ModeEdit, Names,
    Output, SharedAssignmentEdit, Snapshot, control_id,
};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::aquaero::{FLAG_FUSE, FLAG_HOLD_MINIMUM_POWER, FLAG_START_BOOST, movable};
use slint::{ComponentHandle, SharedString};

use super::{
    Controller, Edit, control_info, controller_name, controls, moves, percent, preset_name, row,
    shared_preset, slot_names,
};
use crate::{App, AquaeroDestinations, AquaeroRow, AquaeroSetup, DeviceView};

pub(super) fn mode_name(mode: Mode) -> String {
    match mode {
        Mode::Power => tr("Power (DC)"),
        Mode::Speed => tr("Speed (DC)"),
        Mode::Pwm => "PWM".to_owned(),
        Mode::Unknown(byte) => trf("Unknown ({0})", &[&format!("{byte:#04x}")]),
    }
}

pub(super) fn output_row(name: String, output: Output) -> AquaeroRow {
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

pub(super) fn fan_rows(snapshot: &Snapshot, fahrenheit: bool, names: &Names) -> Vec<AquaeroRow> {
    controls(snapshot)
        .map(|(slot, control)| {
            let others: Vec<u8> = controls(snapshot)
                .filter(|&(n, c)| n != slot && c == control && c != Control::None)
                .map(|(n, _)| n)
                .collect();
            let (_, source, setting) = control_info(control, fahrenheit, names);
            let name = controller_name(snapshot, control, names);
            row(
                names.fan(slot),
                [name, source, setting, slot_names(&others, names)],
            )
        })
        .collect()
}

pub(super) fn assignment_choices(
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
        let mut names = vec![SharedString::from(controller_name(
            snapshot,
            fan.control,
            own,
        ))];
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

pub(super) fn target(change: ModeChange) -> String {
    mode_name(if change.pwm { Mode::Pwm } else { Mode::Power })
}

impl Controller {
    pub(in crate::controller) fn review_aquaero(&mut self, output: i32) {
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

    pub(in crate::controller) fn review_aquaero_assignment(
        &mut self,
        output: i32,
        preset: i32,
        shared: bool,
    ) {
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
}
