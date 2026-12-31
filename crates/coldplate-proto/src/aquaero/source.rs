use super::{CONTROLLER_NONE, CURVE_LEN, CURVE_START, Group, Model, Settings, SettingsError};

impl Settings {
    pub fn with_curve_source(
        &self,
        model: Model,
        group: Group,
        curve: u16,
        from: u16,
        to: u16,
    ) -> Result<Self, SettingsError> {
        let stored = self.fan_curve(model, group.into(), curve)?;
        let idle = group == Group::default();
        if stored.source != from {
            return Err(SettingsError::SourceChanged);
        }
        if to == from {
            return Err(SettingsError::SourceUnchanged);
        }
        let known = |raw| model.takes_source(raw) || (idle && raw == CONTROLLER_NONE);
        if !known(from) || !known(to) {
            return Err(SettingsError::CurveSource);
        }
        if !idle {
            stored.check_shape()?;
        }
        let offset = CURVE_START + CURVE_LEN * usize::from(curve - 1);
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&to.to_be_bytes());
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        AQUABUS_FAN_COUNT, OUTPUT_COUNT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRUCTURE_VERSION,
    };
    use super::*;

    fn rig(curve: usize, source: u16) -> Vec<u8> {
        let mut bytes = vec![0x5a; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let block = 0x20C + 20 * index;
            bytes[block + 4..block + 8].copy_from_slice(&[0, 0, 0x27, 0x10]);
            bytes[block + 0x0F] = 2;
            bytes[block + 0x10..block + 0x12].fill(0xff);
        }
        for (at, word) in [(0, source), (2, 2500)] {
            bytes[curve + at..curve + at + 2].copy_from_slice(&word.to_be_bytes());
        }
        for i in 0..16u16 {
            let at = curve + 4 + 2 * usize::from(i);
            bytes[at..at + 2].copy_from_slice(&(2000 + 400 * i).to_be_bytes());
            bytes[at + 32..at + 34].copy_from_slice(&(600 * i).to_be_bytes());
        }
        bytes
    }

    fn put(bytes: &mut [u8], at: usize, word: u16) {
        bytes[at..at + 2].copy_from_slice(&word.to_be_bytes());
    }

    #[test]
    fn a_curve_changes_only_its_source_word_and_takes_it_back() {
        let bus = |slots: &[usize]| -> [bool; AQUABUS_FAN_COUNT] {
            std::array::from_fn(|i| slots.contains(&(i + 5)))
        };
        let local = |fans: &[usize]| -> [bool; OUTPUT_COUNT] {
            std::array::from_fn(|i| fans.contains(&(i + 1)))
        };
        for (curve, offset) in [(1u16, 0x61Cusize), (2, 0x660), (3, 0x6A4), (4, 0x6E8)] {
            for fans in [&[][..], &[2], &[2, 4], &[5], &[2, 5, 6]] {
                let mut bytes = rig(offset, 0x15);
                for fan in fans {
                    put(&mut bytes, 0x21C + 20 * (fan - 1), 0x57 + curve);
                }
                let start = Settings::from_report(&bytes).unwrap();
                let group = Group {
                    outputs: local(fans),
                    aquabus: bus(fans),
                };
                let model = Model::Aquaero6;
                let taken = (0x00..=0x0B).chain(0x10..=0x19).chain(0x2C..=0x2F);
                for to in taken.filter(|&to| to != 0x15) {
                    let after = start
                        .with_curve_source(model, group, curve, 0x15, to)
                        .unwrap();
                    let mut expected = bytes.clone();
                    put(&mut expected, offset, to);
                    assert_eq!(after.as_report(), expected.as_slice());
                    let back = after.with_curve_source(model, group, curve, to, 0x15);
                    assert_eq!(back.as_ref(), Ok(&start));
                }
                for to in [0x0C, 0x0F, 0x1A, 0x1B, 0x2B, 0x30, 0x100] {
                    assert_eq!(
                        start.with_curve_source(model, group, curve, 0x15, to),
                        Err(SettingsError::CurveSource)
                    );
                }
                let removed = start.with_curve_source(model, group, curve, 0x15, CONTROLLER_NONE);
                assert_eq!(removed.is_ok(), fans.is_empty());
                assert_eq!(
                    start.with_curve_source(model, group, curve, 0x15, 0x15),
                    Err(SettingsError::SourceUnchanged)
                );
                assert_eq!(
                    start.with_curve_source(model, group, curve, 0x14, 0x16),
                    Err(SettingsError::SourceChanged)
                );
                let other = Group {
                    outputs: local(&[1, 3]),
                    ..group
                };
                assert!(
                    start
                        .with_curve_source(model, other, curve, 0x15, 0x14)
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn a_curve_without_a_source_gets_one_only_while_no_fan_uses_it() {
        let mut bytes = rig(0x6A4, CONTROLLER_NONE);
        put(&mut bytes, 0x6A8, 9000);
        let start = Settings::from_report(&bytes).unwrap();
        let model = Model::Aquaero6;
        let none = Group::default();
        let after = start
            .with_curve_source(model, none, 3, CONTROLLER_NONE, 0x12)
            .unwrap();
        put(&mut bytes, 0x6A4, 0x12);
        assert_eq!(after.as_report(), bytes.as_slice());
        put(&mut bytes, 0x230, 0x5A);
        let used = Settings::from_report(&bytes).unwrap();
        let fan = Group::local([false, true, false, false]);
        assert_eq!(
            used.with_curve_source(model, fan, 3, 0x12, 0x13),
            Err(SettingsError::CurveTemperatures)
        );
        assert!(used.with_curve_source(model, none, 3, 0x12, 0x13).is_err());
        put(&mut bytes, 0x6A4, CONTROLLER_NONE);
        let used = Settings::from_report(&bytes).unwrap();
        assert_eq!(
            used.with_curve_source(model, fan, 3, CONTROLLER_NONE, 0x12),
            Err(SettingsError::CurveSource)
        );
    }
}
