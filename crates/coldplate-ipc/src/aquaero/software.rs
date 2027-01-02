use coldplate_proto::aquaero::{self, LedColour, Model, SettingsError};
use serde::{Deserialize, Serialize};

use super::{Control, Snapshot, check_status};
use crate::i18n::{tr, trf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Software {
    pub state: u8,
    pub fallback: Option<i16>,
    pub timeout: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoftwareUsers {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub virtual_sensors: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controllers: Vec<Control>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unclear: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SoftwareChange {
    pub sensor: u8,
    pub fallback: i16,
    pub timeout: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SoftwareEdit {
    pub review: u32,
    pub change: SoftwareChange,
    pub outputs_checked: bool,
}

impl From<Software> for aquaero::Software {
    fn from(sensor: Software) -> Self {
        Self {
            state: sensor.state,
            fallback: sensor.fallback,
            timeout: sensor.timeout,
        }
    }
}

impl Snapshot {
    pub fn software_sensor(&self, sensor: u8) -> Option<Software> {
        let index = usize::from(sensor).checked_sub(1)?;
        self.controllers.as_ref()?.software.get(index).copied()
    }

    pub fn editable_software(&self, sensor: u8) -> Result<Software, String> {
        let model = check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let stored = self
            .software_sensor(sensor)
            .ok_or_else(|| SettingsError::SoftwareNumber.to_string())?;
        aquaero::Software::from(stored)
            .check(model)
            .map_err(|e| e.to_string())?;
        Ok(stored)
    }

    pub fn check_software_change(&self, change: SoftwareChange) -> Result<(), String> {
        let model = check_status(self.status)?;
        let stored = aquaero::Software::from(self.editable_software(change.sensor)?);
        stored
            .changed(model, change.fallback, change.timeout)
            .and_then(|_| {
                if self.previous_software == Some(change) {
                    return Ok(());
                }
                stored.check_new_timeout(model, change.timeout)
            })
            .map_err(|e| e.to_string())
    }

    pub fn check_software(&self, edit: SoftwareEdit) -> Result<(), String> {
        if !edit.outputs_checked {
            return Err(tr(
                "Confirm that you have checked every output this sensor can affect.",
            ));
        }
        self.check_software_change(edit.change)
    }

    pub fn apply_software(&mut self, edit: SoftwareEdit) -> Result<SoftwareChange, String> {
        self.check_software(edit)?;
        let change = edit.change;
        let missing = || SettingsError::SoftwareNumber.to_string();
        let stored = self
            .controllers
            .as_mut()
            .and_then(|bank| bank.software.get_mut(usize::from(change.sensor) - 1))
            .ok_or_else(missing)?;
        let undo = SoftwareChange {
            fallback: stored.fallback.ok_or_else(missing)?,
            timeout: stored.timeout,
            ..change
        };
        stored.fallback = Some(change.fallback);
        stored.timeout = change.timeout;
        Ok(undo)
    }
}

pub fn software_state_name(state: u8, model: Option<Model>) -> String {
    match (state, model) {
        (1, _) => tr("Enabled (0x01)"),
        (0, Some(Model::Aquaero6)) => tr("Disabled (0x00)"),
        _ => trf("Unknown state ({0})", &[&format!("{state:#04x}")]),
    }
}

pub fn led_controller_name(id: u16) -> Option<String> {
    Some(match Model::Aquaero6.led_colour(id)? {
        // i18n: one of the aquaero's controllers for its RGB LED output, listed with the controllers that read a sensor
        LedColour::Red => tr("LED controller 1, red"),
        LedColour::Green => tr("LED controller 1, green"),
        LedColour::Blue => tr("LED controller 1, blue"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AquaeroStatus;
    use coldplate_proto::aquaero::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRUCTURE_VERSION, Settings,
    };

    fn snapshot() -> Snapshot {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..8 {
            let at = 0x177 + 5 * index;
            report[at..at + 5].copy_from_slice(&[1, 0x13, 0x8b, 0x01, 0x2c]);
        }
        report[0x177 + 5] = 2;
        let status = AquaeroStatus {
            hardware: 6000,
            firmware: 2104,
            structure: STRUCTURE_VERSION,
        };
        let mut shown = Snapshot::read(status, &Settings::from_report(&report).unwrap()).unwrap();
        shown.writable = true;
        shown
    }

    #[test]
    fn a_change_needs_the_confirmation_and_its_undo_brings_back_the_hundredths() {
        let mut shown = snapshot();
        let original = shown.clone();
        let mut edit = SoftwareEdit {
            review: 4,
            change: SoftwareChange {
                sensor: 8,
                fallback: 4000,
                timeout: 60,
            },
            outputs_checked: false,
        };
        assert!(shown.apply_software(edit).is_err());
        assert_eq!(shown, original);
        edit.outputs_checked = true;
        let undo = shown.apply_software(edit).unwrap();
        assert_eq!((undo.fallback, undo.timeout), (5003, 300));
        assert_eq!(shown.software_sensor(8).unwrap().fallback, Some(4000));
        edit.change = undo;
        shown.apply_software(edit).unwrap();
        assert_eq!(shown, original);
    }

    #[test]
    fn an_unknown_state_and_a_read_only_unit_refuse_a_change() {
        let mut shown = snapshot();
        assert_eq!(
            shown.editable_software(2),
            Err(SettingsError::SoftwareState.to_string())
        );
        assert!(shown.editable_software(0).is_err());
        assert!(shown.editable_software(9).is_err());
        assert!(shown.editable_software(1).is_ok());
        shown.writable = false;
        assert!(shown.editable_software(1).is_err());
    }

    #[test]
    fn a_switched_off_sensor_can_change_on_an_aquaero_6_and_is_named() {
        let mut shown = snapshot();
        shown.controllers.as_mut().unwrap().software[0].state = 0;
        assert!(shown.editable_software(1).is_ok());
        assert_eq!(software_state_name(0, shown.model()), "Disabled (0x00)");
        shown.status.hardware = 5600;
        assert!(shown.editable_software(1).is_err());
        assert_eq!(
            software_state_name(0, shown.model()),
            "Unknown state (0x00)"
        );
    }

    #[test]
    fn a_stored_longer_timeout_stays_until_edited_and_comes_back_by_undo() {
        let mut shown = snapshot();
        shown.controllers.as_mut().unwrap().software[7].timeout = 3600;
        let change = SoftwareChange {
            sensor: 8,
            fallback: -4000,
            timeout: 3600,
        };
        assert_eq!(shown.check_software_change(change), Ok(()));
        let longer = SoftwareChange {
            timeout: 3599,
            ..change
        };
        assert!(shown.check_software_change(longer).is_err());
        let edit = SoftwareEdit {
            review: 1,
            change: SoftwareChange {
                timeout: 600,
                ..change
            },
            outputs_checked: true,
        };
        let undo = shown.apply_software(edit).unwrap();
        assert_eq!(undo.timeout, 3600);
        assert!(shown.check_software_change(undo).is_err());
        shown.previous_software = Some(undo);
        assert_eq!(shown.check_software_change(undo), Ok(()));
    }
}
