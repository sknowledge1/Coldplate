use std::ops::RangeInclusive;

use super::{
    CURVE_LEN, CURVE_START, Curve, CurveFans, Group, Model, Settings, SettingsError,
    TemperatureSource,
};

pub const START_LIMITS: RangeInclusive<i16> = 0..=10_000;
const START_OFFSET: usize = 2;

impl Curve {
    pub fn start_range(&self) -> Result<RangeInclusive<i16>, SettingsError> {
        self.check_shape()?;
        let end = |i: usize| {
            self.points[i]
                .temperature
                .ok_or(SettingsError::CurveTemperatures)
        };
        let range = end(0)?..=end(15)?;
        if self.start.is_none_or(|start| !range.contains(&start)) {
            return Err(SettingsError::StartOutside);
        }
        Ok(range)
    }

    pub fn check_start_source(&self) -> Result<(), SettingsError> {
        self.check_source()?;
        TemperatureSource::refuse_virtual(self.source).map_err(|_| SettingsError::StartVirtual)
    }

    pub fn check_start(&self, hundredths: i16) -> Result<(), SettingsError> {
        if !self.start_range()?.contains(&hundredths) {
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
        let stored = self.fan_curve(model, fans, curve)?;
        if group.slots().contains(&true) {
            stored.check_start_source()?;
        }
        stored.check_start(hundredths)?;
        let offset = CURVE_START + CURVE_LEN * usize::from(curve - 1) + START_OFFSET;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        Ok(after)
    }
}
