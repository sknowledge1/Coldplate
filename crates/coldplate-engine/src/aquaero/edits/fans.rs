use coldplate_ipc::aquaero::{
    AssignmentChange, ControllerChange, ModeChange, SharedAssignmentChange,
};
use coldplate_proto::aquaero::{Controller, FAN_COUNT, OUTPUT_COUNT, OutputMode, Settings, Status};

use super::{FanUndo, History};

pub(super) const MODES: History<ModeChange> = History {
    pending: "mode.pending",
    confirmed: "mode.bin",
    reverse: reverse_mode,
};

pub(super) const ASSIGNMENTS: History<AssignmentUndo> = History {
    pending: "assignment.pending",
    confirmed: "assignment.bin",
    reverse: reverse_assignment,
};

pub(super) const CONTROLLERS: History<ControllerChange> = History {
    pending: "controller.pending",
    confirmed: "controller.bin",
    reverse: reverse_controller,
};

fn reverse_assignment(
    before: &Settings,
    current: &Settings,
    status: Status,
) -> Option<AssignmentUndo> {
    let model = status.writable_model().ok()?;
    let old = before.controls()?;
    let now = current.controls()?;
    let index = old
        .outputs
        .iter()
        .zip(&now.outputs)
        .position(|(a, b)| a.controller != b.controller)?;
    let Controller::Preset { number: from, .. } = now.outputs[index].controller else {
        return None;
    };
    let Controller::Preset { number: to, .. } = old.outputs[index].controller else {
        return None;
    };
    let users = |preset| {
        now.outputs.map(
            |fan| matches!(fan.controller, Controller::Preset { number, .. } if number == preset),
        )
    };
    let change = SharedAssignmentChange {
        output: (index + 1) as u8,
        from,
        to,
        from_outputs: users(from),
        to_outputs: users(to),
    };
    let (restored, undo) = if change.outputs().iter().filter(|&&used| used).count() > 1 {
        (
            current
                .with_shared_fan_assignment(
                    model,
                    index,
                    from,
                    to,
                    change.from_outputs,
                    change.to_outputs,
                )
                .ok()?,
            AssignmentUndo::Shared(change),
        )
    } else {
        (
            current.with_fan_assignment(model, index, from, to).ok()?,
            AssignmentUndo::Single(AssignmentChange {
                output: change.output,
                from,
                to,
            }),
        )
    };
    (restored == *before).then_some(undo)
}

fn reverse_controller(
    before: &Settings,
    current: &Settings,
    status: Status,
) -> Option<ControllerChange> {
    let model = status.writable_model().ok()?;
    let index = (0..FAN_COUNT).find(|&i| before.controller_id(i) != current.controller_id(i))?;
    let (from, to) = (current.controller_id(index), before.controller_id(index));
    let restored = current.with_fan_controller(model, index, from, to).ok()?;
    (restored == *before).then_some(ControllerChange {
        output: u8::try_from(index + 1).ok()?,
        from,
        to,
    })
}

fn reverse_mode(before: &Settings, current: &Settings, status: Status) -> Option<ModeChange> {
    let index = (0..OUTPUT_COUNT).find(|&i| before.mode_byte(i) != current.mode_byte(i))?;
    let mode = before.mode(index).ok()?;
    let model = status.writable_model().ok()?;
    if !model.can_pwm(index) || current.with_modes(&[(index, mode)], model).ok()? != *before {
        return None;
    }
    Some(ModeChange {
        output: u8::try_from(index + 1).ok()?,
        pwm: mode == OutputMode::Pwm,
    })
}
type AssignmentUndo = FanUndo<AssignmentChange, SharedAssignmentChange>;

#[cfg(test)]
mod tests {
    use super::super::tests::reports;
    use super::super::{PRESETS, TARGETS, checked, folder, previous};
    use super::*;
    use coldplate_device::aquaero::FanChange;
    use coldplate_ipc::Request;
    use coldplate_ipc::aquaero::{
        AssignmentChange, ControllerChange, ModeChange, SharedAssignmentChange, Snapshot,
    };
    use coldplate_proto::aquaero::{Model, OutputMode, SETTINGS_REPORT_LEN, Settings, Status};
    use std::fs;
    use std::os::unix::fs::MetadataExt as _;

    #[test]
    fn a_restart_offers_only_the_exact_reverse_of_one_supported_mode_change() {
        for (hardware, index) in [(5600, 3), (6000, 1)] {
            let (status, before, after) = reports(hardware, index);
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            let output = (index + 1) as u8;
            let reverse = Some(ModeChange { output, pwm: false });
            MODES.keep(&dir, &before, &after, status).unwrap();
            let original = dir.join("original.bin");
            assert_eq!(fs::read(&original).unwrap(), before.as_report());
            assert_eq!(fs::metadata(&original).unwrap().mode() & 0o777, 0o600);
            assert_eq!(MODES.previous(&dir, &before, status), None);
            assert_eq!(MODES.previous(&dir, &after, status), reverse);
            MODES.keep(&dir, &after, &before, status).unwrap();
            assert_eq!(MODES.previous(&dir, &after, status), reverse);
            assert_eq!(fs::read(&original).unwrap(), before.as_report());
            MODES.confirm(&dir).unwrap();
            assert_eq!(MODES.previous(&dir, &after, status), None);
            assert_eq!(
                MODES.previous(&dir, &before, status),
                Some(ModeChange { output, pwm: true })
            );
            let mut other = before.as_report().to_vec();
            other[SETTINGS_REPORT_LEN - 1] ^= 1;
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(MODES.previous(&dir, &other, status), None);
            let other = folder(root.path(), "second", status);
            assert_eq!(MODES.previous(&other, &before, status), None);
        }
    }

    #[test]
    fn recovery_rejects_incomplete_pairs_other_modes_and_unrelated_bytes() {
        let (status, before, after) = reports(6000, 0);
        let mut pair = [before.as_report(), after.as_report()].concat();
        assert_eq!(MODES.undo(&pair[..3000], &after, status), None);
        assert_eq!(
            MODES.undo(
                &pair,
                &after,
                Status {
                    hardware: 5600,
                    ..status
                }
            ),
            None
        );
        pair[SETTINGS_REPORT_LEN - 1] ^= 1;
        assert_eq!(MODES.undo(&pair, &after, status), None);
        pair[SETTINGS_REPORT_LEN - 1] ^= 1;
        pair[539] = 1;
        assert_eq!(MODES.undo(&pair, &after, status), None);
        let other = before
            .with_modes(&[(1, OutputMode::Pwm)], Model::Aquaero6)
            .unwrap();
        let two = [other.as_report(), after.as_report()].concat();
        assert_eq!(MODES.undo(&two, &after, status), None);
    }

    #[test]
    fn assignment_undo_after_restart_needs_one_changed_controller_and_the_entire_report() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x007bu16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x59a..0x59c].copy_from_slice(&7000u16.to_be_bytes());
            bytes[0x55c..0x55e].copy_from_slice(&4000u16.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_fan_assignment(model, 3, 32, 1).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "demo", status);
            let undo = AssignmentChange {
                output: 4,
                from: 1,
                to: 32,
            };
            ASSIGNMENTS.keep(&dir, &before, &after, status).unwrap();
            assert_eq!(ASSIGNMENTS.previous(&dir, &before, status), None);
            assert_eq!(
                ASSIGNMENTS.previous(&dir, &after, status),
                Some(AssignmentUndo::Single(undo))
            );
            ASSIGNMENTS.confirm(&dir).unwrap();
            assert_eq!(PRESETS.previous(&dir, &after, status), None);
            let changed = after.with_fan_preset(model, 3, 1, 6000).unwrap();
            assert_eq!(ASSIGNMENTS.previous(&dir, &changed, status), None);
            let pair = [before.as_report(), changed.as_report()].concat();
            assert_eq!(ASSIGNMENTS.undo(&pair, &changed, status), None);
            assert_eq!(
                ASSIGNMENTS.previous(&dir, &after, status),
                Some(AssignmentUndo::Single(undo))
            );
            ASSIGNMENTS.keep(&dir, &after, &before, status).unwrap();
            ASSIGNMENTS.confirm(&dir).unwrap();
            assert_eq!(
                ASSIGNMENTS.previous(&dir, &before, status),
                Some(AssignmentUndo::Single(undo.inverse()))
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn assignment_history_tracks_both_groups_and_only_reverses_the_last_move() {
        let (status, blank, _) = reports(6000, 3);
        let model = status.model().unwrap();
        let mut bytes = blank.as_report().to_vec();
        for index in 0..12 {
            let at = 0x21c + index * 20;
            bytes[at..at + 2].fill(0xff);
            if index < 4 {
                bytes[at - 10..at - 8].copy_from_slice(&10000u16.to_be_bytes());
                let id = [0x005cu16, 0x005c, 0x005f, 0x0068][index];
                bytes[at..at + 2].copy_from_slice(&id.to_be_bytes());
            }
        }
        for at in [0x55c, 0x562, 0x574, 0x59a] {
            bytes[at..at + 2].copy_from_slice(&5000u16.to_be_bytes());
        }
        let original = Settings::from_report(&bytes).unwrap();
        let before = original.with_fan_assignment(model, 3, 13, 32).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "shared", status);
        ASSIGNMENTS.keep(&dir, &original, &before, status).unwrap();
        ASSIGNMENTS.confirm(&dir).unwrap();
        let change = SharedAssignmentChange {
            output: 2,
            from: 1,
            to: 4,
            from_outputs: [true, true, false, false],
            to_outputs: [false, false, true, false],
        };
        let after = before
            .with_shared_fan_assignment(model, 1, 1, 4, change.from_outputs, change.to_outputs)
            .unwrap();
        ASSIGNMENTS.keep(&dir, &before, &after, status).unwrap();
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_assignment, None);
        assert_eq!(shown.previous_shared_assignment, Some(change.inverse()));
        assert_eq!(shown.previous_shared_preset, None);
        let pair = [original.as_report(), after.as_report()].concat();
        assert_eq!(ASSIGNMENTS.undo(&pair, &after, status), None);
        ASSIGNMENTS.confirm(&dir).unwrap();
        assert_eq!(ASSIGNMENTS.fan_changes(&dir, &before, status), (None, None));
        assert_eq!(
            ASSIGNMENTS.fan_changes(&dir, &after, status),
            (None, Some(change.inverse()))
        );
        ASSIGNMENTS.keep(&dir, &after, &before, status).unwrap();
        assert_eq!(
            ASSIGNMENTS.fan_changes(&dir, &before, status),
            (None, Some(change))
        );
        assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
    }

    #[test]
    fn a_controller_move_has_an_exact_undo_after_restart_that_no_other_history_claims() {
        for hardware in [5600, 6000] {
            let (status, blank, _) = reports(hardware, 3);
            let mut bytes = blank.as_report().to_vec();
            for index in 0..12 {
                let start = 0x21C + index * 20;
                bytes[start..start + 2].fill(0xff);
            }
            bytes[0x258..0x25a].copy_from_slice(&0x0060u16.to_be_bytes());
            bytes[0x24e..0x250].copy_from_slice(&10000u16.to_be_bytes());
            bytes[0x564..0x566].copy_from_slice(&4000u16.to_be_bytes());
            bytes[0x5ac..0x5b0].copy_from_slice(&[0, 0x11, 0x0d, 0xac]);
            let before = Settings::from_report(&bytes).unwrap();
            let model = status.model().unwrap();
            let after = before.with_fan_controller(model, 3, 0x60, 0x41).unwrap();
            let root = tempfile::tempdir().unwrap();
            let dir = folder(root.path(), "move", status);
            let undo = ControllerChange {
                output: 4,
                from: 0x41,
                to: 0x60,
            };
            CONTROLLERS.keep(&dir, &before, &after, status).unwrap();
            assert_eq!(CONTROLLERS.previous(&dir, &after, status), Some(undo));
            assert_eq!(CONTROLLERS.previous(&dir, &before, status), None);
            let mut pair = fs::read(dir.join("controller.pending")).unwrap();
            assert_eq!(ASSIGNMENTS.undo(&pair, &after, status), None);
            assert_eq!(TARGETS.undo(&pair, &after, status), None);
            for offset in [3, 0x259, 0x5ad, SETTINGS_REPORT_LEN - 1] {
                pair[offset] ^= 1;
                assert_eq!(CONTROLLERS.undo(&pair, &after, status), None);
                pair[offset] ^= 1;
            }
            CONTROLLERS.confirm(&dir).unwrap();
            let mut shown = Snapshot::read(status.into(), &after).unwrap();
            previous(&dir, &after, status, &mut shown);
            assert_eq!(shown.previous_controller, Some(undo));
            assert_eq!(shown.previous_assignment, None);
            let restored = after.with_fan_controller(model, 3, 0x41, 0x60).unwrap();
            assert_eq!(restored, before);
            CONTROLLERS.keep(&dir, &after, &restored, status).unwrap();
            CONTROLLERS.confirm(&dir).unwrap();
            assert_eq!(
                CONTROLLERS.previous(&dir, &restored, status),
                Some(undo.inverse())
            );
            assert_eq!(fs::read(dir.join("original.bin")).unwrap(), bytes);
        }
    }

    #[test]
    fn an_aquabus_fan_can_return_to_its_pid_after_a_restart_and_only_by_undo() {
        let (status, blank, _) = reports(6000, 3);
        let mut bytes = blank.as_report().to_vec();
        for index in 0..12 {
            let start = 0x21C + index * 20;
            bytes[start..start + 2].fill(0xff);
        }
        bytes[0x59c..0x5a0].copy_from_slice(&[0, 0x10, 0x0d, 0xac]);
        bytes[0x6a4..0x6a8].copy_from_slice(&[0, 0x12, 0x0b, 0xb8]);
        for i in 0..16u16 {
            let at = 0x6a8 + 2 * usize::from(i);
            bytes[at..at + 2].copy_from_slice(&(2000 + 400 * i).to_be_bytes());
            bytes[at + 32..at + 34].copy_from_slice(&(600 * i).to_be_bytes());
        }
        for block in [0x25c, 0x270] {
            bytes[block + 6..block + 8].copy_from_slice(&10_000u16.to_be_bytes());
            bytes[block + 0x10..block + 0x12].copy_from_slice(&[0, 0x40]);
        }
        let before = Settings::from_report(&bytes).unwrap();
        let model = status.model().unwrap();
        let after = before.with_fan_controller(model, 4, 0x40, 0x5a).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = folder(root.path(), "slot", status);
        CONTROLLERS.keep(&dir, &before, &after, status).unwrap();
        let mut shown = Snapshot::read(status.into(), &after).unwrap();
        shown.writable = true;
        shown.set_sources([Some(3000); coldplate_proto::aquaero::SOURCE_COUNT]);
        let undo = ControllerChange {
            output: 5,
            from: 0x5a,
            to: 0x40,
        };
        assert!(shown.check_controller_change(undo).is_err());
        previous(&dir, &after, status, &mut shown);
        assert_eq!(shown.previous_controller, Some(undo));
        let request = Request::SetAquaeroController {
            serial: String::new(),
            query: 2,
            edit: coldplate_ipc::aquaero::ControllerEdit {
                review: 1,
                change: undo,
                fan_only: true,
            },
        };
        let Ok(FanChange::Controller { index, from, to }) = checked(&request, &shown) else {
            panic!("the undo of an aquabus fan is allowed");
        };
        let restored = after.with_fan_controller(model, index, from, to);
        assert_eq!(restored.as_ref(), Ok(&before));
    }
}
