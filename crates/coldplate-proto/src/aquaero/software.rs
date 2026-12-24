use std::ops::RangeInclusive;

use super::{
    SETTINGS_STRUCTURE_OFFSET, SOFTWARE_SETTINGS_LEN, SOFTWARE_SETTINGS_START, Settings,
    SettingsError, Software,
};

pub const FALLBACK_LIMITS: RangeInclusive<i16> = 0..=10_000;
pub const TIMEOUT_LIMITS: RangeInclusive<u16> = 30..=3600;
const ENABLED: u8 = 1;

impl Software {
    pub fn check(self) -> Result<(), SettingsError> {
        if self.state != ENABLED {
            return Err(SettingsError::SoftwareState);
        }
        let fallback = self.fallback.ok_or(SettingsError::SoftwareFallback)?;
        if FALLBACK_LIMITS.contains(&fallback) && TIMEOUT_LIMITS.contains(&self.timeout) {
            Ok(())
        } else {
            Err(SettingsError::SoftwareValues)
        }
    }

    pub fn changed(self, fallback: i16, timeout: u16) -> Result<Self, SettingsError> {
        self.check()?;
        let after = Self {
            fallback: Some(fallback),
            timeout,
            ..self
        };
        after.check()?;
        if after == self {
            return Err(SettingsError::SoftwareUnchanged);
        }
        Ok(after)
    }
}

impl Settings {
    pub fn with_software_sensor(
        &self,
        index: usize,
        fallback: i16,
        timeout: u16,
    ) -> Result<Self, SettingsError> {
        let controls = self.controls().ok_or(SettingsError::Structure {
            found: self.word(SETTINGS_STRUCTURE_OFFSET),
        })?;
        let stored = controls
            .software
            .get(index)
            .ok_or(SettingsError::SoftwareNumber)?;
        stored.changed(fallback, timeout)?;
        let block = SOFTWARE_SETTINGS_START + index * SOFTWARE_SETTINGS_LEN;
        let mut after = self.clone();
        after.report[block + 1..block + 3].copy_from_slice(&fallback.to_be_bytes());
        after.report[block + 3..block + 5].copy_from_slice(&timeout.to_be_bytes());
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, SOFTWARE_SENSOR_COUNT, STRUCTURE_VERSION,
    };
    use super::*;

    fn report(records: [[u8; 5]; SOFTWARE_SENSOR_COUNT]) -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..SETTINGS_REPORT_LEN)
            .map(|i| (i * 7 % 251) as u8)
            .collect();
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        bytes[0x177..0x19f].copy_from_slice(records.as_flattened());
        bytes
    }

    #[test]
    fn a_fallback_and_a_timeout_change_only_their_own_words_and_return_exactly() {
        let bytes = report([[1, 0x13, 0x8b, 0x01, 0x2c]; 8]);
        let before = Settings::from_report(&bytes).unwrap();
        for index in 0..SOFTWARE_SENSOR_COUNT {
            for (fallback, timeout) in [(5003, 30), (0, 300), (10_000, 3600), (4710, 90)] {
                let mut expected = bytes.clone();
                let at = 0x178 + 5 * index;
                expected[at..at + 2].copy_from_slice(&i16::to_be_bytes(fallback));
                expected[at + 2..at + 4].copy_from_slice(&u16::to_be_bytes(timeout));
                let after = before
                    .with_software_sensor(index, fallback, timeout)
                    .unwrap();
                assert_eq!(after.as_report(), expected);
                assert_eq!(
                    after.with_software_sensor(index, 5003, 300),
                    Ok(before.clone())
                );
            }
        }
    }

    #[test]
    fn only_an_enabled_sensor_within_the_limits_can_change() {
        let stored = [1, 0x13, 0x88, 0x01, 0x2c];
        let settings = Settings::from_report(&report([stored; 8])).unwrap();
        for (index, fallback, timeout, error) in [
            (8, 4000, 300, SettingsError::SoftwareNumber),
            (0, 5000, 300, SettingsError::SoftwareUnchanged),
            (0, -1, 300, SettingsError::SoftwareValues),
            (0, 10_001, 300, SettingsError::SoftwareValues),
            (0, 4000, 29, SettingsError::SoftwareValues),
            (0, 4000, 3601, SettingsError::SoftwareValues),
        ] {
            assert_eq!(
                settings.with_software_sensor(index, fallback, timeout),
                Err(error)
            );
        }
        for (record, error) in [
            ([0, 0x13, 0x88, 0x01, 0x2c], SettingsError::SoftwareState),
            ([1, 0x7f, 0xff, 0x01, 0x2c], SettingsError::SoftwareFallback),
            ([1, 0xff, 0xff, 0x01, 0x2c], SettingsError::SoftwareValues),
            ([1, 0x13, 0x88, 0x00, 0x1d], SettingsError::SoftwareValues),
        ] {
            let mut records = [stored; 8];
            records[3] = record;
            let settings = Settings::from_report(&report(records)).unwrap();
            assert_eq!(settings.with_software_sensor(3, 4000, 90), Err(error));
            assert!(settings.with_software_sensor(2, 4000, 90).is_ok());
        }
        let mut other = report([stored; 8]);
        other[1..3].copy_from_slice(&1013u16.to_be_bytes());
        let other = Settings::from_report(&other).unwrap();
        assert!(other.with_software_sensor(0, 4000, 90).is_err());
    }
}
