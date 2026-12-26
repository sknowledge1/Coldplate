use coldplate_proto::d5next::{AlarmField, Channel, Settings};
use serde::{Deserialize, Serialize};

use super::{ALARM_LIMIT_MARGIN, Snapshot, no_alarm_state};
use crate::hex;
use crate::i18n::tr;

pub const PROFILE_NAME_LEN: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileEdit {
    pub read: u32,
    pub profile: u8,
    pub confirm_pump: bool,
    pub confirm_fan: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileKeep {
    pub read: u32,
    pub profile: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

pub fn changes_fan(before: &Settings, after: &Settings) -> bool {
    !before.drives_alike(after, Channel::Fan)
}

impl Snapshot {
    pub fn stored(&self, profile: u8) -> Option<Settings> {
        let kept = self.profiles.get(usize::from(profile).checked_sub(1)?)?;
        Settings::from_report(&hex::decode(kept.settings.as_ref()?)?)
            .ok()?
            .with_profile(profile)
    }

    pub fn differs_from_profile(&self) -> bool {
        self.current().is_some_and(|current| {
            current
                .profile()
                .is_some_and(|number| self.stored(number) != Some(current))
        })
    }

    pub fn switched(&self, profile: u8) -> Result<Settings, String> {
        let before = self.running()?;
        if before.profile().is_none() {
            return Err(tr(
                "This D5 NEXT reports no profile, so Coldplate cannot switch it.",
            ));
        }
        let after = self.stored(profile).ok_or_else(|| {
            tr("This profile holds no settings. Save the device settings into it first.")
        })?;
        if before == after {
            return Err(tr("The D5 NEXT already uses this profile."));
        }
        self.alarms.ok_or_else(no_alarm_state)?;
        let now = i32::from(self.check_coolant(&before)?);
        let next = now + i32::from(after.coolant_correction_centidegrees())
            - i32::from(before.coolant_correction_centidegrees());
        let stored = before.alarm_coolant_limit_centidegrees();
        let limit = after.alarm_coolant_limit_centidegrees();
        let room = i32::from(limit) - next;
        let less_room = !before.alarm_on(AlarmField::Coolant) || room < i32::from(stored) - now;
        let predicted = i16::try_from(next).unwrap_or(i16::MAX);
        if limit != stored {
            after.restoring_alarm_limit(limit)?;
            if Self::too_warm_to_raise(predicted, stored, limit) {
                return Err(tr(
                    "This profile raises the coolant alarm limit above 50 °C (122 °F). Wait until the coolant is at or below 48 °C (118.4 °F) with the profile’s offset.",
                ));
            }
        }
        let new_limit_fails =
            limit != stored && Self::check_alarm_margin(predicted, stored, limit).is_err();
        if new_limit_fails
            || (after.alarm_on(AlarmField::Coolant)
                && (room <= 0 || (less_room && room < i32::from(ALARM_LIMIT_MARGIN))))
        {
            return Err(tr(
                "This profile could trigger the D5 NEXT coolant alarm. Check its coolant alarm limit and offset.",
            ));
        }
        self.check_signal_alarms(&before, &after)?;
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::d5next::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Status};

    use super::super::Edit;
    use super::*;

    fn report(edit: impl FnOnce(&mut [u8])) -> Settings {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[0x3b..0x3d].copy_from_slice(&10000_u16.to_be_bytes());
        bytes[0x97..0x99].copy_from_slice(&6000_u16.to_be_bytes());
        bytes[0x320..0x322].copy_from_slice(&4_u16.to_be_bytes());
        bytes[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        bytes[0x326] = 1;
        edit(&mut bytes);
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    fn state(kept: &[&Settings]) -> Snapshot {
        let status = Status {
            firmware: 1027,
            coolant_centidegrees: Some(3000),
            alarm_word: Some(0),
            ..Default::default()
        };
        let mut state = Snapshot::new(&status, &report(|_| ()));
        state.profiles = kept
            .iter()
            .map(|settings| Profile {
                settings: Some(hex::encode(settings.as_report())),
                ..Default::default()
            })
            .collect();
        state
    }

    #[test]
    fn a_switch_writes_the_whole_stored_profile_with_its_own_number() {
        let slow = report(|bytes| {
            bytes[0x97..0x99].copy_from_slice(&4000_u16.to_be_bytes());
            bytes[0x200] = 7;
        });
        let fan = report(|bytes| bytes[0x42..0x44].copy_from_slice(&3000_u16.to_be_bytes()));
        let state = state(&[&report(|_| ()), &slow, &fan]);
        let confirmed = |profile, confirm_pump, confirm_fan| {
            Edit::Profile(ProfileEdit {
                read: 1,
                profile,
                confirm_pump,
                confirm_fan,
            })
            .apply(&state)
        };
        assert!(confirmed(2, false, true).is_err());
        assert!(confirmed(3, true, false).is_err());
        assert!(confirmed(3, true, true).is_ok());
        let after = confirmed(2, true, false).unwrap();
        assert_eq!(Some(&after), slow.with_profile(2).as_ref());
        assert_eq!(after.profile(), Some(2));
        assert!(state.switched(1).is_err());
        assert!(state.switched(4).is_err());
        assert!(state.switched(0).is_err());
        assert!(!state.differs_from_profile());
    }

    #[test]
    fn every_byte_that_drives_the_fan_needs_its_confirmation() {
        let base = report(|_| ());
        for offset in 0x2f..0x326 {
            let changed = report(|bytes| bytes[offset] ^= 1);
            let drives_the_fan = (0x2f..0x38).contains(&offset) || (0x41..0x96).contains(&offset);
            assert_eq!(changes_fan(&base, &changed), drives_the_fan, "{offset:#x}");
        }
        let faster = report(|bytes| bytes[0x48..0x4a].copy_from_slice(&4000_u16.to_be_bytes()));
        let state = state(&[&base, &faster]);
        let switch = |confirm_fan| {
            Edit::Profile(ProfileEdit {
                read: 1,
                profile: 2,
                confirm_pump: true,
                confirm_fan,
            })
            .apply(&state)
        };
        assert!(switch(false).is_err());
        assert_eq!(switch(true).unwrap().control(Channel::Fan).factors[0], 4000);
    }

    #[test]
    fn changed_settings_differ_from_their_profile_and_can_be_put_back() {
        let stored = report(|bytes| bytes[0x97..0x99].copy_from_slice(&5000_u16.to_be_bytes()));
        let state = state(&[&stored]);
        assert!(state.differs_from_profile());
        assert_eq!(state.switched(1), Ok(stored));
    }

    #[test]
    fn a_switch_is_refused_when_it_could_set_off_the_coolant_alarm() {
        let set = |offset: i16, limit: i16| {
            report(|bytes| {
                bytes[0x2d..0x2f].copy_from_slice(&offset.to_be_bytes());
                bytes[0x324..0x326].copy_from_slice(&limit.to_be_bytes());
            })
        };
        let base = report(|_| ());
        for (offset, limit, allowed) in [
            (0, 3300, true),
            (0, 3100, false),
            (1000, 4500, true),
            (1500, 4500, false),
        ] {
            let state = state(&[&base, &set(offset, limit)]);
            assert_eq!(state.switched(2).is_ok(), allowed, "{offset} {limit}");
        }
        let mut hot = state(&[&base, &report(|bytes| bytes[0x97] = 0x27)]);
        hot.coolant = Some(4400);
        assert!(hot.switched(2).is_ok());
        let mut shifted = state(&[&set(-300, 2800), &base]);
        shifted.settings = hex::encode(set(-300, 2800).as_report());
        shifted.coolant = Some(2545);
        assert!(shifted.switched(2).is_ok());
        let quiet = report(|bytes| {
            bytes[0x320..0x322].fill(0);
            bytes[0x324..0x326].copy_from_slice(&2900_i16.to_be_bytes());
        });
        assert!(state(&[&base, &quiet]).switched(2).is_err());
        let mut alarmed = state(&[&base, &set(0, 4000)]);
        alarmed.alarms = Some(1 << 8);
        assert!(alarmed.switched(2).is_err());
    }

    #[test]
    fn a_switch_that_raises_the_limit_above_50_waits_for_cooler_coolant() {
        let set = |offset: i16, limit: i16| {
            report(|bytes| {
                bytes[0x2d..0x2f].copy_from_slice(&offset.to_be_bytes());
                bytes[0x324..0x326].copy_from_slice(&limit.to_be_bytes());
            })
        };
        let base = set(0, 4900);
        let too_warm = "This profile raises the coolant alarm limit above 50 °C (122 °F). Wait until the coolant is at or below 48 °C (118.4 °F) with the profile’s offset.";
        for (offset, warmest) in [(0, 4800), (200, 4600), (-50, 4850)] {
            let kept = set(offset, 6000);
            let mut state = state(&[&base, &kept]);
            state.settings = hex::encode(base.as_report());
            state.coolant = Some(warmest);
            let after = state.switched(2).unwrap();
            assert_eq!(Some(&after), kept.with_profile(2).as_ref());
            state.coolant = Some(warmest + 1);
            assert_eq!(state.switched(2), Err(too_warm.to_owned()));
            state.settings = hex::encode(after.as_report());
            state.coolant = Some(4801);
            assert!(state.check_written_alarms(&base, &after, 0, true).is_err());
            state.coolant = Some(4800);
            assert!(state.check_written_alarms(&base, &after, 0, true).is_ok());
        }
        for (limit, allowed) in [(10_000, true), (10_001, false), (i16::MAX, false)] {
            assert_eq!(
                state(&[&base, &set(0, limit)]).switched(2).is_ok(),
                allowed,
                "{limit}"
            );
        }
        let mut high = state(&[&set(0, 6000), &set(100, 6000)]);
        high.settings = hex::encode(set(0, 6000).as_report());
        high.coolant = Some(4900);
        assert!(high.switched(2).is_ok());
    }

    #[test]
    fn a_pump_that_reports_no_profile_is_never_switched() {
        let mut state = state(&[&report(|_| ()), &report(|bytes| bytes[0x97] = 0x10)]);
        state.settings = hex::encode(report(|bytes| bytes[0x326] = 0).as_report());
        assert!(state.switched(2).is_err());
        assert!(!state.differs_from_profile());
    }
}
