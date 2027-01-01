use std::ops::RangeInclusive;

use coldplate_proto::aquaero::{
    AQUABUS_FAN_COUNT, Curve as Profile, Model, OUTPUT_COUNT, START_LIMITS, SettingsError,
    TemperatureSource,
};
use serde::{Deserialize, Serialize};

use super::{
    Control, Curve, Fans, Followers, Snapshot, aquabus, check_status, idle, no_slots,
    temperature_hundredths,
};
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct StartChange {
    pub outputs: [bool; OUTPUT_COUNT],
    pub curve: u16,
    pub hundredths: i16,
    #[serde(default, skip_serializing_if = "no_slots")]
    pub aquabus: [bool; AQUABUS_FAN_COUNT],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct StartEdit {
    pub review: u32,
    pub change: StartChange,
    pub fans_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slots_checked: bool,
}

pub fn parse_start(input: &str, fahrenheit: bool) -> Result<i16, String> {
    temperature_hundredths(
        input,
        fahrenheit,
        *START_LIMITS.start(),
        *START_LIMITS.end(),
    )
    .ok_or_else(|| {
        if fahrenheit {
            tr("Enter a start temperature from 32 to 212 °F with at most two decimal places.")
        } else {
            tr("Enter a start temperature from 0 to 100 °C with at most two decimal places.")
        }
    })
}

impl Curve {
    pub fn start_range(&self) -> Option<RangeInclusive<i16>> {
        self.profile().start_range().ok()
    }

    pub fn start_locked(&self) -> Option<String> {
        let profile = self.profile();
        [
            profile.start_range().err(),
            // Only the amplifier sources differ between the models, and none of them locks Start.
            profile.check_start_source(Model::Aquaero6).err(),
        ]
        .into_iter()
        .flatten()
        .find(|e| matches!(e, SettingsError::StartOutside | SettingsError::StartVirtual))
        .map(|e| e.to_string())
    }
}

fn check_source(model: Model, group: Followers, profile: &Profile) -> Result<(), String> {
    if idle(group) {
        return Ok(());
    }
    profile.check_start_source(model).map_err(|e| e.to_string())
}

impl Snapshot {
    pub(super) fn curve_followers(&self, curve: u16) -> Fans {
        let expected = Control::Curve {
            number: curve,
            source: 0,
            start: None,
        };
        let fans = self
            .outputs
            .iter()
            .filter(|fan| matches!(fan.control, Control::Curve { number, .. } if number == curve));
        match self.auto(expected) {
            Fans::Shared if fans.count() == 1 => Fans::One,
            fans => fans,
        }
    }

    pub fn start_group(&self, curve: u16) -> Result<Followers, String> {
        let followers = self.curve_followers(curve);
        let (group, profile) = self.fan_curve(curve, followers)?;
        check_source(check_status(self.status)?, group, &profile)?;
        self.curve_fans(curve, followers)
    }

    pub fn check_start_change(&self, change: StartChange) -> Result<(), String> {
        let (group, profile) = self.fan_curve(change.curve, self.curve_followers(change.curve))?;
        if group != (change.outputs, change.aquabus) {
            return Err(SettingsError::SharedCurveAssignment.to_string());
        }
        check_source(check_status(self.status)?, group, &profile)?;
        profile
            .check_start(change.hundredths)
            .map_err(|e| e.to_string())?;
        self.check_curve_input(group, profile.source)
    }

    pub fn check_start(&self, edit: StartEdit) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use this curve and that the start temperature is safe for every fan.",
            ));
        }
        aquabus::confirmed(edit.change.aquabus, edit.slots_checked)?;
        self.check_start_change(edit.change)
    }

    pub fn matches_start(&self, change: StartChange, source: u16) -> bool {
        self.fan_curve(change.curve, self.curve_followers(change.curve))
            .is_ok_and(|(group, profile)| {
                group == (change.outputs, change.aquabus)
                    && profile.source == source
                    && profile.start == Some(change.hundredths)
            })
    }

    pub fn fallback_not_above(&self, source: u16, start: i16) -> Option<(u8, i16)> {
        let Some(TemperatureSource::Software(sensor)) = TemperatureSource::from_raw(source) else {
            return None;
        };
        let sensor = u8::try_from(sensor).ok()?;
        let fallback = self.software_sensor(sensor)?.fallback?;
        (fallback <= start).then_some((sensor, fallback))
    }

    pub fn apply_start(&mut self, edit: StartEdit) -> Result<StartChange, String> {
        self.check_start(edit)?;
        let change = edit.change;
        let missing = || SettingsError::UnknownAssignment.to_string();
        let bank = self.controllers.as_mut().ok_or_else(missing)?;
        let curve = &mut bank.curves[usize::from(change.curve - 1)];
        let old = curve.start.ok_or_else(missing)?;
        curve.start = Some(change.hundredths);
        let control = Control::Curve {
            number: change.curve,
            source: curve.source,
            start: curve.start,
        };
        self.follow((change.outputs, change.aquabus), control);
        Ok(StartChange {
            hundredths: old,
            ..change
        })
    }
}
