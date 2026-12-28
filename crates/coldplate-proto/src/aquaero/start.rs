use std::ops::RangeInclusive;

use super::{CURVE_LEN, CURVE_START, Curve, CurveFans, Group, Model, Settings, SettingsError};

pub const START_LIMITS: RangeInclusive<i16> = 0..=10_000;
const START_OFFSET: usize = 2;

impl Curve {
    pub fn check_start(&self, hundredths: i16) -> Result<(), SettingsError> {
        self.check_fan_curve()?;
        if !START_LIMITS.contains(&hundredths) {
            return Err(SettingsError::StartValue);
        }
        if self.start == Some(hundredths) {
            return Err(SettingsError::StartUnchanged);
        }
        Ok(())
    }
}

impl Settings {
    pub fn with_curve_start(
        &self,
        model: Model,
        group: Group,
        curve: u16,
        hundredths: i16,
    ) -> Result<Self, SettingsError> {
        let mut local = (0..).zip(group.outputs).filter(|(_, used)| *used);
        let fans = match (group.aquabus.contains(&true), local.next(), local.next()) {
            (true, ..) => CurveFans::Bus(group),
            (false, Some((output, _)), None) => CurveFans::Single(output),
            _ => CurveFans::Shared(group.outputs),
        };
        self.fan_curve(model, fans, curve)?
            .check_start(hundredths)?;
        let offset = CURVE_START + CURVE_LEN * usize::from(curve - 1) + START_OFFSET;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        Ok(after)
    }
}
