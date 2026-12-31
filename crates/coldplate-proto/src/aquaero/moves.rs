use super::{
    CONTROLLER_CURVE, CONTROLLER_END, CONTROLLER_OFFSET, CONTROLLER_PID, CONTROLLER_PRESET,
    CONTROLLER_TWO_POINT, FAN_BLOCK_LEN, FAN_BLOCK_START, FAN_COUNT, Model, OUTPUT_COUNT,
    OutputMode, SETTINGS_STRUCTURE_OFFSET, Settings, SettingsError, TARGET_MAX, TARGET_MIN,
    TemperatureSource,
};

pub fn movable(id: u16) -> bool {
    matches!(id, CONTROLLER_PID..CONTROLLER_TWO_POINT | CONTROLLER_CURVE..CONTROLLER_END)
}

pub fn is_curve(id: u16) -> bool {
    (CONTROLLER_CURVE..CONTROLLER_PRESET).contains(&id)
}

pub fn is_preset(id: u16) -> bool {
    (CONTROLLER_PRESET..CONTROLLER_END).contains(&id)
}

impl Settings {
    pub fn controller_id(&self, slot: usize) -> u16 {
        self.word(FAN_BLOCK_START + slot * FAN_BLOCK_LEN + CONTROLLER_OFFSET)
    }

    pub fn with_fan_controller(
        &self,
        model: Model,
        index: usize,
        from: u16,
        to: u16,
    ) -> Result<Self, SettingsError> {
        let controls = self.controls().ok_or(SettingsError::Structure {
            found: self.word(SETTINGS_STRUCTURE_OFFSET),
        })?;
        if !movable(from) || !movable(to) || from == to || (is_preset(from) && is_preset(to)) {
            return Err(SettingsError::MoveDestination);
        }
        if index >= FAN_COUNT || self.controller_id(index) != from {
            return Err(SettingsError::MoveAssignment);
        }
        let by_curve = is_curve(from) || is_curve(to);
        if index >= OUTPUT_COUNT && !by_curve {
            return Err(SettingsError::MoveSlot);
        }
        for slot in 0..FAN_COUNT {
            let id = self.controller_id(slot);
            if !model.knows_controller(id) {
                return Err(SettingsError::UnknownAssignment);
            }
            if slot >= OUTPUT_COUNT && !by_curve && (id == from || id == to) {
                return Err(SettingsError::MoveAssignment);
            }
        }
        for output in 0..OUTPUT_COUNT {
            if self.mode(output)? == OutputMode::Pwm && !model.can_pwm(output) {
                return Err(SettingsError::PresetMode);
            }
        }
        if let Some(fan) = controls.outputs.get(index) {
            if self.regulates_speed(index)? {
                return Err(SettingsError::PresetMode);
            }
            if fan.min_power >= fan.max_power || fan.max_power > 10_000 {
                return Err(SettingsError::PresetLimits);
            }
        } else if !self.aquabus_fans()[index - OUTPUT_COUNT].usable() {
            return Err(SettingsError::AquabusSlot);
        }
        match to {
            CONTROLLER_PID..CONTROLLER_TWO_POINT => {
                let pid = controls.targets[usize::from(to - CONTROLLER_PID)];
                if !model.takes_source(pid.source) {
                    return Err(SettingsError::TargetSource);
                }
                TemperatureSource::refuse_virtual(pid.source)?;
                if !pid
                    .target
                    .is_some_and(|v| (TARGET_MIN..=TARGET_MAX).contains(&v))
                {
                    return Err(SettingsError::TargetValue);
                }
            }
            CONTROLLER_CURVE..CONTROLLER_PRESET => {
                controls.curves[usize::from(to - CONTROLLER_CURVE)].check_fan_curve(model)?;
            }
            _ => {
                let value = controls.presets[usize::from(to - CONTROLLER_PRESET)];
                if !(1..=10_000).contains(&value) {
                    return Err(SettingsError::PresetValue);
                }
            }
        }
        let offset = FAN_BLOCK_START + index * FAN_BLOCK_LEN + CONTROLLER_OFFSET;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&to.to_be_bytes());
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        CONTROLLER_NONE, Group, OutputMode, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
        STRUCTURE_VERSION, tests::changed,
    };
    use super::*;

    const PRESET_5: u16 = 0x60;
    const PID_2: u16 = 0x41;
    const CURVE_3: u16 = 0x5A;

    fn put(bytes: &mut [u8], offset: usize, word: u16) {
        bytes[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
    }

    fn rig() -> Vec<u8> {
        let mut bytes = vec![0u8; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        put(&mut bytes, 1, STRUCTURE_VERSION);
        bytes[SETTINGS_REPORT_LEN - 1] = 0xB7;
        for slot in 0..FAN_COUNT {
            let block = FAN_BLOCK_START + slot * FAN_BLOCK_LEN;
            put(&mut bytes, block + 6, 10_000);
            put(&mut bytes, block + CONTROLLER_OFFSET, CONTROLLER_NONE);
        }
        put(&mut bytes, 0x244, PRESET_5);
        put(&mut bytes, 0x564, 4000);
        put(&mut bytes, 0x5AC, 0x11);
        put(&mut bytes, 0x5AE, 3500);
        let curve = 0x61C + 2 * 68;
        put(&mut bytes, curve, 0x0A);
        put(&mut bytes, curve + 2, 3000);
        for i in 0..16 {
            put(&mut bytes, curve + 4 + 2 * i, 2000 + 400 * i as u16);
            let power = if i == 15 { 10_000 } else { 600 * i as u16 };
            put(&mut bytes, curve + 36 + 2 * i, power);
        }
        bytes
    }

    fn moved(bytes: &[u8], id: u16) -> Vec<u8> {
        let mut expected = bytes.to_vec();
        put(&mut expected, 0x244, id);
        expected
    }

    #[test]
    fn a_move_refuses_two_point_none_unconfirmed_or_missing_sources_and_bad_curves() {
        let model = Model::Aquaero6;
        let start = Settings::from_report(&rig()).unwrap();
        for (from, to, index, error) in [
            (
                PRESET_5,
                CONTROLLER_TWO_POINT,
                2,
                SettingsError::MoveDestination,
            ),
            (PRESET_5, CONTROLLER_NONE, 2, SettingsError::MoveDestination),
            (PRESET_5, CONTROLLER_END, 2, SettingsError::MoveDestination),
            (PRESET_5, 0x61, 2, SettingsError::MoveDestination),
            (PRESET_5, PRESET_5, 2, SettingsError::MoveDestination),
            (CONTROLLER_NONE, PID_2, 3, SettingsError::MoveDestination),
            (PRESET_5, PID_2, 1, SettingsError::MoveAssignment),
            (0x61, PID_2, 2, SettingsError::MoveAssignment),
            (PRESET_5, PID_2, 4, SettingsError::MoveAssignment),
            (PRESET_5, CURVE_3, FAN_COUNT, SettingsError::MoveAssignment),
            (PRESET_5, 0x40, 2, SettingsError::TargetValue),
            (PRESET_5, 0x58, 2, SettingsError::CurveTemperatures),
            (PRESET_5, 0x42, 2, SettingsError::TargetValue),
        ] {
            assert_eq!(
                start.with_fan_controller(model, index, from, to),
                Err(error),
                "{from:#x} → {to:#x}"
            );
        }
        for (offset, word, to, error) in [
            (0x5AC, 0x0C, PID_2, SettingsError::TargetSource),
            (0x5AC, 0x18, PID_2, SettingsError::VirtualSource),
            (0x5AC, 0x19, PID_2, SettingsError::VirtualSource),
            (0x5AC, 0x1A, PID_2, SettingsError::TargetSource),
            (0x5AC, 0xFFFF, PID_2, SettingsError::TargetSource),
            (0x5AE, 0x7FFF, PID_2, SettingsError::TargetValue),
            (0x5AE, 8001, PID_2, SettingsError::TargetValue),
            (0x6A4, 0xFFFF, CURVE_3, SettingsError::CurveSource),
            (0x6A4, 0x0C, CURVE_3, SettingsError::CurveSource),
            (0x6A4, 0x1A, CURVE_3, SettingsError::CurveSource),
            (0x6A4, 0x1B, CURVE_3, SettingsError::CurveSource),
            (0x6AA, 1500, CURVE_3, SettingsError::CurveTemperatures),
            (0x6CA, 10_001, CURVE_3, SettingsError::CurvePower),
            (0x564, 0, PRESET_5, SettingsError::PresetValue),
        ] {
            let mut bytes = rig();
            put(&mut bytes, offset, word);
            let from = if to == PRESET_5 {
                put(&mut bytes, 0x244, PID_2);
                PID_2
            } else {
                PRESET_5
            };
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_controller(model, 2, from, to),
                Err(error),
                "{offset:#x}"
            );
        }
    }

    #[test]
    fn a_move_refuses_aquabus_followers_unknown_slots_speed_mode_and_bad_limits() {
        for (offset, word, mode, model, error) in [
            (
                0x26C,
                PID_2,
                None,
                Model::Aquaero6,
                SettingsError::MoveAssignment,
            ),
            (
                0x2E4,
                PRESET_5,
                None,
                Model::Aquaero6,
                SettingsError::MoveAssignment,
            ),
            (
                0x2F8,
                0x7F,
                None,
                Model::Aquaero6,
                SettingsError::UnknownAssignment,
            ),
            (
                0x230,
                0x7F,
                None,
                Model::Aquaero6,
                SettingsError::UnknownAssignment,
            ),
            (
                0x23C,
                0,
                Some((579, 1)),
                Model::Aquaero6,
                SettingsError::PresetMode,
            ),
            (
                0x23C,
                0,
                Some((539, 2)),
                Model::Aquaero5,
                SettingsError::PresetMode,
            ),
            (
                0x23C,
                0,
                Some((599, 3)),
                Model::Aquaero6,
                SettingsError::UnknownMode { index: 3, found: 3 },
            ),
            (
                0x238,
                10_000,
                None,
                Model::Aquaero6,
                SettingsError::PresetLimits,
            ),
            (
                0x23A,
                10_001,
                None,
                Model::Aquaero6,
                SettingsError::PresetLimits,
            ),
        ] {
            let mut bytes = rig();
            put(&mut bytes, offset, word);
            if let Some((at, byte)) = mode {
                bytes[at] = byte;
            }
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_controller(model, 2, PRESET_5, PID_2),
                Err(error),
                "{offset:#x}"
            );
        }
        let mut bytes = rig();
        bytes[579] = 2;
        put(&mut bytes, 0x230, PID_2);
        let shared = Settings::from_report(&bytes).unwrap();
        let after = shared
            .with_fan_controller(Model::Aquaero6, 2, PRESET_5, PID_2)
            .unwrap();
        assert_eq!(after.as_report(), moved(&bytes, PID_2).as_slice());
    }

    #[test]
    fn a_fan_on_an_led_controller_blocks_no_other_fan() {
        for code in [0x7C, 0x7D, 0x7E] {
            let mut bytes = rig();
            put(&mut bytes, 0x21C, code);
            let settings = Settings::from_report(&bytes).unwrap();
            let after = settings
                .with_fan_controller(Model::Aquaero6, 2, PRESET_5, PID_2)
                .unwrap();
            assert_eq!(after.as_report(), moved(&bytes, PID_2).as_slice());
            assert_eq!(
                after.with_fan_controller(Model::Aquaero6, 2, PID_2, PRESET_5),
                Ok(settings.clone())
            );
            assert!(
                settings
                    .with_fan_controller(Model::Aquaero6, 0, code, PID_2)
                    .is_err()
            );
            let mode = settings
                .with_modes(&[(0, OutputMode::Pwm)], Model::Aquaero6)
                .unwrap();
            assert_eq!(changed(&settings, &mode), [(539, 0x02)]);
            assert_eq!(
                settings.with_fan_controller(Model::Aquaero5, 2, PRESET_5, PID_2),
                Err(SettingsError::UnknownAssignment)
            );
        }
    }

    #[test]
    fn one_fan_leaves_a_shared_controller_for_a_curve_and_back_while_the_others_stay() {
        const CURVE_2: u16 = 0x59;
        for model in [Model::Aquaero5, Model::Aquaero6] {
            for source in [0x07, 0x0B, 0x15, 0x18, 0x19] {
                let mut bytes = rig();
                bytes.copy_within(0x6A4..0x6E8, 0x660);
                put(&mut bytes, 0x6A4, source);
                for slot in 4..7 {
                    put(
                        &mut bytes,
                        FAN_BLOCK_START + slot * FAN_BLOCK_LEN + 0x10,
                        CURVE_2,
                    );
                }
                put(&mut bytes, 0x230, PID_2);
                put(&mut bytes, 0x244, PID_2);
                put(&mut bytes, 0x2A8, PID_2);
                let start = Settings::from_report(&bytes).unwrap();
                for (index, offset, from) in [
                    (4, 0x26C, CURVE_2),
                    (5, 0x280, CURVE_2),
                    (2, 0x244, PID_2),
                    (7, 0x2A8, PID_2),
                ] {
                    let after = start
                        .with_fan_controller(model, index, from, CURVE_3)
                        .unwrap();
                    let mut expected = bytes.clone();
                    put(&mut expected, offset, CURVE_3);
                    assert_eq!(after.as_report(), expected.as_slice());
                    let back = after.with_fan_controller(model, index, CURVE_3, from);
                    assert_eq!(back.as_ref(), Ok(&start));
                }
                assert_eq!(
                    start.with_fan_controller(model, 7, PID_2, PRESET_5),
                    Err(SettingsError::MoveSlot)
                );
            }
        }
    }

    #[test]
    fn an_aquabus_fan_needs_a_known_mode_and_limits_to_move() {
        for (offset, value) in [(0x26B, 1), (0x26B, 3), (0x260, 0x28), (0x263, 0x11)] {
            let mut bytes = rig();
            put(&mut bytes, 0x26C, PRESET_5);
            bytes[offset] = value;
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_controller(Model::Aquaero6, 4, PRESET_5, CURVE_3),
                Err(SettingsError::AquabusSlot),
                "{offset:#x}"
            );
        }
    }

    #[test]
    fn a_curve_no_fan_uses_can_be_set_up_with_or_without_a_source() {
        for source in [0x12, 0x18, CONTROLLER_NONE] {
            let mut bytes = rig();
            put(&mut bytes, 0x6A4, source);
            let start = Settings::from_report(&bytes).unwrap();
            let model = Model::Aquaero6;
            let none = [false; OUTPUT_COUNT];
            for (offset, value, after) in [
                (
                    0x6A6,
                    2900,
                    start.with_curve_start(model, Group::default(), 3, 2900),
                ),
                (
                    0x6D6,
                    4300,
                    start.with_shared_point(model, none, 3, 8, 4300),
                ),
                (
                    0x6B6,
                    4810,
                    start.with_shared_point_temperature(model, none, 3, 8, 4810),
                ),
            ] {
                let mut expected = bytes.clone();
                put(&mut expected, offset, value);
                assert_eq!(after.unwrap().as_report(), expected.as_slice());
            }
            assert!(start.with_shared_point(model, none, 0, 8, 4300).is_err());
            assert!(start.with_shared_point(model, none, 5, 8, 4300).is_err());
            for (at, error) in [
                (0x26C, SettingsError::SharedCurveAssignment),
                (0x230, SettingsError::SharedCurveAssignment),
            ] {
                let mut used = bytes.clone();
                put(&mut used, at, CURVE_3);
                let used = Settings::from_report(&used).unwrap();
                assert_eq!(
                    used.with_shared_point(model, none, 3, 8, 4300),
                    Err(error),
                    "{at:#x}"
                );
            }
            let mut on_pwm = bytes.clone();
            on_pwm[0x22F] = 2;
            let on_pwm = Settings::from_report(&on_pwm).unwrap();
            for (model, allowed) in [(Model::Aquaero6, true), (Model::Aquaero5, false)] {
                let after = on_pwm.with_curve_start(model, Group::default(), 3, 2900);
                assert_eq!(after.is_ok(), allowed);
            }
        }
    }
}
