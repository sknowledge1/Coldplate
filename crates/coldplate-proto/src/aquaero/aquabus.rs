use super::{
    FAN_BLOCK_LEN, FAN_BLOCK_START, FAN_COUNT, MAX_POWER_OFFSET, MIN_POWER_OFFSET, MODE_POWER,
    MODE_PWM, Model, OUTPUT_COUNT, Settings, SettingsError,
};

pub const AQUABUS_FAN_COUNT: usize = FAN_COUNT - OUTPUT_COUNT;
const MODE_OFFSET: usize = 0x0F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusFan {
    pub mode: u8,
    pub min_power: u16,
    pub max_power: u16,
}

impl BusFan {
    pub fn usable(self) -> bool {
        matches!(self.mode, MODE_POWER | MODE_PWM)
            && self.min_power < self.max_power
            && self.max_power <= 10_000
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Group {
    pub outputs: [bool; OUTPUT_COUNT],
    pub aquabus: [bool; AQUABUS_FAN_COUNT],
}

impl Group {
    pub fn local(outputs: [bool; OUTPUT_COUNT]) -> Self {
        Self {
            outputs,
            aquabus: [false; AQUABUS_FAN_COUNT],
        }
    }

    pub(super) fn slots(self) -> [bool; FAN_COUNT] {
        std::array::from_fn(|i| {
            self.outputs
                .get(i)
                .copied()
                .unwrap_or_else(|| self.aquabus[i - OUTPUT_COUNT])
        })
    }

    fn on_aquabus(self) -> bool {
        self.aquabus.contains(&true)
    }
}

impl Settings {
    pub fn aquabus_fans(&self) -> [BusFan; AQUABUS_FAN_COUNT] {
        std::array::from_fn(|i| {
            let block = FAN_BLOCK_START + (OUTPUT_COUNT + i) * FAN_BLOCK_LEN;
            BusFan {
                mode: self.report[block + MODE_OFFSET],
                min_power: self.word(block + MIN_POWER_OFFSET),
                max_power: self.word(block + MAX_POWER_OFFSET),
            }
        })
    }

    pub(super) fn check_aquabus(
        &self,
        aquabus: [bool; AQUABUS_FAN_COUNT],
    ) -> Result<(), SettingsError> {
        let fans = self.aquabus_fans();
        if aquabus
            .iter()
            .zip(fans)
            .any(|(&used, fan)| used && !fan.usable())
        {
            return Err(SettingsError::AquabusSlot);
        }
        Ok(())
    }

    pub fn with_group_preset(
        &self,
        model: Model,
        group: Group,
        preset: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        if !group.on_aquabus() {
            return self.with_shared_preset(model, group.outputs, preset, hundredths);
        }
        self.with_preset(
            model,
            group,
            preset,
            hundredths,
            SettingsError::AquabusAssignment,
        )
    }

    pub fn with_group_target(
        &self,
        model: Model,
        group: Group,
        pid: u16,
        hundredths: i16,
    ) -> Result<Self, SettingsError> {
        if !group.on_aquabus() {
            return self.with_shared_target(model, group.outputs, pid, hundredths);
        }
        self.with_target(
            model,
            group,
            pid,
            hundredths,
            SettingsError::AquabusAssignment,
        )
    }

    pub fn with_group_point(
        &self,
        model: Model,
        group: Group,
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        if !group.on_aquabus() {
            return self.with_shared_point(model, group.outputs, curve, point, hundredths);
        }
        self.fan_curve(model, super::CurveFans::Bus(group), curve)?
            .check_fan_point(point, hundredths)?;
        Ok(self.with_point_word(curve, point, super::CURVE_POWER_OFFSET, hundredths))
    }

    pub fn with_group_point_temperature(
        &self,
        model: Model,
        group: Group,
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        if !group.on_aquabus() {
            return self.with_shared_point_temperature(
                model,
                group.outputs,
                curve,
                point,
                hundredths,
            );
        }
        self.fan_curve(model, super::CurveFans::Bus(group), curve)?
            .check_fan_point_temperature(point, hundredths)?;
        Ok(self.with_point_word(curve, point, super::CURVE_TEMPERATURE_OFFSET, hundredths))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        CONTROLLER_OFFSET, CURVE_LEN, CURVE_START, PID_LEN, PID_START, PRESET_START,
        SETTINGS_REPORT_LEN, TWO_POINT_LEN, TWO_POINT_START,
    };
    use super::*;

    const CURVE_2_POINT_5: usize = CURVE_START + CURVE_LEN + 4 + 2 * 4;
    const CURVE_2_OUTPUT_5: usize = CURVE_START + CURVE_LEN + 36 + 2 * 4;
    const PID_2_TARGET: usize = PID_START + PID_LEN + 2;
    const PRESET_3: usize = PRESET_START + 4;

    fn put(bytes: &mut [u8], offset: usize, word: u16) {
        bytes[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
    }

    fn block(slot: usize) -> usize {
        FAN_BLOCK_START + (slot - 1) * FAN_BLOCK_LEN
    }

    fn issue_144(local_mode: u8) -> Vec<u8> {
        let mut bytes = vec![0; SETTINGS_REPORT_LEN];
        bytes[..3].copy_from_slice(&[0x0B, 0x04, 0xB0]);
        for n in 0..8 {
            put(&mut bytes, PID_START + PID_LEN * n, 0xFFFF);
        }
        for n in 0..16 {
            put(&mut bytes, TWO_POINT_START + TWO_POINT_LEN * n, 0xFFFF);
        }
        for n in 0..4 {
            put(&mut bytes, CURVE_START + CURVE_LEN * n, 0xFFFF);
        }
        let slots = [
            (0x5C, 0, local_mode),
            (0x5D, 0, local_mode),
            (0x40, 2000, local_mode),
            (0xFFFF, 0, 0),
            (0x59, 2000, 2),
            (0x59, 0, 2),
            (0x59, 0, 2),
            (0x41, 2000, 2),
            (0xFFFF, 3500, 0),
            (0xFFFF, 3500, 0),
            (0xFFFF, 3500, 0),
            (0xFFFF, 3500, 0),
        ];
        for (n, (id, min, mode)) in (1..).zip(slots) {
            put(&mut bytes, block(n) + MIN_POWER_OFFSET, min);
            put(&mut bytes, block(n) + MAX_POWER_OFFSET, 10_000);
            bytes[block(n) + MODE_OFFSET] = mode;
            put(&mut bytes, block(n) + CONTROLLER_OFFSET, id);
        }
        for (n, power) in [10_000, 10_000, 3500].into_iter().enumerate() {
            put(&mut bytes, PRESET_START + 2 * n, power);
        }
        put(&mut bytes, PID_START, 0x10);
        put(&mut bytes, PID_START + 2, 800);
        put(&mut bytes, PID_START + PID_LEN, 0x11);
        put(&mut bytes, PID_2_TARGET, 1300);
        let curve = CURVE_START + CURVE_LEN;
        put(&mut bytes, curve, 0x15);
        put(&mut bytes, curve + 2, 8945);
        for i in 0..16 {
            let level = if i == 15 {
                10_000
            } else {
                2000 + 500 * i as u16
            };
            put(&mut bytes, curve + 4 + 2 * i, level);
            put(&mut bytes, curve + 36 + 2 * i, level);
        }
        bytes
    }

    fn with_word(before: &[u8], offset: usize, word: u16) -> Vec<u8> {
        let mut bytes = before.to_vec();
        put(&mut bytes, offset, word);
        assert_ne!(bytes, before);
        bytes
    }

    fn group(outputs: [bool; OUTPUT_COUNT], slots: &[usize]) -> Group {
        Group {
            outputs,
            aquabus: std::array::from_fn(|i| slots.contains(&(i + 5))),
        }
    }

    fn with_slot_9_on_preset_3(mut bytes: Vec<u8>) -> Vec<u8> {
        put(&mut bytes, block(2) + CONTROLLER_OFFSET, 0x5E);
        put(&mut bytes, block(9) + CONTROLLER_OFFSET, 0x5E);
        bytes
    }

    #[test]
    fn edits_on_aquabus_followers_change_one_word_and_undo_restores_every_byte() {
        let curve_2 = group([false; 4], &[5, 6, 7]);
        let pid_2 = group([false; 4], &[8]);
        let preset_3 = group([false, true, false, false], &[9]);
        for (model, mode) in [
            (Model::Aquaero5, 0),
            (Model::Aquaero6, 0),
            (Model::Aquaero6, 2),
        ] {
            let bytes = issue_144(mode);
            let before = Settings::from_report(&bytes).unwrap();
            let point = before.with_group_point(model, curve_2, 2, 5, 4200).unwrap();
            let temperature = before
                .with_group_point_temperature(model, curve_2, 2, 5, 4100)
                .unwrap();
            let target = before.with_group_target(model, pid_2, 2, 1500).unwrap();
            for (offset, word, after) in [
                (CURVE_2_OUTPUT_5, 4200, &point),
                (CURVE_2_POINT_5, 4100, &temperature),
                (PID_2_TARGET, 1500, &target),
            ] {
                assert_eq!(after.as_report(), &with_word(&bytes, offset, word)[..]);
            }
            let undo = point.with_group_point(model, curve_2, 2, 5, 4000).unwrap();
            assert_eq!(undo.as_report(), &bytes[..]);
            let undo = temperature
                .with_group_point_temperature(model, curve_2, 2, 5, 4000)
                .unwrap();
            assert_eq!(undo.as_report(), &bytes[..]);
            let undo = target.with_group_target(model, pid_2, 2, 1300).unwrap();
            assert_eq!(undo.as_report(), &bytes[..]);

            let shared = with_slot_9_on_preset_3(bytes);
            let start = Settings::from_report(&shared).unwrap();
            let lower = start.with_group_preset(model, preset_3, 3, 2500).unwrap();
            assert_eq!(lower.as_report(), &with_word(&shared, PRESET_3, 2500)[..]);
            let back = lower.with_group_preset(model, preset_3, 3, 3500).unwrap();
            assert_eq!(back.as_report(), &shared[..]);
        }
    }

    #[test]
    fn an_aquabus_group_must_be_exact_known_and_within_its_slot_limits() {
        let model = Model::Aquaero6;
        let bytes = issue_144(2);
        let settings = Settings::from_report(&bytes).unwrap();
        let curve_2 = group([false; 4], &[5, 6, 7]);
        for wrong in [
            group([false; 4], &[5, 6]),
            group([false; 4], &[5, 6, 7, 8]),
            group([false, false, true, false], &[5, 6, 7]),
        ] {
            assert_eq!(
                settings.with_group_point(model, wrong, 2, 5, 4200),
                Err(SettingsError::AquabusAssignment)
            );
        }
        assert_eq!(
            settings.with_group_point(model, group([false; 4], &[]), 2, 5, 4200),
            Err(SettingsError::SharedCurveAssignment)
        );
        assert_eq!(
            settings.with_shared_point(model, [false; 4], 2, 5, 4200),
            Err(SettingsError::SharedCurveAssignment)
        );
        assert_eq!(
            settings.with_fan_target(model, 2, 2, 1500),
            Err(SettingsError::TargetAssignment)
        );
        assert_eq!(
            settings.with_group_target(model, group([false; 4], &[7]), 2, 1500),
            Err(SettingsError::AquabusAssignment)
        );

        let mut unknown = bytes.clone();
        put(&mut unknown, block(12) + CONTROLLER_OFFSET, 0x0123);
        let unknown = Settings::from_report(&unknown).unwrap();
        assert_eq!(
            unknown.with_group_point(model, curve_2, 2, 5, 4200),
            Err(SettingsError::UnknownAssignment)
        );

        let refused = |slot: usize, offset: usize, value: u16| {
            let mut slot_bytes = bytes.clone();
            if offset == MODE_OFFSET {
                slot_bytes[block(slot) + MODE_OFFSET] = value as u8;
            } else {
                put(&mut slot_bytes, block(slot) + offset, value);
            }
            let settings = Settings::from_report(&slot_bytes).unwrap();
            assert_eq!(
                settings.with_group_point(model, curve_2, 2, 5, 4200),
                Err(SettingsError::AquabusSlot)
            );
            assert_eq!(
                settings.with_group_point_temperature(model, curve_2, 2, 5, 4100),
                Err(SettingsError::AquabusSlot)
            );
        };
        refused(5, MIN_POWER_OFFSET, 10_000);
        refused(6, MAX_POWER_OFFSET, 10_001);
        refused(7, MODE_OFFSET, 1);
        refused(7, MODE_OFFSET, 3);

        let mut other_slot = bytes.clone();
        other_slot[block(8) + MODE_OFFSET] = 1;
        let other_slot = Settings::from_report(&other_slot).unwrap();
        assert!(
            other_slot
                .with_group_point(model, curve_2, 2, 5, 4200)
                .is_ok()
        );
        assert_eq!(
            other_slot.with_group_target(model, group([false; 4], &[8]), 2, 1500),
            Err(SettingsError::AquabusSlot)
        );

        let mut speed = with_slot_9_on_preset_3(bytes);
        speed[block(2) + MODE_OFFSET] = 1;
        let speed = Settings::from_report(&speed).unwrap();
        assert_eq!(
            speed.with_group_preset(model, group([false, true, false, false], &[9]), 3, 2500),
            Err(SettingsError::PresetMode)
        );
    }
}
