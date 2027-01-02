use coldplate_proto::aquaero::{
    CONTROLLER_CURVE, CONTROLLER_NONE, CONTROLLER_PID, CONTROLLER_PRESET, CONTROLLER_TWO_POINT,
    FAN_COUNT, Model, NO_SOURCE, OUTPUT_COUNT, SettingsError, TARGET_MAX, TARGET_MIN,
    TemperatureSource, is_curve, is_preset, movable,
};
use serde::{Deserialize, Serialize};

use super::{Control, Mode, Snapshot, check_status};
use crate::i18n::tr;
use crate::{AQUAERO_CHANGES_SINCE, AQUAERO_CONTROLLER_SINCE, AQUAERO_FAN_MOVE_SINCE};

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
    /// What a fan that follows the controller `id` would be controlled by.
    pub fn controller(&self, id: u16) -> Control {
        if id == CONTROLLER_NONE {
            return Control::None;
        }
        let two_point = id.checked_sub(CONTROLLER_TWO_POINT).and_then(|index| {
            let sources = &self.controllers.as_ref()?.two_point;
            let source = *sources.get(usize::from(index))?;
            Some(Control::TwoPoint {
                number: index + 1,
                source,
            })
        });
        two_point
            .or_else(|| self.control_for(id))
            .unwrap_or(Control::Unknown(id))
    }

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

    pub fn fan_control(&self, fan: u8) -> Option<Control> {
        let index = usize::from(fan).checked_sub(1)?;
        match index.checked_sub(OUTPUT_COUNT) {
            None => Some(self.outputs[index].control),
            Some(slot) => self.controllers.as_ref()?.aquabus?.get(slot).copied(),
        }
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
            .filter(|&i| i < FAN_COUNT)
        else {
            return Err(tr("Choose an aquaero fan from 1 to 12."));
        };
        let (from, to) = (change.from, change.to);
        if !movable(from) || !movable(to) || from == to || (is_preset(from) && is_preset(to)) {
            return Err(SettingsError::MoveDestination.to_string());
        }
        if self.fan_control(change.output).map(control_id) != Some(from) {
            return Err(SettingsError::MoveAssignment.to_string());
        }
        let by_curve = is_curve(to) || self.previous_controller == Some(change);
        if index >= OUTPUT_COUNT && !by_curve {
            return Err(SettingsError::MoveSlot.to_string());
        }
        let bus = self
            .controllers
            .as_deref()
            .and_then(|bank| bank.aquabus)
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let slots = self.outputs.iter().map(|o| o.control).chain(bus);
        for (slot, control) in slots.enumerate() {
            if matches!(control, Control::Unknown(id) if !self.knows_controller(id)) {
                return Err(SettingsError::UnknownAssignment.to_string());
            }
            let id = control_id(control);
            if slot >= OUTPUT_COUNT && !by_curve && (id == from || id == to) {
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
        if let Some(fan) = self.outputs.get(index) {
            if fan.min_power >= fan.max_power || fan.max_power > 10_000 {
                return Err(SettingsError::PresetLimits.to_string());
            }
        } else {
            let moving = std::array::from_fn(|slot| slot + OUTPUT_COUNT == index);
            self.check_slots(moving, SettingsError::MoveSlot)?;
        }
        if let Some(source) = self.destination_source(to)? {
            self.check_input(source)?;
        }
        Ok(())
    }

    pub fn move_since(&self, change: ControllerChange) -> u32 {
        if let Some(Control::Pid { source, .. } | Control::Curve { source, .. }) =
            self.control_for(change.to)
            && source == NO_SOURCE
        {
            return AQUAERO_CHANGES_SINCE;
        }
        let slots = [change.from, change.to].map(|id| self.followers(id).1);
        let on_virtual = matches!(self.control_for(change.to), Some(Control::Curve { source, .. })
            if TemperatureSource::refuse_virtual(source).is_err());
        if on_virtual || slots.iter().any(|slots| !slots.is_empty()) {
            AQUAERO_FAN_MOVE_SINCE
        } else {
            AQUAERO_CONTROLLER_SINCE
        }
    }

    pub fn destination_source(&self, to: u16) -> Result<Option<u16>, String> {
        let bank = self
            .controllers
            .as_deref()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        match self.control_for(to) {
            Some(Control::Pid { source, target, .. }) => {
                if !self.may_follow(source) {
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
                .check_fan_curve(check_status(self.status)?)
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
        let Some(from) = self.fan_control(output).map(control_id) else {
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
        let index = usize::from(change.output - 1);
        let fan = std::array::from_fn(|i| i == index);
        let slot = std::array::from_fn(|i| i + OUTPUT_COUNT == index);
        self.follow((fan, slot), control);
        Ok(change.inverse())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use coldplate_proto::aquaero::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SOURCE_COUNT, STRUCTURE_VERSION, Settings,
    };

    use super::super::{
        PointField, SharedPointChange, SharedPointEdit, StartChange, StartEdit, idle,
    };
    use super::*;
    use crate::AquaeroStatus;

    pub(in crate::aquaero) fn snapshot(report: &[u8]) -> Snapshot {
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

    #[test]
    fn every_controller_a_fan_can_follow_is_known() {
        let snapshot = snapshot(&fan_report());
        for id in CONTROLLER_PID..coldplate_proto::aquaero::CONTROLLER_END {
            let control = snapshot.controller(id);
            assert!(!matches!(control, Control::Unknown(_)), "{id:#x}");
            assert_eq!(control_id(control), id);
        }
        let bank = snapshot.controllers.as_ref().unwrap();
        let last = Control::TwoPoint {
            number: 16,
            source: bank.two_point[15],
        };
        assert_eq!(snapshot.controller(CONTROLLER_TWO_POINT + 15), last);
        assert_eq!(snapshot.controller(CONTROLLER_NONE), Control::None);
    }

    pub(in crate::aquaero) fn fan_report() -> [u8; SETTINGS_REPORT_LEN] {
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
    fn a_fan_moves_to_a_controller_without_a_source_and_only_a_newer_service_does_it() {
        let mut report = fan_report();
        report[0x244..0x246].copy_from_slice(&CONTROLLER_PRESET.to_be_bytes());
        report[0x55c..0x55e].copy_from_slice(&6000u16.to_be_bytes());
        for source in [NO_SOURCE, 0x0B] {
            report[0x5ac..0x5ae].copy_from_slice(&source.to_be_bytes());
            report[0x5ae..0x5b0].copy_from_slice(&3500u16.to_be_bytes());
            let mut shown = snapshot(&report);
            let original = shown.clone();
            let change = ControllerChange {
                output: 3,
                from: CONTROLLER_PRESET,
                to: CONTROLLER_PID + 1,
            };
            let newer = shown.move_since(change) == AQUAERO_CHANGES_SINCE;
            assert_eq!(newer, source == NO_SOURCE);
            let edit = ControllerEdit {
                review: 1,
                change,
                fan_only: true,
            };
            let undo = shown.apply_controller(edit).unwrap();
            shown
                .apply_controller(ControllerEdit {
                    change: undo,
                    ..edit
                })
                .unwrap();
            assert_eq!(shown, original);
        }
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

    fn curve_report() -> [u8; SETTINGS_REPORT_LEN] {
        let mut report = fan_report();
        for (at, word) in [
            (0x244, 0x40u16),
            (0x59c, 0x10),
            (0x59e, 3500),
            (0x262, 10_000),
            (0x26c, 0x59),
            (0x276, 10_000),
            (0x280, 0x59),
        ] {
            report[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
        for (curve, source) in [(0x660, 0x15u16), (0x6a4, 0x12)] {
            report[curve..curve + 2].copy_from_slice(&source.to_be_bytes());
            report[curve + 2..curve + 4].copy_from_slice(&2500u16.to_be_bytes());
            for i in 0..16u16 {
                let at = curve + 4 + 2 * usize::from(i);
                report[at..at + 2].copy_from_slice(&(2000 + 400 * i).to_be_bytes());
                report[at + 32..at + 34].copy_from_slice(&(1000 + 600 * i).to_be_bytes());
            }
        }
        report
    }

    #[test]
    fn an_aquabus_fan_moves_only_to_a_curve_and_its_way_back_is_the_last_change() {
        let shown = snapshot(&curve_report());
        let ids = |shown: &Snapshot, fan| {
            let found = shown.controller_destinations(fan);
            found.into_iter().map(|(id, _)| id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&shown, 5), [0x5a]);
        assert_eq!(ids(&shown, 3), [0x59, 0x5a]);
        assert!(ids(&shown, 7).is_empty());
        for fan in [0, 13] {
            assert!(ids(&shown, fan).is_empty());
        }
        for (output, from) in [(5, 0x59), (3, 0x40)] {
            let change = ControllerChange {
                output,
                from,
                to: 0x5a,
            };
            let edit = ControllerEdit {
                review: 1,
                change,
                fan_only: true,
            };
            assert_eq!(
                shown.move_since(change),
                if output == 5 {
                    AQUAERO_FAN_MOVE_SINCE
                } else {
                    AQUAERO_CONTROLLER_SINCE
                }
            );
            let mut moved = shown.clone();
            let undo = moved.apply_controller(edit).unwrap();
            assert_eq!(moved.fan_control(6), shown.fan_control(6));
            assert_eq!(moved.fan_control(output), shown.control_for(0x5a));
            moved.previous_controller = Some(undo);
            let back = ControllerEdit {
                change: undo,
                ..edit
            };
            assert_eq!(moved.apply_controller(back), Ok(change));
            moved.previous_controller = None;
            assert_eq!(moved, shown);
            let mut silent = shown.clone();
            let mut sources = [Some(3000); SOURCE_COUNT];
            sources[0x12] = None;
            silent.set_sources(sources);
            assert_eq!(
                silent.check_controller(edit),
                Err(SettingsError::TargetMissing.to_string())
            );
        }
        let mut on_pid = curve_report();
        on_pid[0x26c..0x26e].copy_from_slice(&[0, 0x40]);
        let mut on_pid = snapshot(&on_pid);
        let to_pid = ControllerChange {
            output: 6,
            from: 0x59,
            to: 0x40,
        };
        assert_eq!(
            on_pid.check_controller_change(to_pid),
            Err(SettingsError::MoveSlot.to_string())
        );
        on_pid.previous_controller = Some(to_pid);
        assert_eq!(on_pid.check_controller_change(to_pid), Ok(()));
    }

    #[test]
    fn a_curve_no_fan_uses_needs_neither_a_reading_nor_a_source() {
        let mut report = curve_report();
        for source in [0x12u16, 0x18, 0xffff] {
            report[0x6a4..0x6a6].copy_from_slice(&source.to_be_bytes());
            let mut shown = snapshot(&report);
            shown.set_sources([None; SOURCE_COUNT]);
            let (outputs, aquabus) = shown.shared_curve_group(3).unwrap();
            assert!(idle((outputs, aquabus)));
            let point = SharedPointEdit {
                review: 1,
                change: SharedPointChange {
                    outputs,
                    aquabus,
                    curve: 3,
                    point: 8,
                    hundredths: 5300,
                },
                fans_only: true,
                slots_checked: false,
            };
            let start = StartEdit {
                review: 1,
                change: StartChange {
                    outputs,
                    aquabus,
                    curve: 3,
                    hundredths: 2400,
                },
                fans_only: true,
                slots_checked: false,
            };
            let original = shown.clone();
            let undo = shown.apply_shared_point(PointField::Output, point).unwrap();
            assert_eq!(undo.hundredths, 5200);
            assert!(shown.matches_shared_point(
                PointField::Output,
                point.change,
                source,
                Some(2500)
            ));
            shown
                .apply_shared_point(
                    PointField::Output,
                    SharedPointEdit {
                        change: undo,
                        ..point
                    },
                )
                .unwrap();
            let undo = shown.apply_start(start).unwrap();
            assert!(shown.matches_start(start.change, source));
            shown
                .apply_start(StartEdit {
                    change: undo,
                    ..start
                })
                .unwrap();
            assert_eq!(shown, original);
            let used = SharedPointChange {
                curve: 2,
                ..point.change
            };
            assert!(
                shown
                    .check_shared_point_change(PointField::Output, used)
                    .is_err()
            );
            assert!(shown.shared_target_group(1).is_err());
            assert!(shown.shared_target_group(2).is_err());
        }
    }
}
