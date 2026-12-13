use coldplate_proto::d5next::{SETTINGS_REPORT_LEN, Settings, Status};
use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::hex;
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calibration {
    pub read: u32,
    pub offset: i16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coolant: Option<i16>,
    #[serde(default)]
    pub power_cycles: u32,
    #[serde(default)]
    pub alarms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<i16>,
}

impl Snapshot {
    pub fn new(status: &Status, settings: &Settings) -> Self {
        Self {
            firmware: status.firmware,
            settings: hex::encode(settings.as_report()),
            coolant: status.coolant_centidegrees,
            power_cycles: status.power_cycles,
            alarms: status.alarm_word,
            previous: None,
            original: None,
        }
    }

    pub fn calibrated(&self, offset: i16) -> Result<Settings, String> {
        if self.firmware < FIRST_RUNNING {
            return Err(tr("Wait for the D5 NEXT to finish starting."));
        }
        let settings = self
            .current()
            .ok_or_else(|| tr("Read the D5 NEXT settings again."))?;
        let before = settings.coolant_correction_centidegrees();
        let after = settings.with_offset(offset)?;
        if before == offset {
            return Err(tr("The D5 NEXT already has this offset."));
        }
        let coolant = self.check_coolant(&settings)?;
        let limit = settings.alarm_coolant_limit_centidegrees();
        let predicted = i32::from(coolant) + i32::from(offset) - i32::from(before);
        if settings.alarm_enable() & 4 != 0 && predicted >= i32::from(limit) {
            return Err(tr(
                "This offset could trigger the D5 NEXT coolant alarm. Choose a smaller offset.",
            ));
        }
        Ok(after)
    }

    pub fn check_coolant(&self, settings: &Settings) -> Result<i16, String> {
        let coolant = self
            .coolant
            .ok_or_else(|| tr("Wait for a coolant temperature before calibrating the D5 NEXT."))?;
        if self.alarms.is_some_and(|word| word != 0) {
            return Err(tr(
                "Check the D5 NEXT alarms before calibrating the coolant sensor.",
            ));
        }
        if settings.alarm_enable() & 4 != 0
            && coolant >= settings.alarm_coolant_limit_centidegrees()
        {
            return Err(tr(
                "The coolant has reached the D5 NEXT alarm limit. Check cooling before calibrating.",
            ));
        }
        Ok(coolant)
    }

    pub fn current(&self) -> Option<Settings> {
        if self.settings.len() != 2 * SETTINGS_REPORT_LEN || self.firmware <= 1 {
            return None;
        }
        Settings::from_report(&hex::decode(&self.settings)?).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::SETTINGS_REPORT_ID;

    #[test]
    fn calibration_needs_a_running_pump_and_a_reading_and_checks_the_coolant_limit() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x2d..0x2f].copy_from_slice(&(-10_i16).to_be_bytes());
        bytes[0x321] = 4;
        bytes[0x324..0x326].copy_from_slice(&3500_i16.to_be_bytes());
        seal_report(&mut bytes);
        let settings = Settings::from_report(&bytes).unwrap();
        let mut snapshot = Snapshot::new(&Status::default(), &settings);
        snapshot.firmware = 1019;
        assert!(snapshot.calibrated(0).is_err());
        snapshot.coolant = Some(3440);
        assert!(snapshot.calibrated(50).is_err());
        assert_eq!(snapshot.calibrated(49), settings.with_offset(49));
        assert!(snapshot.calibrated(-10).is_err());
        snapshot.alarms = Some(0x200);
        assert!(snapshot.calibrated(0).is_err());
        snapshot.alarms = Some(0);
        snapshot.coolant = Some(3500);
        assert!(snapshot.calibrated(-25).is_err());
        snapshot.coolant = Some(3440);
        snapshot.firmware = 1;
        assert!(snapshot.calibrated(49).is_err());
        snapshot.firmware = 1019;
        snapshot.settings.replace_range(..2, "00");
        assert!(snapshot.calibrated(49).is_err());
    }
}
