use coldplate_proto::aquaero::{AQUABUS_FAN_COUNT, OUTPUT_COUNT, SettingsError};
use serde::{Deserialize, Serialize};

use super::{Control, Snapshot};
use crate::i18n::tr;

pub type Followers = ([bool; OUTPUT_COUNT], [bool; AQUABUS_FAN_COUNT]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct BusFan {
    pub mode: u8,
    pub min_power: u16,
    pub max_power: u16,
}

impl From<coldplate_proto::aquaero::BusFan> for BusFan {
    fn from(fan: coldplate_proto::aquaero::BusFan) -> Self {
        Self {
            mode: fan.mode,
            min_power: fan.min_power,
            max_power: fan.max_power,
        }
    }
}

impl BusFan {
    pub fn usable(self) -> bool {
        coldplate_proto::aquaero::BusFan {
            mode: self.mode,
            min_power: self.min_power,
            max_power: self.max_power,
        }
        .usable()
    }
}

pub fn idle((outputs, slots): Followers) -> bool {
    !outputs.contains(&true) && no_slots(&slots)
}

pub(super) fn no_slots(slots: &[bool; AQUABUS_FAN_COUNT]) -> bool {
    !slots.contains(&true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fans {
    One,
    Shared,
    Bus,
    Idle,
    Auto,
}

impl Fans {
    pub(super) fn of(shared: bool) -> Self {
        if shared { Self::Shared } else { Self::One }
    }

    pub(super) fn auto_if(shared: bool) -> Self {
        if shared { Self::Auto } else { Self::One }
    }

    pub(super) fn of_change(
        outputs: [bool; OUTPUT_COUNT],
        aquabus: [bool; AQUABUS_FAN_COUNT],
    ) -> Self {
        if aquabus.contains(&true) {
            Self::Bus
        } else if outputs.contains(&true) {
            Self::Shared
        } else {
            Self::Idle
        }
    }
}

pub(super) fn confirmed(aquabus: [bool; AQUABUS_FAN_COUNT], checked: bool) -> Result<(), String> {
    if aquabus.contains(&true) && !checked {
        return Err(tr(
            "Confirm that no listed aquabus slot drives a pump and that each may run lower.",
        ));
    }
    Ok(())
}

fn same(a: Control, b: Control) -> bool {
    match (a, b) {
        (Control::Curve { number: x, .. }, Control::Curve { number: y, .. })
        | (Control::Pid { number: x, .. }, Control::Pid { number: y, .. })
        | (Control::Preset { number: x, .. }, Control::Preset { number: y, .. }) => x == y,
        _ => false,
    }
}

impl Snapshot {
    pub fn aquabus_followers(&self, expected: Control) -> [bool; AQUABUS_FAN_COUNT] {
        let bus = self.controllers.as_ref().and_then(|bank| bank.aquabus);
        bus.map_or([false; AQUABUS_FAN_COUNT], |slots| {
            slots.map(|control| same(control, expected))
        })
    }

    pub(super) fn auto(&self, expected: Control) -> Fans {
        let outputs = self.outputs.map(|fan| same(fan.control, expected));
        Fans::of_change(outputs, self.aquabus_followers(expected))
    }

    pub(super) fn bus_group(&self, expected: Control) -> Result<Followers, String> {
        self.followers_of(
            expected,
            SettingsError::AquabusAssignment,
            0..=OUTPUT_COUNT,
            true,
        )
    }

    pub(super) fn check_slots(
        &self,
        slots: [bool; AQUABUS_FAN_COUNT],
        conflict: SettingsError,
    ) -> Result<(), String> {
        if !slots.contains(&true) {
            return Err(conflict.to_string());
        }
        let Some(fans) = self.controllers.as_ref().and_then(|bank| bank.aquabus_fans) else {
            return Err(tr(
                "Update the Coldplate service to change a controller that drives aquabus fan slots.",
            ));
        };
        if slots
            .iter()
            .zip(fans)
            .any(|(&used, fan)| used && !fan.usable())
        {
            return Err(SettingsError::AquabusSlot.to_string());
        }
        Ok(())
    }

    pub(super) fn follow(&mut self, (outputs, slots): Followers, control: Control) {
        for (fan, used) in self.outputs.iter_mut().zip(outputs) {
            if used {
                fan.control = control;
            }
        }
        if let Some(bus) = self
            .controllers
            .as_mut()
            .and_then(|bank| bank.aquabus.as_mut())
        {
            for (slot, used) in bus.iter_mut().zip(slots) {
                if used {
                    *slot = control;
                }
            }
        }
    }

    pub fn shared_preset_group(&self, preset: u16) -> Result<Followers, String> {
        self.group(self.preset_control(preset)?, Fans::Auto)
    }

    pub fn shared_target_group(&self, pid: u16) -> Result<Followers, String> {
        self.target_fans(pid, Fans::Auto)
    }

    pub fn shared_curve_group(&self, curve: u16) -> Result<Followers, String> {
        self.curve_fans(curve, Fans::Auto)
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use coldplate_proto::aquaero::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    fn report() -> [u8; SETTINGS_REPORT_LEN] {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let block = 0x20C + 20 * index;
            report[block + 6..block + 8].copy_from_slice(&10_000u16.to_be_bytes());
            report[block + 0x10..block + 0x12].fill(0xff);
        }
        for index in [0, 4, 5] {
            let block = 0x20C + 20 * index;
            report[block + 0x0F] = if index < OUTPUT_COUNT { 0 } else { 2 };
            report[block + 0x10..block + 0x12].copy_from_slice(&0x0047u16.to_be_bytes());
        }
        report[0x60c..0x610].copy_from_slice(&[0, 7, 0x0d, 0xac]);
        report
    }

    fn snapshot(report: &[u8]) -> (AquaeroStatus, Settings, Snapshot) {
        let settings = Settings::from_report(report).unwrap();
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 6000,
        };
        let mut state = Snapshot::read(status, &settings).unwrap();
        state.writable = true;
        state.temperatures = Some([Some(3100); 8]);
        (status, settings, state)
    }

    #[test]
    fn a_target_over_aquabus_slots_needs_every_follower_the_slot_check_and_usable_slots() {
        let (status, settings, mut state) = snapshot(&report());
        let outputs = [true, false, false, false];
        let aquabus = std::array::from_fn(|i| i < 2);
        assert_eq!(state.shared_target_group(8), Ok((outputs, aquabus)));
        let refusal =
            tr("Aquabus fan slots follow this controller too. Change it under Controllers.");
        assert_eq!(state.target_output(8), Err(refusal.clone()));
        assert_eq!(state.shared_target_outputs(8), Err(refusal));
        let change = SharedTargetChange {
            outputs,
            aquabus,
            pid: 8,
            hundredths: 3251,
        };
        let edit = SharedTargetEdit {
            review: 1,
            change,
            fans_only: true,
            slots_checked: true,
        };
        for mask in 0..(1 << (OUTPUT_COUNT + 3)) {
            let proposed = SharedTargetChange {
                outputs: std::array::from_fn(|i| mask & (1 << i) != 0),
                aquabus: std::array::from_fn(|i| i < 3 && mask & (1 << (OUTPUT_COUNT + i)) != 0),
                ..change
            };
            assert_eq!(
                state.check_shared_target_change(proposed).is_ok(),
                proposed == change
            );
        }
        let unchecked = SharedTargetEdit {
            slots_checked: false,
            ..edit
        };
        assert!(state.check_shared_target(unchecked).is_err());
        let mut older = state.clone();
        older.controllers.as_mut().unwrap().aquabus_fans = None;
        assert!(older.check_shared_target(edit).is_err());
        for (offset, value) in [(0x26b, 1), (0x26b, 3), (0x260, 0x28), (0x263, 0x11)] {
            let mut bad = report();
            bad[offset] = value;
            let (_, _, bad) = snapshot(&bad);
            assert_eq!(
                bad.check_shared_target(edit),
                Err(SettingsError::AquabusSlot.to_string())
            );
        }
        let original = state.clone();
        let undo = state.apply_shared_target(edit).unwrap();
        let written = settings
            .with_group_target(
                Model::Aquaero6,
                coldplate_proto::aquaero::Group { outputs, aquabus },
                8,
                3251,
            )
            .unwrap();
        let expected = Snapshot::read(status, &written).unwrap();
        assert_eq!(state.outputs, expected.outputs);
        assert_eq!(state.controllers, expected.controllers);
        assert_eq!(
            undo,
            SharedTargetChange {
                hundredths: 3500,
                ..change
            }
        );
        let restore = SharedTargetEdit {
            change: undo,
            ..edit
        };
        assert_eq!(state.apply_shared_target(restore), Ok(change));
        assert_eq!(state, original);
    }
}
