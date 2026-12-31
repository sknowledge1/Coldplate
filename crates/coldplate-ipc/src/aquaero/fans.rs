use coldplate_proto::aquaero::{Model, OUTPUT_COUNT, SettingsError};
use serde::{Deserialize, Serialize};

use super::{Control, Snapshot, check_status};
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ModeChange {
    pub output: u8,
    pub pwm: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ModeEdit {
    pub review: u32,
    pub change: ModeChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AssignmentChange {
    pub output: u8,
    pub from: u16,
    pub to: u16,
}

impl AssignmentChange {
    pub fn inverse(self) -> Self {
        Self {
            output: self.output,
            from: self.to,
            to: self.from,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AssignmentEdit {
    pub review: u32,
    pub change: AssignmentChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedAssignmentChange {
    pub output: u8,
    pub from: u16,
    pub to: u16,
    pub from_outputs: [bool; OUTPUT_COUNT],
    pub to_outputs: [bool; OUTPUT_COUNT],
}

impl SharedAssignmentChange {
    pub fn inverse(self) -> Self {
        let mut undo = Self {
            from: self.to,
            to: self.from,
            ..self
        };
        for i in 0..OUTPUT_COUNT {
            if i + 1 != usize::from(self.output) {
                std::mem::swap(&mut undo.from_outputs[i], &mut undo.to_outputs[i]);
            }
        }
        undo
    }

    pub fn outputs(self) -> [bool; OUTPUT_COUNT] {
        std::array::from_fn(|i| self.from_outputs[i] || self.to_outputs[i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedAssignmentEdit {
    pub review: u32,
    pub change: SharedAssignmentChange,
    pub fans_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub mode: Mode,
    pub flags: u8,
    pub min_rpm: u16,
    pub max_rpm: u16,
    pub boost_power: u16,
    pub boost_seconds: u16,
    pub fuse_ma: u16,
    pub min_power: u16,
    pub max_power: u16,
    pub control: Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Power,
    Speed,
    Pwm,
    Unknown(u8),
}

impl Snapshot {
    fn fan_preset_number(&self, output: u8) -> Result<u16, String> {
        let fan = usize::from(output)
            .checked_sub(1)
            .and_then(|index| self.outputs.get(index))
            .ok_or_else(|| tr("Choose an aquaero output from 1 to 4."))?;
        let Control::Preset { number, .. } = fan.control else {
            return Err(tr("Choose a local fan that already uses a preset."));
        };
        Ok(number)
    }

    pub fn assignment_source(&self, output: u8) -> Result<u16, String> {
        let number = self.fan_preset_number(output)?;
        if self.preset_output(number)? != output {
            return Err(SettingsError::PresetAssignment.to_string());
        }
        Ok(number)
    }

    pub fn check_assignment_change(&self, change: AssignmentChange) -> Result<(), String> {
        if self.assignment_source(change.output)? != change.from {
            return Err(SettingsError::PresetAssignment.to_string());
        }
        self.assigned_fans(
            self.preset_control(change.to)?,
            SettingsError::PresetDestination,
            0..=0,
        )?;
        Ok(())
    }

    pub fn check_assignment(&self, edit: AssignmentEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that only this fan uses either preset and the new power is safe for it.",
            ));
        }
        self.check_assignment_change(edit.change)
    }

    pub fn apply_assignment(&mut self, edit: AssignmentEdit) -> Result<AssignmentChange, String> {
        self.check_assignment(edit)?;
        let change = edit.change;
        self.outputs[usize::from(change.output - 1)].control = self.preset_control(change.to)?;
        Ok(change.inverse())
    }

    pub fn shared_assignment(&self, output: u8, to: u16) -> Result<SharedAssignmentChange, String> {
        let from = self.fan_preset_number(output)?;
        if from == to {
            return Err(tr("Choose a different aquaero preset."));
        }
        let conflict = SettingsError::SharedAssignment;
        let change = SharedAssignmentChange {
            output,
            from,
            to,
            from_outputs: self.assigned_fans(
                self.preset_control(from)?,
                conflict,
                1..=OUTPUT_COUNT,
            )?,
            to_outputs: self.assigned_fans(self.preset_control(to)?, conflict, 0..=OUTPUT_COUNT)?,
        };
        if change.outputs().into_iter().filter(|&used| used).count() < 2 {
            return Err(conflict.to_string());
        }
        Ok(change)
    }

    pub fn check_shared_assignment_change(
        &self,
        change: SharedAssignmentChange,
    ) -> Result<(), String> {
        if self.shared_assignment(change.output, change.to)? != change {
            return Err(SettingsError::SharedAssignment.to_string());
        }
        Ok(())
    }

    pub fn check_shared_assignment(&self, edit: SharedAssignmentEdit) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use these presets and both power settings are safe for the move and its undo.",
            ));
        }
        self.check_shared_assignment_change(edit.change)
    }

    pub fn apply_shared_assignment(
        &mut self,
        edit: SharedAssignmentEdit,
    ) -> Result<SharedAssignmentChange, String> {
        self.check_shared_assignment(edit)?;
        let change = edit.change;
        self.outputs[usize::from(change.output - 1)].control = self.preset_control(change.to)?;
        Ok(change.inverse())
    }

    pub fn check_mode(&self, edit: ModeEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr("Confirm that this aquaero output drives only a fan."));
        }
        if self.other_mode(edit.change.output)? != edit.change {
            return Err(tr("This aquaero output already uses that mode."));
        }
        Ok(())
    }

    pub fn other_mode(&self, output: u8) -> Result<ModeChange, String> {
        check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let Some(index) = usize::from(output)
            .checked_sub(1)
            .filter(|&i| i < OUTPUT_COUNT)
        else {
            return Err(tr("Choose an aquaero output from 1 to 4."));
        };
        if self
            .outputs
            .iter()
            .any(|o| matches!(o.mode, Mode::Unknown(_)))
        {
            return Err(tr(
                "Coldplate does not recognise all four aquaero output modes.",
            ));
        }
        if Model::from_hardware(self.status.hardware).is_none_or(|model| !model.can_pwm(index)) {
            return Err(tr("Only output 4 on an aquaero 5 supports PWM."));
        }
        let mode = self.outputs[index].mode;
        if mode == Mode::Speed {
            return Err(tr(
                "Coldplate cannot change an aquaero output in speed mode.",
            ));
        }
        Ok(ModeChange {
            output,
            pwm: mode == Mode::Power,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::curve_report;
    use super::super::{Control, Snapshot};
    use super::*;
    use crate::AquaeroStatus;
    use coldplate_proto::aquaero::{
        Model, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRUCTURE_VERSION, Settings,
    };

    #[test]
    fn reassigning_a_fan_requires_both_presets_and_keeps_their_powers() {
        let mut bytes = curve_report();
        bytes[0x21c..0x21e].copy_from_slice(&0x005Cu16.to_be_bytes());
        for at in [0x55C, 0x55E, 0x59A] {
            bytes[at..at + 2].copy_from_slice(&3000u16.to_be_bytes());
        }
        let status = AquaeroStatus {
            hardware: 5600,
            firmware: 2009,
            structure: STRUCTURE_VERSION,
        };
        let settings = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::read(status, &settings).unwrap();
        let change = AssignmentChange {
            output: 1,
            from: 1,
            to: 32,
        };
        let edit = AssignmentEdit {
            review: 7,
            change,
            fan_only: true,
        };
        assert!(state.apply_assignment(edit).is_err());
        state.writable = true;
        let original = state.clone();
        assert!(
            state
                .apply_assignment(AssignmentEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, from, to) in [
            (0, 1, 32),
            (5, 1, 32),
            (2, 1, 32),
            (1, 2, 32),
            (1, 1, 0),
            (1, 1, 1),
            (1, 1, 33),
        ] {
            let change = AssignmentChange { output, from, to };
            assert!(
                state
                    .apply_assignment(AssignmentEdit { change, ..edit })
                    .is_err()
            );
        }
        assert_eq!(state, original);
        let undo = state.apply_assignment(edit).unwrap();
        let written = settings
            .with_fan_assignment(Model::Aquaero5, 0, 1, 32)
            .unwrap();
        let actual = Snapshot::read(status, &written).unwrap();
        assert_eq!(actual.outputs, state.outputs);
        assert_eq!(actual.controllers, original.controllers);
        assert_eq!(state.controllers, original.controllers);
        assert!(state.apply_assignment(edit).is_err());
        assert_eq!(
            state
                .apply_assignment(AssignmentEdit {
                    change: undo,
                    ..edit
                })
                .unwrap(),
            change
        );
        assert_eq!(state, original);

        for control in [
            Control::Preset {
                number: 1,
                hundredths: 3000,
            },
            Control::Preset {
                number: 32,
                hundredths: 5000,
            },
            Control::Unknown(42),
        ] {
            let mut other = original.clone();
            other.outputs[3].control = control;
            assert!(other.check_assignment(edit).is_err());
            let mut other = original.clone();
            other
                .controllers
                .as_mut()
                .unwrap()
                .aquabus
                .as_mut()
                .unwrap()[7] = control;
            assert!(other.check_assignment(edit).is_err());
        }
        for power in [0, 10001] {
            let mut other = original.clone();
            other.controllers.as_mut().unwrap().presets[31] = power;
            assert!(other.check_assignment(edit).is_err());
        }
        state.controllers.as_mut().unwrap().aquabus = None;
        assert!(state.check_assignment(edit).is_err());
    }

    #[test]
    fn a_shared_assignment_checks_every_fan_and_undo_uses_the_new_groups() {
        let mut bytes = curve_report();
        for (offset, id) in [(0x21C, 0x5C), (0x230, 0x7B), (0x258, 0x5C)] {
            bytes[offset..offset + 2].copy_from_slice(&[0, id]);
            bytes[offset - 10..offset - 8].copy_from_slice(&10_000u16.to_be_bytes());
        }
        bytes[0x55C..0x55E].copy_from_slice(&3000u16.to_be_bytes());
        bytes[0x59A..0x59C].copy_from_slice(&4000u16.to_be_bytes());
        let status = AquaeroStatus {
            hardware: 5600,
            firmware: 2009,
            structure: STRUCTURE_VERSION,
        };
        let settings = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::read(status, &settings).unwrap();
        assert!(state.shared_assignment(4, 32).is_err());
        state.writable = true;
        let original = state.clone();
        let change = state.shared_assignment(4, 32).unwrap();
        assert_eq!(change.from, 1);
        assert_eq!(change.from_outputs, [true, false, false, true]);
        assert_eq!(change.to_outputs, [false, true, false, false]);
        assert_eq!(change.outputs(), [true, true, false, true]);
        let edit = SharedAssignmentEdit {
            review: 7,
            change,
            fans_only: true,
        };
        assert!(
            state
                .apply_shared_assignment(SharedAssignmentEdit {
                    fans_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, to) in [(0, 32), (3, 32), (5, 32), (4, 0), (4, 1), (4, 33)] {
            assert!(state.shared_assignment(output, to).is_err());
        }
        for mask in 0..256 {
            let proposed = SharedAssignmentChange {
                from_outputs: std::array::from_fn(|i| mask & (1 << i) != 0),
                to_outputs: std::array::from_fn(|i| mask & (16 << i) != 0),
                ..change
            };
            assert_eq!(
                state.check_shared_assignment_change(proposed).is_ok(),
                proposed == change
            );
        }
        assert!(
            state
                .check_shared_assignment_change(SharedAssignmentChange { from: 2, ..change })
                .is_err()
        );
        for index in [0, 1, 3] {
            let mut other = state.clone();
            other.outputs[index].mode = Mode::Speed;
            assert!(other.check_shared_assignment(edit).is_err());
            let mut other = state.clone();
            other.outputs[index].min_power = 10_000;
            assert!(other.check_shared_assignment(edit).is_err());
        }
        for index in [0, 31] {
            let mut other = state.clone();
            other.controllers.as_mut().unwrap().presets[index] += 1;
            assert!(other.check_shared_assignment(edit).is_err());
        }
        for control in [
            state.outputs[0].control,
            state.outputs[1].control,
            Control::Unknown(42),
        ] {
            let mut other = state.clone();
            other
                .controllers
                .as_mut()
                .unwrap()
                .aquabus
                .as_mut()
                .unwrap()[7] = control;
            assert!(other.check_shared_assignment(edit).is_err());
        }
        assert_eq!(state, original);
        let undo = state.apply_shared_assignment(edit).unwrap();
        assert_eq!(undo, state.shared_assignment(4, 1).unwrap());
        assert_eq!(undo.from_outputs, [false, true, false, true]);
        assert_eq!(undo.to_outputs, [true, false, false, false]);
        assert_eq!(state.controllers, original.controllers);
        assert!(state.apply_shared_assignment(edit).is_err());
        assert_eq!(
            state.apply_shared_assignment(SharedAssignmentEdit {
                change: undo,
                ..edit
            }),
            Ok(change)
        );
        assert_eq!(state, original);

        state.outputs[1].control = Control::None;
        assert_eq!(
            state.shared_assignment(4, 32).unwrap().to_outputs,
            [false; 4]
        );
        let mut other = state.clone();
        other.outputs[0].control = Control::None;
        assert!(other.shared_assignment(4, 32).is_err());
        state.controllers.as_mut().unwrap().aquabus = None;
        assert!(state.shared_assignment(4, 32).is_err());
    }

    #[test]
    fn a_mode_write_requires_an_eligible_output_and_confirmation_for_a_fan_alone() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        let settings = Settings::from_report(&report).unwrap();
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 5600,
        };
        let mut snapshot = Snapshot::read(status, &settings).unwrap();
        let mut edit = ModeEdit {
            review: 1,
            change: ModeChange {
                output: 4,
                pwm: true,
            },
            fan_only: true,
        };
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.writable = true;
        assert!(snapshot.check_mode(edit).is_ok());
        assert!(
            snapshot
                .check_mode(ModeEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for output in [0, 1, 2, 3, 5, u8::MAX] {
            edit.change.output = output;
            assert!(snapshot.check_mode(edit).is_err());
        }
        edit.change = ModeChange {
            output: 1,
            pwm: false,
        };
        snapshot.outputs[0].mode = Mode::Pwm;
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.status.hardware = 6000;
        assert!(snapshot.check_mode(edit).is_ok());
        snapshot.outputs[1].mode = Mode::Unknown(3);
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.outputs[1].mode = Mode::Power;
        snapshot.outputs[0].mode = Mode::Speed;
        assert!(snapshot.check_mode(edit).is_err());
        edit.change.pwm = true;
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.outputs[0].mode = Mode::Pwm;
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.outputs[0].mode = Mode::Power;
        assert!(snapshot.check_mode(edit).is_ok());
        snapshot.status.firmware = 1;
        assert!(snapshot.check_mode(edit).is_err());
    }
}
