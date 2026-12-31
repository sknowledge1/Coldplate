use coldplate_proto::aquaero::{self, SettingsError};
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
        check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let stored = self
            .software_sensor(sensor)
            .ok_or_else(|| SettingsError::SoftwareNumber.to_string())?;
        aquaero::Software::from(stored)
            .check()
            .map_err(|e| e.to_string())?;
        Ok(stored)
    }

    pub fn check_software_change(&self, change: SoftwareChange) -> Result<(), String> {
        let stored = self.editable_software(change.sensor)?;
        aquaero::Software::from(stored)
            .changed(change.fallback, change.timeout)
            .map(|_| ())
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

pub fn software_state_name(state: u8) -> String {
    match state {
        1 => tr("Enabled (0x01)"),
        _ => trf("Unknown state ({0})", &[&format!("{state:#04x}")]),
    }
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
}
