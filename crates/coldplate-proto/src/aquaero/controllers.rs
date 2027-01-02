use super::{
    CURVE_LEN, CURVE_POWER_OFFSET, CURVE_START, CURVE_TEMPERATURE_OFFSET, Controls, Group, Model,
    OUTPUT_COUNT, OutputControl, PID_LEN, PID_START, POINT_GAP, PRESET_START,
    SETTINGS_STRUCTURE_OFFSET, Settings, SettingsError, TARGET_MAX, TARGET_MIN,
};

pub(super) enum CurveFans {
    Single(usize),
    Shared([bool; OUTPUT_COUNT]),
    Bus(Group),
}

impl From<Group> for CurveFans {
    fn from(group: Group) -> Self {
        let mut local = (0..).zip(group.outputs).filter(|(_, used)| *used);
        match (group.aquabus.contains(&true), local.next(), local.next()) {
            (true, ..) => Self::Bus(group),
            (false, Some((output, _)), None) => Self::Single(output),
            _ => Self::Shared(group.outputs),
        }
    }
}

impl Settings {
    fn fan_controller<T>(
        &self,
        model: Model,
        group: Group,
        assignment: SettingsError,
        select: impl Fn(Controller, &Controls) -> Option<T>,
    ) -> Result<T, SettingsError> {
        let controls = self.controls().ok_or(SettingsError::Structure {
            found: self.word(SETTINGS_STRUCTURE_OFFSET),
        })?;
        let slots = group.slots();
        let assignments = controls.outputs.iter().map(|fan| fan.controller);
        let all: Vec<Controller> = assignments.chain(controls.aquabus).collect();
        let first = slots
            .iter()
            .position(|&selected| selected)
            .ok_or(assignment)?;
        let expected = all[first];
        let before = select(expected, &controls).ok_or(assignment)?;
        for (index, controller) in all.into_iter().enumerate() {
            if matches!(controller, Controller::Unknown(id) if !model.knows_controller(id)) {
                return Err(SettingsError::UnknownAssignment);
            }
            if slots[index] != (controller == expected) {
                return Err(assignment);
            }
        }
        self.check_aquabus(group.aquabus)?;
        self.check_modes(model)?;
        for (index, selected) in group.outputs.into_iter().enumerate() {
            if !selected {
                continue;
            }
            if self.regulates_speed(index)? {
                return Err(SettingsError::PresetMode);
            }
            let fan = controls.outputs[index];
            if fan.min_power >= fan.max_power || fan.max_power > 10_000 {
                return Err(SettingsError::PresetLimits);
            }
        }
        Ok(before)
    }

    pub fn with_fan_preset(
        &self,
        model: Model,
        output: usize,
        preset: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.with_preset(
            model,
            Group::local(std::array::from_fn(|i| i == output)),
            preset,
            hundredths,
            SettingsError::PresetAssignment,
        )
    }

    pub fn with_shared_preset(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        preset: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        if outputs.into_iter().filter(|&selected| selected).count() < 2 {
            return Err(SettingsError::SharedPresetAssignment);
        }
        self.with_preset(
            model,
            Group::local(outputs),
            preset,
            hundredths,
            SettingsError::SharedPresetAssignment,
        )
    }

    pub(super) fn fan_preset(
        &self,
        model: Model,
        outputs: Group,
        preset: u16,
        assignment: SettingsError,
    ) -> Result<u16, SettingsError> {
        let value =
            self.fan_controller(
                model,
                outputs,
                assignment,
                |controller, _| match controller {
                    Controller::Preset { number, hundredths } if number == preset => {
                        Some(hundredths)
                    }
                    _ => None,
                },
            )?;
        if !(1..=10_000).contains(&value) {
            return Err(SettingsError::PresetValue);
        }
        Ok(value)
    }

    pub(super) fn with_preset(
        &self,
        model: Model,
        outputs: Group,
        preset: u16,
        hundredths: u16,
        assignment: SettingsError,
    ) -> Result<Self, SettingsError> {
        let before = self.fan_preset(model, outputs, preset, assignment)?;
        if !(1..=10_000).contains(&hundredths) {
            return Err(SettingsError::PresetValue);
        }
        if before == hundredths {
            return Err(SettingsError::PresetUnchanged);
        }

        let offset = PRESET_START + 2 * usize::from(preset - 1);
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        Ok(after)
    }

    pub fn with_fan_target(
        &self,
        model: Model,
        output: usize,
        pid: u16,
        hundredths: i16,
    ) -> Result<Self, SettingsError> {
        self.with_target(
            model,
            Group::local(std::array::from_fn(|i| i == output)),
            pid,
            hundredths,
            SettingsError::TargetAssignment,
        )
    }

    pub fn with_shared_target(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        pid: u16,
        hundredths: i16,
    ) -> Result<Self, SettingsError> {
        if outputs.into_iter().filter(|&selected| selected).count() < 2 {
            return Err(SettingsError::SharedTargetAssignment);
        }
        self.with_target(
            model,
            Group::local(outputs),
            pid,
            hundredths,
            SettingsError::SharedTargetAssignment,
        )
    }

    pub(super) fn with_target(
        &self,
        model: Model,
        outputs: Group,
        pid: u16,
        hundredths: i16,
        assignment: SettingsError,
    ) -> Result<Self, SettingsError> {
        let (source, before) = self.fan_controller(
            model,
            outputs,
            assignment,
            |controller, _| match controller {
                Controller::Pid {
                    number,
                    source,
                    target,
                } if number == pid => Some((source, target)),
                _ => None,
            },
        )?;
        if !model.may_follow(source) {
            return Err(SettingsError::TargetSource);
        }
        let range = TARGET_MIN..=TARGET_MAX;
        if !before.is_some_and(|value| range.contains(&value)) || !range.contains(&hundredths) {
            return Err(SettingsError::TargetValue);
        }
        if before == Some(hundredths) {
            return Err(SettingsError::TargetUnchanged);
        }
        let offset = PID_START + PID_LEN * usize::from(pid - 1) + 2;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        Ok(after)
    }

    fn idle_curve(&self, model: Model, curve: u16) -> Result<Curve, SettingsError> {
        let controls = self.controls().ok_or(SettingsError::Structure {
            found: self.word(SETTINGS_STRUCTURE_OFFSET),
        })?;
        let fans = controls.outputs.iter().map(|fan| fan.controller);
        for controller in fans.chain(controls.aquabus) {
            match controller {
                Controller::Unknown(id) if !model.knows_controller(id) => {
                    return Err(SettingsError::UnknownAssignment);
                }
                Controller::Curve { number, .. } if number == curve => {
                    return Err(SettingsError::SharedCurveAssignment);
                }
                _ => {}
            }
        }
        self.check_modes(model)?;
        usize::from(curve)
            .checked_sub(1)
            .and_then(|index| controls.curves.get(index))
            .copied()
            .ok_or(SettingsError::SharedCurveAssignment)
    }

    pub(super) fn fan_curve(
        &self,
        model: Model,
        fans: CurveFans,
        curve: u16,
    ) -> Result<Curve, SettingsError> {
        let (outputs, assignment) = match fans {
            CurveFans::Single(output) => (
                Group::local(std::array::from_fn(|i| i == output)),
                SettingsError::CurveAssignment,
            ),
            CurveFans::Shared(outputs) => {
                match outputs.into_iter().filter(|&selected| selected).count() {
                    0 => return self.idle_curve(model, curve),
                    1 => return Err(SettingsError::SharedCurveAssignment),
                    _ => (Group::local(outputs), SettingsError::SharedCurveAssignment),
                }
            }
            CurveFans::Bus(group) => (group, SettingsError::AquabusAssignment),
        };
        let bank =
            self.fan_controller(
                model,
                outputs,
                assignment,
                |controller, controls| match controller {
                    Controller::Curve {
                        number,
                        source,
                        start,
                    } if number == curve => {
                        let bank = controls.curves[usize::from(number - 1)];
                        (bank.source == source && bank.start == start).then_some(bank)
                    }
                    _ => None,
                },
            )?;
        bank.check_source(model)?;
        Ok(bank)
    }

    pub fn with_fan_point(
        &self,
        model: Model,
        output: usize,
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Single(output), curve)?
            .check_fan_point(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_POWER_OFFSET, hundredths))
    }

    pub fn with_shared_point(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Shared(outputs), curve)?
            .check_fan_point(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_POWER_OFFSET, hundredths))
    }

    pub fn with_fan_point_temperature(
        &self,
        model: Model,
        output: usize,
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Single(output), curve)?
            .check_fan_point_temperature(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_TEMPERATURE_OFFSET, hundredths))
    }

    pub fn with_shared_point_temperature(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Shared(outputs), curve)?
            .check_fan_point_temperature(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_TEMPERATURE_OFFSET, hundredths))
    }

    pub(super) fn with_point_word(
        &self,
        curve: u16,
        point: u16,
        field: usize,
        hundredths: u16,
    ) -> Self {
        let block = CURVE_START + CURVE_LEN * usize::from(curve - 1);
        let offset = block + field + 2 * usize::from(point - 1);
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        after
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Curve {
    pub source: u16,
    pub start: Option<i16>,
    pub points: [Point; 16],
}

impl Curve {
    pub fn check_source(&self, model: Model) -> Result<(), SettingsError> {
        if !model.may_follow(self.source) {
            return Err(SettingsError::CurveSource);
        }
        Ok(())
    }

    pub fn check_fan_curve(&self, model: Model) -> Result<(), SettingsError> {
        self.check_source(model)?;
        self.check_shape()
    }

    pub fn check_shape(&self) -> Result<(), SettingsError> {
        if !matches!(self.start, Some(0..=10_000))
            || !self
                .points
                .iter()
                .all(|p| matches!(p.temperature, Some(0..=10_000)))
            || !self
                .points
                .is_sorted_by(|a, b| a.temperature < b.temperature)
        {
            return Err(SettingsError::CurveTemperatures);
        }
        if self.points.iter().any(|p| p.power > 10_000)
            || !self.points.is_sorted_by_key(|p| p.power)
        {
            return Err(SettingsError::CurvePower);
        }
        Ok(())
    }

    pub fn point_power_range(&self, point: u16) -> Result<(u16, u16), SettingsError> {
        self.check_shape()?;
        if !(1..=15).contains(&point) {
            return Err(SettingsError::PointNumber);
        }
        let index = usize::from(point - 1);
        if self.points[index].power == 0 {
            return Err(SettingsError::PointPower);
        }
        if point == 1 && self.start > self.points[1].temperature {
            return Err(SettingsError::FirstPointStart);
        }
        let low = index
            .checked_sub(1)
            .map_or(1, |i| self.points[i].power.max(1));
        Ok((low, self.points[index + 1].power))
    }

    pub fn check_fan_point(&self, point: u16, hundredths: u16) -> Result<(), SettingsError> {
        let (low, high) = self.point_power_range(point)?;
        if !(low..=high).contains(&hundredths) {
            return Err(SettingsError::PointPower);
        }
        if self.points[usize::from(point - 1)].power == hundredths {
            return Err(SettingsError::PointUnchanged);
        }
        Ok(())
    }

    pub fn point_temperature_range(&self, point: u16) -> Result<(u16, u16), SettingsError> {
        self.check_shape()?;
        if !(2..=16).contains(&point) {
            return Err(SettingsError::PointTemperatureNumber);
        }
        let index = usize::from(point - 1);
        let start = self.start.ok_or(SettingsError::CurveTemperatures)?;
        let temperature = |i: usize| {
            self.points[i]
                .temperature
                .ok_or(SettingsError::CurveTemperatures)
        };
        let before = temperature(index)?;
        let above_previous = temperature(index - 1)? + POINT_GAP;
        if point == 16 {
            if self.points[index].power != 10_000 {
                return Err(SettingsError::LastPointPower);
            }
            let low = 2800.max(above_previous).max(start + 1);
            if low >= 10_000 || before < low {
                return Err(SettingsError::LastPointTemperature);
            }
            return Ok((low as u16, 10_000));
        }
        if self.points[index].power == 0 {
            return Err(SettingsError::PointOff);
        }
        let mut low = 2000.max(above_previous);
        let mut high = 10_000.min(temperature(index + 1)? - POINT_GAP);
        match before.cmp(&start) {
            std::cmp::Ordering::Less => high = high.min(start - 1),
            std::cmp::Ordering::Greater => low = low.max(start + 1),
            std::cmp::Ordering::Equal => return Err(SettingsError::PointTemperature),
        }
        if low >= high || !(low..=high).contains(&before) {
            return Err(SettingsError::PointTemperature);
        }
        Ok((low as u16, high as u16))
    }

    pub fn check_fan_point_temperature(
        &self,
        point: u16,
        hundredths: u16,
    ) -> Result<(), SettingsError> {
        let (low, high) = self.point_temperature_range(point)?;
        if !(low..=high).contains(&hundredths) {
            return Err(if point == 16 {
                SettingsError::LastPointTemperature
            } else {
                SettingsError::PointTemperature
            });
        }
        if self.points[usize::from(point - 1)].temperature == Some(hundredths as i16) {
            return Err(SettingsError::PointTemperatureUnchanged);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub temperature: Option<i16>,
    pub power: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub source: u16,
    pub target: Option<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controller {
    Preset {
        number: u16,
        hundredths: u16,
    },
    Pid {
        number: u16,
        source: u16,
        target: Option<i16>,
    },
    TwoPoint {
        number: u16,
        source: u16,
    },
    Curve {
        number: u16,
        source: u16,
        start: Option<i16>,
    },
    None,
    Unknown(u16),
}

impl Controller {
    pub(super) fn source(self) -> Option<u16> {
        match self {
            Self::Pid { source, .. }
            | Self::TwoPoint { source, .. }
            | Self::Curve { source, .. } => Some(source),
            Self::Preset { .. } | Self::None | Self::Unknown(_) => None,
        }
    }
}

pub fn shared_controllers(controls: &[OutputControl]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, control) in controls.iter().enumerate() {
        if control.controller == Controller::None
            || groups.iter().any(|group| group.contains(&index))
        {
            continue;
        }
        let group: Vec<usize> = (index..controls.len())
            .filter(|&other| controls[other].id == control.id)
            .collect();
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::super::tests::fan_preset_report;
    use super::super::{
        Group, MODE_POWER, MODE_PWM, MODE_SPEED, Model, NO_SOURCE, OUTPUT_COUNT, Settings,
        SettingsError,
    };

    #[test]
    fn a_preset_write_needs_one_known_local_follower_and_a_reversible_value() {
        let bytes = fan_preset_report();
        let settings = Settings::from_report(&bytes).unwrap();
        for (output, preset, value) in [
            (4, 1, 6000),
            (1, 1, 6000),
            (3, 0, 6000),
            (3, 33, 6000),
            (3, 1, 0),
            (3, 1, 10_001),
            (3, 1, 5000),
        ] {
            assert!(
                settings
                    .with_fan_preset(Model::Aquaero5, output, preset, value)
                    .is_err()
            );
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x21C, 0x5C),
            (0x2F8, 0x5C),
            (0x21C, 0x7F),
            (0x2F8, 0x7F),
            (0x258, 0xFFFF),
            (0x24C, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
            (0x55C, 0),
            (0x55C, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_fan_preset(Model::Aquaero5, 3, 1, 6000)
                    .is_err()
            );
        }
        for (offset, mode, output, preset) in [
            (0x257, MODE_SPEED, 3, 1),
            (0x243, 3, 3, 1),
            (0x22F, MODE_PWM, 1, 32),
            (0x22F, MODE_PWM, 3, 1),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_fan_preset(Model::Aquaero5, output, preset, 6000)
                    .is_err()
            );
        }
    }

    #[test]
    fn a_shared_preset_and_its_undo_change_one_word_for_all_local_followers() {
        for (model, outputs, preset, id, offset, value) in [
            (
                Model::Aquaero5,
                [false, true, false, true],
                1,
                0x5C,
                0x55C,
                1,
            ),
            (
                Model::Aquaero6,
                [false, true, true, true],
                32,
                0x7B,
                0x59A,
                6789,
            ),
            (Model::Aquaero6, [true; 4], 32, 0x7B, 0x59A, 10_000),
        ] {
            let mut bytes = fan_preset_report();
            for (index, selected) in outputs.into_iter().enumerate() {
                if selected {
                    bytes[0x21B + 20 * index] = if model.can_pwm(index) {
                        MODE_PWM
                    } else {
                        MODE_POWER
                    };
                    let start = 0x21C + 20 * index;
                    bytes[start..start + 2].copy_from_slice(&[0, id]);
                }
            }
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                before.with_fan_preset(model, 1, preset, value),
                Err(SettingsError::PresetAssignment)
            );
            let after = before
                .with_shared_preset(model, outputs, preset, value)
                .unwrap();
            bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
            assert_eq!(after.as_report(), bytes.as_slice());
            assert_eq!(
                after.with_shared_preset(model, outputs, preset, 5000),
                Ok(before)
            );
        }
    }

    #[test]
    fn a_shared_preset_requires_the_exact_set_of_two_or_more_local_fans() {
        let model = Model::Aquaero5;
        let mut bytes = fan_preset_report();
        let single = Settings::from_report(&bytes).unwrap();
        assert_eq!(
            single.with_shared_preset(model, [false, false, false, true], 1, 6000),
            Err(SettingsError::SharedPresetAssignment)
        );
        bytes[0x231] = 0x5C;
        let pair = Settings::from_report(&bytes).unwrap();
        let outputs = [false, true, false, true];
        for (selected, preset) in [
            ([false; 4], 1),
            ([false, true, true, false], 1),
            ([false, true, true, true], 1),
            (outputs, 0),
            (outputs, 32),
            (outputs, 33),
        ] {
            assert_eq!(
                pair.with_shared_preset(model, selected, preset, 6000),
                Err(SettingsError::SharedPresetAssignment)
            );
        }
        for value in [0, 5000, 10_001] {
            assert!(pair.with_shared_preset(model, outputs, 1, value).is_err());
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x244, 0x5C),
            (0x2F8, 0x5C),
            (0x244, 0x7F),
            (0x2F8, 0x7F),
            (0x224, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
            (0x55C, 0),
            (0x55C, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_preset(model, outputs, 1, 6000)
                    .is_err()
            );
        }
        for (offset, mode) in [
            (0x22F, MODE_SPEED),
            (0x257, MODE_SPEED),
            (0x22F, MODE_PWM),
            (0x243, MODE_PWM),
            (0x243, 3),
            (0x257, 3),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_preset(model, outputs, 1, 6000)
                    .is_err()
            );
        }
    }

    fn fan_target_report() -> Vec<u8> {
        let mut bytes = fan_preset_report();
        bytes[0x230..0x232].copy_from_slice(&[0, 0x47]);
        bytes[0x258..0x25A].copy_from_slice(&[0, 0x40]);
        for offset in [0x59C, 0x60C] {
            bytes[offset..offset + 4].copy_from_slice(&[0, 0, 0x0D, 0xAC]);
        }
        bytes
    }

    #[test]
    fn a_pid_target_requires_one_local_fan_and_reversible_temperatures() {
        let bytes = fan_target_report();
        let settings = Settings::from_report(&bytes).unwrap();
        let model = Model::Aquaero5;
        for (output, pid) in [
            (4, 1),
            (usize::MAX, 1),
            (1, 1),
            (3, 0),
            (3, 9),
            (3, u16::MAX),
        ] {
            assert_eq!(
                settings.with_fan_target(model, output, pid, 3600),
                Err(SettingsError::TargetAssignment)
            );
        }
        assert_eq!(
            settings.with_fan_target(model, 3, 1, 3500),
            Err(SettingsError::TargetUnchanged)
        );
        for value in [i16::MIN, 99, 8001, 0x7FFF] {
            assert_eq!(
                settings.with_fan_target(model, 3, 1, value),
                Err(SettingsError::TargetValue)
            );
            let mut altered = bytes.clone();
            altered[0x59E..0x5A0].copy_from_slice(&value.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert_eq!(
                settings.with_fan_target(model, 3, 1, 3600),
                Err(SettingsError::TargetValue)
            );
        }
        for source in [0x0Cu16, 0x0F, 0x1A, 0x1B, 0x1C, 0x7FFF] {
            let mut altered = bytes.clone();
            altered[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert_eq!(
                settings.with_fan_target(model, 3, 1, 3600),
                Err(SettingsError::TargetSource)
            );
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x21C, 0x40),
            (0x2F8, 0x40),
            (0x21C, 0x7F),
            (0x2F8, 0x7F),
            (0x258, 0xFFFF),
            (0x24C, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_target(model, 3, 1, 3600).is_err());
        }
        for (offset, mode) in [(0x257, MODE_SPEED), (0x243, 3), (0x22F, MODE_PWM)] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_target(model, 3, 1, 3600).is_err());
        }
    }

    #[test]
    fn targets_and_points_on_every_confirmed_source_write_what_a_local_input_writes() {
        let model = Model::Aquaero6;
        let accepted = (0x00u16..=0x0B).chain(0x10..=0x19).chain(0x2C..=0x2F);
        for source in accepted.chain([NO_SOURCE]) {
            assert_eq!(model.takes_source(source), source != NO_SOURCE);
            let mut bytes = fan_target_report();
            bytes[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let after = before.with_fan_target(model, 3, 1, 3600).unwrap();
            let mut expected = bytes.clone();
            expected[0x59E..0x5A0].copy_from_slice(&3600i16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
            assert_eq!(after.with_fan_target(model, 3, 1, 3500), Ok(before));

            let mut bytes = fan_curve_report();
            bytes[0x61C..0x61E].copy_from_slice(&source.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let after = before.with_fan_point(model, 3, 1, 2, 601).unwrap();
            let mut expected = bytes.clone();
            expected[0x642..0x644].copy_from_slice(&601u16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
            let restored = after.with_fan_point(model, 3, 1, 2, 600).unwrap();
            assert_eq!(restored.as_report(), bytes.as_slice());
            let after = before
                .with_fan_point_temperature(model, 3, 1, 2, 2401)
                .unwrap();
            let mut expected = bytes.clone();
            expected[0x622..0x624].copy_from_slice(&2401u16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
        }
        for source in (0x0Cu16..=0x0F)
            .chain(0x1A..=0x1B)
            .chain([0x1C, 0x2B, 0x30, 0x7FFF])
        {
            assert!(!model.takes_source(source));
            let mut bytes = fan_target_report();
            bytes[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_target(model, 3, 1, 3600),
                Err(SettingsError::TargetSource)
            );
            let mut bytes = fan_curve_report();
            bytes[0x61C..0x61E].copy_from_slice(&source.to_be_bytes());
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_point(model, 3, 1, 2, 601),
                Err(SettingsError::CurveSource)
            );
        }
    }

    #[test]
    fn amplifier_temperatures_are_sources_on_an_aquaero_6_only() {
        for source in 0x2Cu16..=0x2F {
            assert!(!Model::Aquaero5.takes_source(source));
            let mut bytes = fan_target_report();
            bytes[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            assert_eq!(
                Settings::from_report(&bytes)
                    .unwrap()
                    .with_fan_target(Model::Aquaero5, 3, 1, 3600),
                Err(SettingsError::TargetSource)
            );
        }
    }

    #[test]
    fn a_shared_pid_target_and_its_undo_change_only_the_numbered_word() {
        for (model, outputs, pid, id, offset, value) in [
            (
                Model::Aquaero5,
                [false, true, false, true],
                1,
                0x40,
                0x59E,
                100,
            ),
            (
                Model::Aquaero6,
                [false, true, true, true],
                8,
                0x47,
                0x60E,
                3279,
            ),
            (Model::Aquaero6, [true; 4], 8, 0x47, 0x60E, 8000),
        ] {
            let mut bytes = fan_target_report();
            for (index, selected) in outputs.into_iter().enumerate() {
                if selected {
                    bytes[0x21B + 20 * index] = if model.can_pwm(index) {
                        MODE_PWM
                    } else {
                        MODE_POWER
                    };
                    let start = 0x21C + 20 * index;
                    bytes[start..start + 2].copy_from_slice(&[0, id]);
                }
            }
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                before.with_fan_target(model, 1, pid, value),
                Err(SettingsError::TargetAssignment)
            );
            let after = before
                .with_shared_target(model, outputs, pid, value)
                .unwrap();
            bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
            assert_eq!(after.as_report(), bytes.as_slice());
            assert_eq!(
                after.with_shared_target(model, outputs, pid, 3500),
                Ok(before)
            );
        }
    }

    #[test]
    fn a_shared_pid_target_requires_all_and_only_its_local_fans() {
        let model = Model::Aquaero5;
        let mut bytes = fan_target_report();
        let single = Settings::from_report(&bytes).unwrap();
        assert_eq!(
            single.with_shared_target(model, [false, false, false, true], 1, 3600),
            Err(SettingsError::SharedTargetAssignment)
        );
        bytes[0x231] = 0x40;
        let pair = Settings::from_report(&bytes).unwrap();
        let outputs = [false, true, false, true];
        for (selected, pid) in [
            ([false; 4], 1),
            ([false, true, true, false], 1),
            ([false, true, true, true], 1),
            (outputs, 0),
            (outputs, 8),
            (outputs, 9),
        ] {
            assert_eq!(
                pair.with_shared_target(model, selected, pid, 3600),
                Err(SettingsError::SharedTargetAssignment)
            );
        }
        for value in [99, 3500, 8001] {
            assert!(pair.with_shared_target(model, outputs, 1, value).is_err());
        }
        for (offset, word) in [
            (0x244, 0x40u16),
            (0x2F8, 0x40),
            (0x244, 0x7F),
            (0x2F8, 0x7F),
            (0x224, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
            (0x59C, 0x0C),
            (0x59C, 0x1A),
            (0x59E, 0x7FFF),
            (0x59E, 8001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_target(model, outputs, 1, 3600)
                    .is_err()
            );
        }
        for (offset, mode) in [
            (0x22F, MODE_SPEED),
            (0x257, MODE_SPEED),
            (0x22F, MODE_PWM),
            (0x257, 3),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_target(model, outputs, 1, 3600)
                    .is_err()
            );
        }
    }

    fn fan_curve_report() -> Vec<u8> {
        let mut bytes = fan_preset_report();
        bytes[0x230..0x232].copy_from_slice(&[0, 0x5B]);
        bytes[0x258..0x25A].copy_from_slice(&[0, 0x58]);
        for base in [0x61C, 0x660, 0x6A4, 0x6E8] {
            bytes[base..base + 4].copy_from_slice(&[0, 7, 0x27, 0x10]);
            for i in 0..16 {
                let temperature = if i == 15 {
                    10_000
                } else {
                    1900 + i as u16 * 500
                };
                let power = if i == 15 { 10_000 } else { i as u16 * 600 };
                for (at, value) in [(base + 4 + 2 * i, temperature), (base + 36 + 2 * i, power)] {
                    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
                }
            }
        }
        bytes
    }

    #[test]
    fn an_interior_curve_edit_and_undo_touch_only_the_selected_word_among_identical_curves() {
        let bytes = fan_curve_report();
        let before = Settings::from_report(&bytes).unwrap();
        for (model, output, curve, point, temperature, degrees, power) in [
            (Model::Aquaero5, 3, 1, 2, 0x622, 2000, 1),
            (Model::Aquaero6, 3, 1, 2, 0x622, 2860, 1200),
            (Model::Aquaero5, 1, 4, 15, 0x708, 8440, 7800),
            (Model::Aquaero6, 1, 4, 15, 0x708, 9960, 10_000),
        ] {
            for (offset, edit, value) in [
                (
                    temperature,
                    Settings::with_fan_point_temperature as fn(&Settings, _, _, _, _, _) -> _,
                    degrees,
                ),
                (temperature + 32, Settings::with_fan_point, power),
            ] {
                let after = edit(&before, model, output, curve, point, value).unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                crate::checksum::assert_report(
                    after.as_report(),
                    &expected,
                    format_args!("curve {curve}, point {point}, offset {offset:#x}"),
                );
                assert_eq!(
                    edit(&after, model, output, curve, point, before.word(offset)).as_ref(),
                    Ok(&before)
                );
            }
        }
    }

    #[test]
    fn the_first_point_output_and_undo_change_only_its_word_up_to_point_2() {
        for model in [Model::Aquaero5, Model::Aquaero6] {
            let mut bytes = fan_curve_report();
            for base in [0x61C, 0x660, 0x6A4, 0x6E8] {
                bytes[base + 2..base + 4].copy_from_slice(&2400u16.to_be_bytes());
                bytes[base + 36..base + 38].copy_from_slice(&300u16.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            for (output, curve, offset, value) in [
                (3, 1, 0x640, 1),
                (3, 1, 0x640, 299),
                (3, 1, 0x640, 600),
                (1, 4, 0x70C, 301),
            ] {
                let after = before
                    .with_fan_point(model, output, curve, 1, value)
                    .unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                assert_eq!(after.as_report(), expected.as_slice());
                assert_eq!(
                    after.with_fan_point(model, output, curve, 1, 300),
                    Ok(before.clone())
                );
            }
            for value in [0, 601, u16::MAX] {
                assert_eq!(
                    before.with_fan_point(model, 3, 1, 1, value),
                    Err(SettingsError::PointPower)
                );
            }
            assert_eq!(
                before.with_fan_point(model, 3, 1, 1, 300),
                Err(SettingsError::PointUnchanged)
            );

            bytes[0x244..0x246].copy_from_slice(&[0, 0x58]);
            let outputs = [false, false, true, true];
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                before.with_fan_point(model, 3, 1, 1, 450),
                Err(SettingsError::CurveAssignment)
            );
            let after = before.with_shared_point(model, outputs, 1, 1, 450).unwrap();
            let mut expected = bytes.clone();
            expected[0x640..0x642].copy_from_slice(&450u16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
            assert_eq!(
                after.with_shared_point(model, outputs, 1, 1, 300),
                Ok(before)
            );
            bytes[0x61E..0x620].copy_from_slice(&2401u16.to_be_bytes());
            let high_start = Settings::from_report(&bytes).unwrap();
            for value in [299, 301] {
                assert_eq!(
                    high_start.with_shared_point(model, outputs, 1, 1, value),
                    Err(SettingsError::FirstPointStart)
                );
            }
            assert!(
                high_start
                    .with_shared_point(model, outputs, 1, 2, 601)
                    .is_ok()
            );
        }
    }

    #[test]
    fn the_last_point_moves_between_28_and_100_degrees_and_back_at_full_output() {
        for model in [Model::Aquaero5, Model::Aquaero6] {
            for (curve, offset) in (1u16..=4).zip([0x63E, 0x682, 0x6C6, 0x70A]) {
                let mut bytes = fan_curve_report();
                for base in [0x61C, 0x660, 0x6A4, 0x6E8] {
                    bytes[base + 2..base + 4].copy_from_slice(&2799u16.to_be_bytes());
                    for i in 0..15 {
                        let at = base + 4 + 2 * i;
                        bytes[at..at + 2].copy_from_slice(&(2200 + 40 * i as u16).to_be_bytes());
                    }
                }
                let id = (0x57 + curve).to_be_bytes();
                bytes[0x258..0x25A].copy_from_slice(&id);
                bytes[0x26C..0x26E].fill(0xff);
                let outputs = [false, true, false, true];
                for shared in [false, true] {
                    bytes[0x230..0x232].copy_from_slice(if shared { &id } else { &[0xff; 2] });
                    let before = Settings::from_report(&bytes).unwrap();
                    let edit = |settings: &Settings, value| {
                        if shared {
                            settings.with_shared_point_temperature(model, outputs, curve, 16, value)
                        } else {
                            settings.with_fan_point_temperature(model, 3, curve, 16, value)
                        }
                    };
                    let mut aquabus = bytes.clone();
                    aquabus[0x26C..0x26E].copy_from_slice(&id);
                    assert!(edit(&Settings::from_report(&aquabus).unwrap(), 2800).is_err());
                    let after = edit(&before, 2800).unwrap();
                    let mut expected = bytes.clone();
                    expected[offset..offset + 2].copy_from_slice(&[0x0A, 0xF0]);
                    assert_eq!(after.as_report(), expected.as_slice());
                    assert_eq!(edit(&after, 10_000), Ok(before));
                }
            }
        }
    }

    #[test]
    fn the_last_temperature_requires_room_for_undo_above_start_and_point_15() {
        let model = Model::Aquaero5;
        let outputs = [false, true, false, true];
        for (start, previous, old, power, low) in [
            (0u16, 2759u16, 2800u16, 10_000u16, Some(2800)),
            (0, 2759, 2799, 10_000, None),
            (0, 2761, 2800, 10_000, None),
            (0, 2761, 2801, 10_000, Some(2801)),
            (2800, 2759, 2800, 10_000, None),
            (2801, 2759, 2800, 10_000, None),
            (2800, 2759, 2801, 10_000, Some(2801)),
            (0, 2759, 2800, 9999, None),
            (0, 2759, 2800, 10_001, None),
            (0, 9959, 10_000, 10_000, Some(9999)),
            (0, 9960, 10_000, 10_000, None),
            (9999, 2759, 10_000, 10_000, None),
            (0, 2759, 10_001, 10_000, None),
            (0, 2759, 0x7fff, 10_000, None),
        ] {
            let mut bytes = fan_curve_report();
            for i in 0..14 {
                let at = 0x620 + 2 * i;
                bytes[at..at + 2].copy_from_slice(&(2000 + 50 * i as u16).to_be_bytes());
            }
            for (at, word) in [
                (0x61E, start),
                (0x63C, previous),
                (0x63E, old),
                (0x65E, power),
            ] {
                bytes[at..at + 2].copy_from_slice(&word.to_be_bytes());
            }
            let single = Settings::from_report(&bytes).unwrap();
            let curve = single.controls().unwrap().curves[0];
            assert_eq!(
                curve.point_temperature_range(16).ok(),
                low.map(|min| (min, 10_000))
            );
            bytes[0x231] = 0x58;
            let shared = Settings::from_report(&bytes).unwrap();
            assert!(single.with_fan_point(model, 3, 1, 16, 9999).is_err());
            assert!(
                shared
                    .with_shared_point(model, outputs, 1, 16, 9999)
                    .is_err()
            );
            for value in [2799, 2800, 2801, 2802, 9998, 9999, 10_000, 10_001, u16::MAX] {
                let allowed =
                    low.is_some_and(|min| (min..=10_000).contains(&value) && value != old);
                assert_eq!(
                    single
                        .with_fan_point_temperature(model, 3, 1, 16, value)
                        .is_ok(),
                    allowed
                );
                assert_eq!(
                    shared
                        .with_shared_point_temperature(model, outputs, 1, 16, value)
                        .is_ok(),
                    allowed
                );
            }
        }
    }

    #[test]
    fn shared_curve_edits_and_undo_change_only_the_numbered_word_among_identical_curves() {
        for (model, outputs, curve, point, temperature) in [
            (Model::Aquaero5, [true, false, false, true], 1u16, 2, 0x622),
            (Model::Aquaero6, [true; 4], 2, 7, 0x670),
            (Model::Aquaero5, [false, true, true, true], 3, 8, 0x6B6),
            (Model::Aquaero6, [false, true, true, false], 4, 15, 0x708),
        ] {
            let mut bytes = fan_curve_report();
            bytes[0x26C..0x26E].fill(0xff);
            for (i, selected) in outputs.into_iter().enumerate() {
                bytes[0x21B + 20 * i] = if !selected {
                    MODE_SPEED
                } else if model.can_pwm(i) {
                    MODE_PWM
                } else {
                    MODE_POWER
                };
                let at = 0x21C + 20 * i;
                let id = if selected { 0x57 + curve } else { 0xffff };
                bytes[at..at + 2].copy_from_slice(&id.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            for (offset, edit, gap) in [
                (
                    temperature,
                    Settings::with_shared_point_temperature as fn(&Settings, _, _, _, _, _) -> _,
                    40,
                ),
                (temperature + 32, Settings::with_shared_point, 0),
            ] {
                let value = before.word(offset + 2) - gap;
                let after = edit(&before, model, outputs, curve, point, value).unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                crate::checksum::assert_report(
                    after.as_report(),
                    &expected,
                    format_args!("curve {curve}, point {point}, offset {offset:#x}"),
                );
                assert_eq!(
                    edit(&after, model, outputs, curve, point, before.word(offset)).as_ref(),
                    Ok(&before)
                );
            }
        }
    }

    #[test]
    fn a_curve_start_changes_only_its_own_word_and_returns_exactly() {
        let model = Model::Aquaero6;
        for (outputs, slots) in [
            (vec![1], vec![]),
            (vec![0, 3], vec![]),
            (vec![2], vec![0, 7]),
            (vec![], vec![4]),
        ] {
            for curve in 1..=4u16 {
                let mut bytes = fan_curve_report();
                for i in 0..12 {
                    bytes[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
                }
                for i in outputs.iter().copied().chain(slots.iter().map(|i| i + 4)) {
                    bytes[0x21B + 20 * i] = if i < 4 { MODE_PWM } else { MODE_POWER };
                    bytes[0x210 + 20 * i..0x214 + 20 * i].copy_from_slice(&[0, 0, 0x27, 0x10]);
                    bytes[0x21C + 20 * i..0x21E + 20 * i]
                        .copy_from_slice(&(0x57 + curve).to_be_bytes());
                }
                let before = Settings::from_report(&bytes).unwrap();
                let group = Group {
                    outputs: std::array::from_fn(|i| outputs.contains(&i)),
                    aquabus: std::array::from_fn(|i| slots.contains(&i)),
                };
                let offset = 0x61E + 68 * usize::from(curve - 1);
                for start in [1900, 1999, 9999] {
                    let after = before.with_curve_start(model, group, curve, start).unwrap();
                    let mut expected = bytes.clone();
                    expected[offset..offset + 2].copy_from_slice(&start.to_be_bytes());
                    assert_eq!(after.as_report(), expected);
                    assert_eq!(
                        after.with_curve_start(model, group, curve, 10_000),
                        Ok(before.clone())
                    );
                }
                for (start, error) in [
                    (10_000, SettingsError::StartUnchanged),
                    (-1, SettingsError::StartValue),
                    (1899, SettingsError::StartValue),
                    (10_001, SettingsError::StartValue),
                    (0x7fff, SettingsError::StartValue),
                ] {
                    assert_eq!(
                        before.with_curve_start(model, group, curve, start),
                        Err(error)
                    );
                }
                let mut early = bytes.clone();
                early[offset..offset + 2].copy_from_slice(&1899i16.to_be_bytes());
                assert_eq!(
                    Settings::from_report(&early)
                        .unwrap()
                        .with_curve_start(model, group, curve, 2000),
                    Err(SettingsError::StartOutside)
                );
                for source in [0x18u16, 0x19] {
                    let mut on_virtual = bytes.clone();
                    on_virtual[offset - 2..offset].copy_from_slice(&source.to_be_bytes());
                    assert_eq!(
                        Settings::from_report(&on_virtual)
                            .unwrap()
                            .with_curve_start(model, group, curve, 2000),
                        Err(SettingsError::StartVirtual)
                    );
                }
                for wrong in [
                    Group {
                        outputs: group.outputs.map(|used| !used),
                        ..group
                    },
                    Group {
                        aquabus: group.aquabus.map(|used| !used),
                        ..group
                    },
                    Group::local([false; OUTPUT_COUNT]),
                ] {
                    assert!(before.with_curve_start(model, wrong, curve, 2000).is_err());
                }
                for other in [0, curve % 4 + 1, 5] {
                    assert!(before.with_curve_start(model, group, other, 2000).is_err());
                }
            }
        }
    }

    #[test]
    fn shared_points_require_the_exact_local_fans_and_reversible_values() {
        let model = Model::Aquaero5;
        let mut bytes = fan_curve_report();
        let refuse_group = |settings: &Settings, selected, curve| {
            assert_eq!(
                settings.with_shared_point(model, selected, curve, 2, 601),
                Err(SettingsError::SharedCurveAssignment)
            );
            assert_eq!(
                settings.with_shared_point_temperature(model, selected, curve, 2, 2401),
                Err(SettingsError::SharedCurveAssignment)
            );
        };
        refuse_group(
            &Settings::from_report(&bytes).unwrap(),
            [false, false, false, true],
            1,
        );
        bytes[0x231] = 0x58;
        let pair = Settings::from_report(&bytes).unwrap();
        let outputs = [false, true, false, true];
        for (selected, curve) in [
            ([false; 4], 1),
            ([false, true, true, false], 1),
            ([false, true, true, true], 1),
            (outputs, 0),
            (outputs, 4),
            (outputs, 5),
        ] {
            refuse_group(&pair, selected, curve);
        }
        assert_eq!(
            pair.with_fan_point(model, 1, 1, 2, 601),
            Err(SettingsError::CurveAssignment)
        );
        assert_eq!(
            pair.with_fan_point_temperature(model, 1, 1, 2, 2401),
            Err(SettingsError::CurveAssignment)
        );
        for (point, power, temperature) in [
            (1, 1, 2000),
            (2, 0, 1999),
            (2, 600, 2400),
            (2, 1201, 2861),
            (16, 9999, 9900),
        ] {
            assert!(
                pair.with_shared_point(model, outputs, 1, point, power)
                    .is_err()
            );
            assert!(
                pair.with_shared_point_temperature(model, outputs, 1, point, temperature)
                    .is_err()
            );
        }
        let refuse = |bytes: &[u8]| {
            let settings = Settings::from_report(bytes).unwrap();
            assert!(
                settings
                    .with_shared_point(model, outputs, 1, 2, 601)
                    .is_err()
            );
            assert!(
                settings
                    .with_shared_point_temperature(model, outputs, 1, 2, 2401)
                    .is_err()
            );
        };
        for (offset, word) in [
            (0x244, 0x58u16),
            (0x2F8, 0x58),
            (0x244, 0x7F),
            (0x2F8, 0x7F),
            (0x224, 10_000),
            (0x24E, 10_001),
            (0x61C, 0x0C),
            (0x61E, 0x7FFF),
            (0x642, 0),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            refuse(&altered);
        }
        for (offset, mode) in [
            (0x22F, MODE_SPEED),
            (0x257, MODE_SPEED),
            (0x22F, MODE_PWM),
            (0x243, 3),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            refuse(&altered);
        }
    }

    #[test]
    fn a_temperature_change_leaves_room_for_undo_without_touching_or_crossing_start() {
        let model = Model::Aquaero6;
        let settings = Settings::from_report(&fan_curve_report()).unwrap();
        for (point, value) in [
            (2, 1999),
            (2, 2400),
            (2, 2861),
            (15, 8439),
            (15, 9961),
            (15, 10_001),
            (15, u16::MAX),
        ] {
            assert!(
                settings
                    .with_fan_point_temperature(model, 3, 1, point, value)
                    .is_err()
            );
        }
        for (start, left, old, right, range) in [
            (2400u16, 1900u16, 2400u16, 2900u16, None),
            (2300, 1900, 2400, 2900, Some((2301, 2860))),
            (2500, 1900, 2400, 2900, Some((2000, 2499))),
            (0, 1900, 1999, 2900, None),
            (0, 2361, 2400, 2900, None),
            (0, 1900, 2400, 2439, None),
            (0, 2360, 2400, 2440, None),
            (0, 2360, 2400, 2441, Some((2400, 2401))),
        ] {
            let mut bytes = fan_curve_report();
            for (at, value) in [(0x61E, start), (0x620, left), (0x622, old), (0x624, right)] {
                bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            let curve = before.controls().unwrap().curves[0];
            assert_eq!(curve.point_temperature_range(2).ok(), range);
            bytes[0x231] = 0x58;
            let pair = Settings::from_report(&bytes).unwrap();
            let outputs = [false, true, false, true];
            for value in [2200, 2300, 2301, 2401, 2499, 2500, 2600] {
                let after = before.with_fan_point_temperature(model, 3, 1, 2, value);
                let shared = pair.with_shared_point_temperature(model, outputs, 1, 2, value);
                assert_eq!(shared.is_ok(), after.is_ok());
                assert_eq!(
                    after.is_ok(),
                    range.is_some_and(|(min, max)| (min..=max).contains(&value))
                );
                if let Ok(after) = after {
                    assert_eq!(
                        after.with_fan_point_temperature(model, 3, 1, 2, old),
                        Ok(before.clone())
                    );
                }
            }
            assert!(before.with_fan_point(model, 3, 1, 2, 601).is_ok());
        }
    }

    #[test]
    fn a_point_change_for_one_local_fan_requires_a_valid_curve_and_assignment() {
        let bytes = fan_curve_report();
        let settings = Settings::from_report(&bytes).unwrap();
        let model = Model::Aquaero5;
        for (output, curve) in [
            (4, 1),
            (usize::MAX, 1),
            (1, 1),
            (3, 0),
            (3, 5),
            (3, u16::MAX),
        ] {
            assert_eq!(
                settings.with_fan_point(model, output, curve, 2, 601),
                Err(SettingsError::CurveAssignment)
            );
            assert_eq!(
                settings.with_fan_point_temperature(model, output, curve, 2, 2401),
                Err(SettingsError::CurveAssignment)
            );
        }
        for point in [0, 16, 17, u16::MAX] {
            assert_eq!(
                settings.with_fan_point(model, 3, 1, point, 601),
                Err(SettingsError::PointNumber)
            );
        }
        for point in [0, 1, 17, u16::MAX] {
            assert_eq!(
                settings.with_fan_point_temperature(model, 3, 1, point, 2401),
                Err(SettingsError::PointTemperatureNumber)
            );
        }
        for (point, value) in [
            (1, 1),
            (1, 600),
            (2, 0),
            (2, 1201),
            (3, 599),
            (15, 10_001),
            (15, u16::MAX),
        ] {
            assert_eq!(
                settings.with_fan_point(model, 3, 1, point, value),
                Err(SettingsError::PointPower)
            );
        }
        assert_eq!(
            settings.with_fan_point(model, 3, 1, 2, 600),
            Err(SettingsError::PointUnchanged)
        );
        for (offset, word) in [
            (0x001, 1013u16),
            (0x21C, 0x58),
            (0x2F8, 0x58),
            (0x2F8, 0x7F),
            (0x258, 0xFFFF),
            (0x24C, 10_000),
            (0x24E, 10_001),
            (0x61C, 0x0F),
            (0x61C, 0x1A),
            (0x61E, 0x7FFF),
            (0x61E, 10_001),
            (0x61E, 0xFFFF),
            (0x620, 0xFFFF),
            (0x622, 0),
            (0x63E, 8399),
            (0x63E, 10_001),
            (0x63E, 0x7FFF),
            (0x642, 0),
            (0x65E, 8399),
            (0x65E, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_point(model, 3, 1, 2, 601).is_err());
            assert!(
                settings
                    .with_fan_point_temperature(model, 3, 1, 2, 2401)
                    .is_err()
            );
        }
        for (offset, mode) in [(0x257, MODE_SPEED), (0x243, 3), (0x22F, MODE_PWM)] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_point(model, 3, 1, 2, 601).is_err());
            assert!(
                settings
                    .with_fan_point_temperature(model, 3, 1, 2, 2401)
                    .is_err()
            );
        }
    }
}
