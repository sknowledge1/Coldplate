use coldplate_proto::aquaero::{
    CONTROLLER_CURVE, CONTROLLER_NONE, CONTROLLER_PID, CONTROLLER_PRESET, CONTROLLER_TWO_POINT,
    Model, OUTPUT_COUNT, SettingsError, TARGET_MAX, TARGET_MIN, TemperatureSource, is_preset,
    movable,
};
use serde::{Deserialize, Serialize};

use super::{Control, Mode, Snapshot, check_status};
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ControllerChange {
    pub output: u8,
    pub from: u16,
    pub to: u16,
}

impl ControllerChange {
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
pub struct ControllerEdit {
    pub review: u32,
    pub change: ControllerChange,
    pub fan_only: bool,
}

pub fn control_id(control: Control) -> u16 {
    match control {
        Control::Pid { number, .. } => CONTROLLER_PID + number - 1,
        Control::TwoPoint { number, .. } => CONTROLLER_TWO_POINT + number - 1,
        Control::Curve { number, .. } => CONTROLLER_CURVE + number - 1,
        Control::Preset { number, .. } => CONTROLLER_PRESET + number - 1,
        Control::None => CONTROLLER_NONE,
        Control::Unknown(id) => id,
    }
}

impl Snapshot {
    pub fn control_for(&self, id: u16) -> Option<Control> {
        let bank = self.controllers.as_deref()?;
        if !movable(id) {
            return None;
        }
        Some(if is_preset(id) {
            let number = id - CONTROLLER_PRESET + 1;
            Control::Preset {
                number,
                hundredths: bank.presets[usize::from(number - 1)],
            }
        } else if id >= CONTROLLER_CURVE {
            let number = id - CONTROLLER_CURVE + 1;
            let curve = bank.curves[usize::from(number - 1)];
            Control::Curve {
                number,
                source: curve.source,
                start: curve.start,
            }
        } else {
            let number = id - CONTROLLER_PID + 1;
            let pid = bank.targets[usize::from(number - 1)];
            Control::Pid {
                number,
                source: pid.source,
                target: pid.target,
            }
        })
    }

    pub fn followers(&self, id: u16) -> ([bool; OUTPUT_COUNT], Vec<u8>) {
        let local = self.outputs.map(|o| control_id(o.control) == id);
        let bus = self
            .controllers
            .as_deref()
            .and_then(|bank| bank.aquabus)
            .map(|slots| {
                (5..)
                    .zip(slots)
                    .filter(|(_, c)| control_id(*c) == id)
                    .map(|(slot, _)| slot)
                    .collect()
            })
            .unwrap_or_default();
        (local, bus)
    }

    pub fn check_controller_change(&self, change: ControllerChange) -> Result<(), String> {
        check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let Some(index) = usize::from(change.output)
            .checked_sub(1)
            .filter(|&i| i < OUTPUT_COUNT)
        else {
            return Err(tr("Choose an aquaero output from 1 to 4."));
        };
        let (from, to) = (change.from, change.to);
        if !movable(from) || !movable(to) || from == to || (is_preset(from) && is_preset(to)) {
            return Err(SettingsError::MoveDestination.to_string());
        }
        if control_id(self.outputs[index].control) != from {
            return Err(SettingsError::MoveAssignment.to_string());
        }
        let bus = self
            .controllers
            .as_deref()
            .and_then(|bank| bank.aquabus)
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let slots = self.outputs.iter().map(|o| o.control).chain(bus);
        for (slot, control) in slots.enumerate() {
            if matches!(control, Control::Unknown(_)) {
                return Err(SettingsError::UnknownAssignment.to_string());
            }
            let id = control_id(control);
            if slot >= OUTPUT_COUNT && (id == from || id == to) {
                return Err(SettingsError::MoveAssignment.to_string());
            }
        }
        let model = Model::from_hardware(self.status.hardware);
        if self.outputs.iter().enumerate().any(|(i, o)| match o.mode {
            Mode::Speed => i == index,
            Mode::Pwm => model.is_none_or(|m| !m.can_pwm(i)),
            Mode::Unknown(_) => true,
            Mode::Power => false,
        }) {
            return Err(SettingsError::PresetMode.to_string());
        }
        let fan = self.outputs[index];
        if fan.min_power >= fan.max_power || fan.max_power > 10_000 {
            return Err(SettingsError::PresetLimits.to_string());
        }
        if let Some(source) = self.destination_source(to)? {
            self.check_input(source)?;
        }
        Ok(())
    }

    pub fn destination_source(&self, to: u16) -> Result<Option<u16>, String> {
        let bank = self
            .controllers
            .as_deref()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        match self.control_for(to) {
            Some(Control::Pid { source, target, .. }) => {
                if !TemperatureSource::confirmed(source) {
                    return Err(SettingsError::TargetSource.to_string());
                }
                TemperatureSource::refuse_virtual(source).map_err(|e| e.to_string())?;
                if !target.is_some_and(|v| (TARGET_MIN..=TARGET_MAX).contains(&v)) {
                    return Err(SettingsError::TargetValue.to_string());
                }
                Ok(Some(source))
            }
            Some(Control::Curve { number, source, .. }) => {
                let curve = bank.curves[usize::from(number - 1)];
                coldplate_proto::aquaero::Curve {
                    source: curve.source,
                    start: curve.start,
                    points: curve.points.map(|p| coldplate_proto::aquaero::Point {
                        temperature: p.temperature,
                        power: p.power,
                    }),
                }
                .check_fan_curve()
                .and_then(|()| TemperatureSource::refuse_virtual(source))
                .map_err(|e| e.to_string())?;
                Ok(Some(source))
            }
            Some(Control::Preset { hundredths, .. }) if (1..=10_000).contains(&hundredths) => {
                Ok(None)
            }
            _ => Err(SettingsError::PresetValue.to_string()),
        }
    }

    pub fn controller_destinations(&self, output: u8) -> Vec<(u16, Control)> {
        let Some(from) = usize::from(output)
            .checked_sub(1)
            .and_then(|i| self.outputs.get(i))
            .map(|o| control_id(o.control))
        else {
            return Vec::new();
        };
        (CONTROLLER_PID..CONTROLLER_TWO_POINT)
            .chain(CONTROLLER_CURVE..CONTROLLER_PRESET)
            .chain(CONTROLLER_PRESET..CONTROLLER_PRESET + 32)
            .filter(|&to| {
                self.check_controller_change(ControllerChange { output, from, to })
                    .is_ok()
            })
            .filter_map(|to| Some((to, self.control_for(to)?)))
            .collect()
    }

    pub fn check_controller(&self, edit: ControllerEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that this output drives only a fan, no pump, and that it may run lower after the move.",
            ));
        }
        self.check_controller_change(edit.change)
    }

    pub fn apply_controller(&mut self, edit: ControllerEdit) -> Result<ControllerChange, String> {
        self.check_controller(edit)?;
        let change = edit.change;
        let control = self
            .control_for(change.to)
            .ok_or_else(|| SettingsError::MoveDestination.to_string())?;
        self.outputs[usize::from(change.output - 1)].control = control;
        Ok(change.inverse())
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::aquaero::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SOURCE_COUNT, STRUCTURE_VERSION, Settings,
    };

    use super::*;
    use crate::AquaeroStatus;

    fn snapshot(report: &[u8]) -> Snapshot {
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 6000,
        };
        let mut snapshot = Snapshot::read(status, &Settings::from_report(report).unwrap()).unwrap();
        snapshot.writable = true;
        snapshot.set_sources([Some(3000); SOURCE_COUNT]);
        snapshot
    }

    fn fan_report() -> [u8; SETTINGS_REPORT_LEN] {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let start = 0x21C + index * 20;
            report[start..start + 2].fill(0xff);
        }
        report[0x23a..0x23c].copy_from_slice(&10_000u16.to_be_bytes());
        report
    }

    #[test]
    fn moving_from_a_pid_with_an_unsupported_input_is_one_way() {
        let mut report = fan_report();
        report[0x244..0x246].copy_from_slice(&0x0041u16.to_be_bytes());
        report[0x564..0x566].copy_from_slice(&6000u16.to_be_bytes());
        let change = ControllerChange {
            output: 3,
            from: 0x41,
            to: 0x60,
        };
        for source in [11, 12] {
            report[0x5ac..0x5b0].copy_from_slice(&[0, source, 0x0d, 0xac]);
            let mut shown = snapshot(&report);
            let reversible = shown.destination_source(change.from).is_ok();
            assert_eq!(reversible, source == 11);
            let undo = shown
                .apply_controller(ControllerEdit {
                    review: 1,
                    change,
                    fan_only: true,
                })
                .unwrap();
            assert_eq!(shown.check_controller_change(undo).is_ok(), reversible);
        }
    }

    #[test]
    fn a_move_needs_the_fan_only_answer_a_source_reading_and_no_aquabus_follower() {
        let mut report = fan_report();
        report[0x244..0x246].copy_from_slice(&0x0060u16.to_be_bytes());
        report[0x564..0x566].copy_from_slice(&4000u16.to_be_bytes());
        report[0x5ac..0x5b0].copy_from_slice(&[0, 0x11, 0x0d, 0xac]);
        let mut shown = snapshot(&report);
        let change = ControllerChange {
            output: 3,
            from: 0x60,
            to: 0x41,
        };
        let edit = ControllerEdit {
            review: 1,
            change,
            fan_only: false,
        };
        let fan_only = ControllerEdit {
            fan_only: true,
            ..edit
        };
        assert!(shown.check_controller(edit).is_err());
        assert_eq!(shown.check_controller(fan_only), Ok(()));
        let ids: Vec<u16> = shown
            .controller_destinations(3)
            .iter()
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(ids, [0x41]);
        for source in 0x18..=0x1B {
            let mut on_virtual = report;
            on_virtual[0x5ad] = source;
            let on_virtual = snapshot(&on_virtual);
            assert!(on_virtual.check_controller(fan_only).is_err());
            assert!(on_virtual.controller_destinations(3).is_empty());
        }
        let mut sources = [Some(3000); SOURCE_COUNT];
        sources[0x11] = Some(i16::MAX);
        shown.set_sources(sources);
        assert!(shown.check_controller(fan_only).is_err());
        shown.set_sources([Some(3000); SOURCE_COUNT]);
        let mut moved = shown.clone();
        assert_eq!(moved.apply_controller(fan_only), Ok(change.inverse()));
        assert_eq!(control_id(moved.outputs[2].control), 0x41);
        assert_eq!(moved.check_controller_change(change.inverse()), Ok(()));
        for word in [0x0041u16, 0x0060] {
            report[0x26c..0x26e].copy_from_slice(&word.to_be_bytes());
            assert_eq!(
                snapshot(&report).check_controller(fan_only),
                Err(SettingsError::MoveAssignment.to_string())
            );
        }
    }
}
