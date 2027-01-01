use super::{
    Model, SETTINGS_STRUCTURE_OFFSET, SOFTWARE_SETTINGS_LEN, SOFTWARE_SETTINGS_START, Settings,
    SettingsError, Software,
};

const DISABLED: u8 = 0;
const ENABLED: u8 = 1;
// Coldplate offered timeouts up to this on every aquaero before the shorter limit of an aquaero 6 was known.
const LONGEST_STORED: u16 = 3600;

impl Software {
    pub fn state_known(state: u8, model: Model) -> bool {
        state == ENABLED || (state == DISABLED && model == Model::Aquaero6)
    }

    pub fn check(self, model: Model) -> Result<(), SettingsError> {
        if !Self::state_known(self.state, model) {
            return Err(SettingsError::SoftwareState);
        }
        let fallback = self.fallback.ok_or(SettingsError::SoftwareFallback)?;
        let limits = model.software_limits();
        if (limits.fallback.0..=limits.fallback.1).contains(&fallback)
            && (limits.timeout.0..=LONGEST_STORED).contains(&self.timeout)
        {
            Ok(())
        } else {
            Err(SettingsError::SoftwareValues { model })
        }
    }

    pub fn check_new_timeout(self, model: Model, timeout: u16) -> Result<(), SettingsError> {
        if timeout == self.timeout || timeout <= model.software_limits().timeout.1 {
            Ok(())
        } else {
            Err(SettingsError::SoftwareValues { model })
        }
    }

    pub fn changed(self, model: Model, fallback: i16, timeout: u16) -> Result<Self, SettingsError> {
        self.check(model)?;
        let after = Self {
            fallback: Some(fallback),
            timeout,
            ..self
        };
        after.check(model)?;
        if after == self {
            return Err(SettingsError::SoftwareUnchanged);
        }
        Ok(after)
    }
}

impl Settings {
    pub fn with_software_sensor(
        &self,
        model: Model,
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
        stored.changed(model, fallback, timeout)?;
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
        for (model, state, values) in [
            (
                Model::Aquaero5,
                1,
                [(5003, 30), (0, 300), (10_000, 3600), (4710, 90)],
            ),
            (
                Model::Aquaero6,
                1,
                [(5003, 1), (-4000, 300), (12_000, 600), (4710, 90)],
            ),
            (
                Model::Aquaero6,
                0,
                [(5003, 1), (-4000, 300), (12_000, 600), (4710, 90)],
            ),
        ] {
            let bytes = report([[state, 0x13, 0x8b, 0x01, 0x2c]; 8]);
            let before = Settings::from_report(&bytes).unwrap();
            for index in 0..SOFTWARE_SENSOR_COUNT {
                for (fallback, timeout) in values {
                    let mut expected = bytes.clone();
                    let at = 0x178 + 5 * index;
                    expected[at..at + 2].copy_from_slice(&i16::to_be_bytes(fallback));
                    expected[at + 2..at + 4].copy_from_slice(&u16::to_be_bytes(timeout));
                    let after = before
                        .with_software_sensor(model, index, fallback, timeout)
                        .unwrap();
                    assert_eq!(after.as_report(), expected);
                    assert_eq!(
                        after.with_software_sensor(model, index, 5003, 300),
                        Ok(before.clone())
                    );
                }
            }
        }
    }

    #[test]
    fn only_a_known_state_within_the_limits_of_the_model_can_change() {
        let stored = [1, 0x13, 0x88, 0x01, 0x2c];
        let settings = Settings::from_report(&report([stored; 8])).unwrap();
        for (model, outside) in [
            (
                Model::Aquaero5,
                [(-1, 300), (10_001, 300), (4000, 29), (4000, 3601)],
            ),
            (
                Model::Aquaero6,
                [(-4001, 300), (12_001, 300), (4000, 0), (4000, 3601)],
            ),
        ] {
            let values = SettingsError::SoftwareValues { model };
            for (fallback, timeout) in outside {
                assert_eq!(
                    settings.with_software_sensor(model, 0, fallback, timeout),
                    Err(values)
                );
            }
            assert_eq!(
                settings.with_software_sensor(model, 8, 4000, 300),
                Err(SettingsError::SoftwareNumber)
            );
            assert_eq!(
                settings.with_software_sensor(model, 0, 5000, 300),
                Err(SettingsError::SoftwareUnchanged)
            );
            for (record, error) in [
                ([2, 0x13, 0x88, 0x01, 0x2c], SettingsError::SoftwareState),
                ([1, 0x7f, 0xff, 0x01, 0x2c], SettingsError::SoftwareFallback),
                ([1, 0xd8, 0xef, 0x01, 0x2c], values),
                ([1, 0x13, 0x88, 0x00, 0x00], values),
                ([1, 0x13, 0x88, 0x0e, 0x11], values),
            ] {
                let mut records = [stored; 8];
                records[3] = record;
                let settings = Settings::from_report(&report(records)).unwrap();
                assert_eq!(
                    settings.with_software_sensor(model, 3, 4000, 90),
                    Err(error)
                );
                assert!(settings.with_software_sensor(model, 2, 4000, 90).is_ok());
            }
        }
        let off = Settings::from_report(&report([[0, 0x13, 0x88, 0x01, 0x2c]; 8])).unwrap();
        assert_eq!(
            off.with_software_sensor(Model::Aquaero5, 3, 4000, 90),
            Err(SettingsError::SoftwareState)
        );
        let mut other = report([stored; 8]);
        other[1..3].copy_from_slice(&1013u16.to_be_bytes());
        let other = Settings::from_report(&other).unwrap();
        assert!(
            other
                .with_software_sensor(Model::Aquaero6, 0, 4000, 90)
                .is_err()
        );
    }

    #[test]
    fn a_longer_timeout_stored_earlier_stays_but_is_no_new_choice() {
        let model = Model::Aquaero6;
        let before = Settings::from_report(&report([[1, 0x13, 0x88, 0x0E, 0x10]; 8])).unwrap();
        let stored = before.controls().unwrap().software[2];
        assert_eq!(stored.timeout, 3600);
        assert_eq!(stored.check_new_timeout(model, 3600), Ok(()));
        assert_eq!(stored.check_new_timeout(model, 600), Ok(()));
        for timeout in [601, 3599, 3601] {
            assert_eq!(
                stored.check_new_timeout(model, timeout),
                Err(SettingsError::SoftwareValues { model })
            );
        }
        assert_eq!(stored.check_new_timeout(Model::Aquaero5, 3599), Ok(()));
        let after = before.with_software_sensor(model, 2, 4000, 3600).unwrap();
        assert_eq!(after.controls().unwrap().software[2].timeout, 3600);
        let shorter = before.with_software_sensor(model, 2, 5000, 60).unwrap();
        assert_eq!(
            shorter.with_software_sensor(model, 2, 5000, 3600),
            Ok(before)
        );
    }
}
