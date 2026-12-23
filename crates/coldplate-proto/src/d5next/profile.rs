use super::{Settings, seal_report};

pub const PROFILE_COUNT: u8 = 4;
pub(super) const PROFILE_OFFSET: usize = 0x326;

impl Settings {
    pub fn profile(&self) -> Option<u8> {
        Some(self.report[PROFILE_OFFSET]).filter(|number| (1..=PROFILE_COUNT).contains(number))
    }

    pub fn with_profile(&self, number: u8) -> Option<Self> {
        if !(1..=PROFILE_COUNT).contains(&number) {
            return None;
        }
        let mut next = self.clone();
        next.report[PROFILE_OFFSET] = number;
        seal_report(&mut next.report);
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};
    use super::*;

    #[test]
    fn choosing_a_profile_only_changes_its_number_and_the_checksum() {
        let mut report = [0xa5; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        seal_report(&mut report);
        let settings = Settings::from_report(&report).unwrap();
        assert_eq!(settings.profile(), None);
        for number in 1..=PROFILE_COUNT {
            let changed = settings.with_profile(number).unwrap();
            let mut expected = report;
            expected[0x326] = number;
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected);
            assert_eq!(changed.profile(), Some(number));
        }
        assert!(settings.with_profile(0).is_none());
        assert!(settings.with_profile(5).is_none());
    }
}
