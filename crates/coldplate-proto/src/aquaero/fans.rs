use super::{
    CONTROLLER_END, CONTROLLER_OFFSET, CONTROLLER_PRESET, Controller, FAN_BLOCK_LEN,
    FAN_BLOCK_START, Group, MODE_POWER, MODE_PWM, MODE_SPEED, Model, OUTPUT_COUNT,
    OUTPUT_MODE_OFFSETS, Settings, SettingsError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Dc,
    Pwm,
}

impl OutputMode {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            MODE_POWER | MODE_SPEED => Some(Self::Dc),
            MODE_PWM => Some(Self::Pwm),
            _ => None,
        }
    }

    fn applied_to(self, byte: u8) -> Option<u8> {
        match (self, byte) {
            (Self::Dc, MODE_PWM) => Some(MODE_POWER),
            (Self::Dc, MODE_POWER | MODE_SPEED) => Some(byte),
            (Self::Pwm, MODE_POWER | MODE_PWM) => Some(MODE_PWM),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Dc => "dc",
            Self::Pwm => "pwm",
        }
    }
}

impl Settings {
    pub fn mode_byte(&self, index: usize) -> Option<u8> {
        OUTPUT_MODE_OFFSETS
            .get(index)
            .map(|&offset| self.report[offset])
    }

    pub fn flags(&self, index: usize) -> Option<u8> {
        OUTPUT_MODE_OFFSETS
            .get(index)
            .map(|&offset| self.report[offset - 1])
    }

    pub fn regulates_speed(&self, index: usize) -> Result<bool, SettingsError> {
        self.mode(index)?;
        Ok(self.mode_byte(index) == Some(MODE_SPEED))
    }

    pub fn mode(&self, index: usize) -> Result<OutputMode, SettingsError> {
        let found = self
            .mode_byte(index)
            .ok_or(SettingsError::NoSuchOutput { index })?;
        OutputMode::from_byte(found).ok_or(SettingsError::UnknownMode { index, found })
    }

    pub(super) fn check_modes(&self, model: Model) -> Result<(), SettingsError> {
        for index in 0..OUTPUT_COUNT {
            if self.mode(index)? == OutputMode::Pwm && !model.can_pwm(index) {
                return Err(SettingsError::PresetMode);
            }
        }
        Ok(())
    }

    pub fn with_fan_assignment(
        &self,
        model: Model,
        index: usize,
        from: u16,
        to: u16,
    ) -> Result<Self, SettingsError> {
        let outputs = Group::local(std::array::from_fn(|i| i == index));
        self.fan_preset(model, outputs, from, SettingsError::PresetAssignment)?;
        let after = self.reassign_fan(index, from, to, SettingsError::PresetDestination)?;
        after.fan_preset(model, outputs, to, SettingsError::PresetDestination)?;
        Ok(after)
    }

    pub fn with_shared_fan_assignment(
        &self,
        model: Model,
        index: usize,
        from: u16,
        to: u16,
        from_outputs: [bool; OUTPUT_COUNT],
        mut to_outputs: [bool; OUTPUT_COUNT],
    ) -> Result<Self, SettingsError> {
        let conflict = SettingsError::SharedAssignment;
        if from_outputs.get(index) != Some(&true)
            || to_outputs[index]
            || !(0..OUTPUT_COUNT).any(|i| i != index && (from_outputs[i] || to_outputs[i]))
        {
            return Err(conflict);
        }
        self.fan_preset(model, Group::local(from_outputs), from, conflict)?;
        let after = self.reassign_fan(index, from, to, conflict)?;
        to_outputs[index] = true;
        after.fan_preset(model, Group::local(to_outputs), to, conflict)?;
        Ok(after)
    }

    fn reassign_fan(
        &self,
        index: usize,
        from: u16,
        to: u16,
        conflict: SettingsError,
    ) -> Result<Self, SettingsError> {
        if index >= OUTPUT_COUNT
            || from == to
            || !(1..=CONTROLLER_END - CONTROLLER_PRESET).contains(&to)
        {
            return Err(conflict);
        }
        let offset = FAN_BLOCK_START + index * FAN_BLOCK_LEN + CONTROLLER_OFFSET;
        let id = CONTROLLER_PRESET + to - 1;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&id.to_be_bytes());
        Ok(after)
    }

    pub fn with_modes(
        &self,
        changes: &[(usize, OutputMode)],
        model: Model,
    ) -> Result<Self, SettingsError> {
        for index in 0..OUTPUT_COUNT {
            self.mode(index)?;
        }
        let mut after = self.clone();
        for &(index, mode) in changes {
            let offset = *OUTPUT_MODE_OFFSETS
                .get(index)
                .ok_or(SettingsError::NoSuchOutput { index })?;
            if mode == OutputMode::Pwm && !model.can_pwm(index) {
                return Err(SettingsError::NoPwm { index, model });
            }
            let found = after.report[offset];
            after.report[offset] = mode.applied_to(found).ok_or(if found == MODE_SPEED {
                SettingsError::SpeedRegulated { index }
            } else {
                SettingsError::UnknownMode { index, found }
            })?;
        }
        Ok(after)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputControl {
    pub min_rpm: u16,
    pub max_rpm: u16,
    pub boost_power: u16,
    pub boost_seconds: u16,
    pub fuse_ma: u16,
    pub min_power: u16,
    pub max_power: u16,
    pub id: u16,
    pub controller: Controller,
}

#[cfg(test)]
mod tests {
    use super::super::tests::{changed, fan_preset_report, report};
    use super::super::{MODE_POWER, MODE_PWM, MODE_SPEED, Model, Settings, SettingsError};
    use super::*;

    #[test]
    fn assigning_a_fan_and_undoing_it_change_only_the_controller_word() {
        for model in [Model::Aquaero5, Model::Aquaero6] {
            for (index, offset) in [0x21C, 0x230, 0x244, 0x258].into_iter().enumerate() {
                let mut bytes = fan_preset_report();
                bytes[0x230..0x232].fill(0xff);
                bytes[0x258..0x25A].fill(0xff);
                bytes[offset - 1] = if model.can_pwm(index) {
                    MODE_PWM
                } else {
                    MODE_POWER
                };
                bytes[offset..offset + 2].copy_from_slice(&[0, 0x5C]);
                if index != 3 {
                    bytes[0x55C..0x55E].copy_from_slice(&[0, 1]);
                    bytes[0x59A..0x59C].copy_from_slice(&[0x27, 0x10]);
                }
                let before = Settings::from_report(&bytes).unwrap();
                let after = before.with_fan_assignment(model, index, 1, 32).unwrap();
                bytes[offset..offset + 2].copy_from_slice(&[0, 0x7B]);
                assert_eq!(after.as_report(), bytes.as_slice());
                assert_eq!(after.with_fan_assignment(model, index, 32, 1), Ok(before));
            }
        }
    }

    #[test]
    fn assigning_a_fan_needs_an_exclusive_source_and_a_free_reversible_destination() {
        let model = Model::Aquaero5;
        let mut bytes = fan_preset_report();
        bytes[0x55E..0x560].copy_from_slice(&4000u16.to_be_bytes());
        let before = Settings::from_report(&bytes).unwrap();
        assert!(before.with_fan_assignment(model, 3, 1, 2).is_ok());
        for (index, from, to) in [
            (4, 1, 2),
            (usize::MAX, 1, 2),
            (3, 0, 2),
            (3, 33, 2),
            (3, 32, 2),
            (3, 1, 0),
            (3, 1, 1),
            (3, 1, 32),
            (3, 1, 33),
            (3, 1, u16::MAX),
        ] {
            assert!(before.with_fan_assignment(model, index, from, to).is_err());
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x258, 0xFFFF),
            (0x258, 0x40),
            (0x258, 0x58),
            (0x21C, 0x5C),
            (0x2F8, 0x5C),
            (0x2F8, 0x5D),
            (0x2F8, 0x7F),
            (0x24C, 10_000),
            (0x24E, 10_001),
            (0x55C, 0),
            (0x55C, 10_001),
            (0x55E, 0),
            (0x55E, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_assignment(model, 3, 1, 2).is_err());
        }
        for (offset, mode, index, from) in [
            (0x257, MODE_SPEED, 3, 1),
            (0x243, 3, 3, 1),
            (0x22F, MODE_PWM, 1, 32),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_assignment(model, index, from, 2).is_err());
        }
    }

    #[test]
    fn a_shared_assignment_requires_both_exact_groups_and_changes_only_the_moving_fan() {
        let mut bytes = fan_preset_report();
        bytes[0x244..0x246].copy_from_slice(&[0, 0x5C]);
        bytes[0x55C..0x55E].copy_from_slice(&1u16.to_be_bytes());
        bytes[0x59A..0x59C].copy_from_slice(&10_000u16.to_be_bytes());
        let before = Settings::from_report(&bytes).unwrap();
        let from = [false, false, true, true];
        let to = [false, true, false, false];
        let model = Model::Aquaero5;
        assert!(before.with_fan_assignment(model, 3, 1, 32).is_err());
        for i in 0..4 {
            let mut wrong = from;
            wrong[i] = !wrong[i];
            assert!(
                before
                    .with_shared_fan_assignment(model, 3, 1, 32, wrong, to)
                    .is_err(),
                "source {i}"
            );
            let mut wrong = to;
            wrong[i] = !wrong[i];
            assert!(
                before
                    .with_shared_fan_assignment(model, 3, 1, 32, from, wrong)
                    .is_err(),
                "destination {i}"
            );
        }
        for (index, source, destination) in [
            (usize::MAX, 1, 32),
            (1, 1, 32),
            (3, 0, 32),
            (3, 32, 1),
            (3, 1, 0),
            (3, 1, 1),
            (3, 1, u16::MAX),
        ] {
            assert!(
                before
                    .with_shared_fan_assignment(model, index, source, destination, from, to)
                    .is_err()
            );
        }
        let after = before
            .with_shared_fan_assignment(model, 3, 1, 32, from, to)
            .unwrap();
        assert_eq!(changed(&before, &after), [(0x259, 0x7B)]);
        assert_eq!(
            after.with_shared_fan_assignment(
                model,
                3,
                32,
                1,
                [false, true, false, true],
                [false, false, true, false]
            ),
            Ok(before)
        );
        for (offset, word) in [
            (0x001, 1013u16),
            (0x2F8, 0x5C),
            (0x2F8, 0x7B),
            (0x2F8, 0x7F),
            (0x224, 10_000),
            (0x23A, 10_001),
            (0x22E, 1),
            (0x242, 2),
            (0x55C, 0),
            (0x55C, 10_001),
            (0x59A, 0),
            (0x59A, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_fan_assignment(model, 3, 1, 32, from, to)
                    .is_err()
            );
        }
        bytes[0x230..0x232].fill(0xff);
        bytes[0x244..0x246].fill(0xff);
        let single = Settings::from_report(&bytes).unwrap();
        assert!(single.with_fan_assignment(model, 3, 1, 32).is_ok());
        assert!(
            single
                .with_shared_fan_assignment(
                    model,
                    3,
                    1,
                    32,
                    [false, false, false, true],
                    [false; 4]
                )
                .is_err()
        );
    }

    #[test]
    fn mode_changes_require_known_modes_and_preserve_speed_regulation() {
        let expected = [
            (MODE_POWER, OutputMode::Dc, Ok(0x00)),
            (MODE_POWER, OutputMode::Pwm, Ok(0x02)),
            (MODE_SPEED, OutputMode::Dc, Ok(0x01)),
            (
                MODE_SPEED,
                OutputMode::Pwm,
                Err(SettingsError::SpeedRegulated { index: 2 }),
            ),
            (MODE_PWM, OutputMode::Dc, Ok(0x00)),
            (MODE_PWM, OutputMode::Pwm, Ok(0x02)),
        ];
        for (start, mode, written) in expected {
            let mut report = report();
            report[579] = start;
            let before = Settings::from_report(&report).unwrap();
            let after = before.with_modes(&[(2, mode)], Model::Aquaero6);
            assert_eq!(
                after.as_ref().map(|after| after.as_report()[579]),
                written.as_ref().copied(),
                "{start:#04x} to {mode:?}"
            );
            if let Ok(after) = after {
                assert!(changed(&before, &after).iter().all(|&(at, _)| at == 579));
            }
        }
        let mut report = report();
        report[599] = 0x03;
        let settings = Settings::from_report(&report).unwrap();

        assert_eq!(
            settings.with_modes(&[(0, OutputMode::Dc)], Model::Aquaero6),
            Err(SettingsError::UnknownMode {
                index: 3,
                found: 0x03
            })
        );
    }

    #[test]
    fn an_aquaero_5_takes_pwm_only_on_output4() {
        let before = Settings::from_report(&report()).unwrap();

        let after = before
            .with_modes(
                &[(3, OutputMode::Pwm), (1, OutputMode::Dc)],
                Model::Aquaero5,
            )
            .unwrap();
        assert_eq!(changed(&before, &after), [(559, 0x00), (599, 0x02)]);

        for index in 0..3 {
            assert_eq!(
                before.with_modes(&[(index, OutputMode::Pwm)], Model::Aquaero5),
                Err(SettingsError::NoPwm {
                    index,
                    model: Model::Aquaero5
                })
            );
        }
    }
}
