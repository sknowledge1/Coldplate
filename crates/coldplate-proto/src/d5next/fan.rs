use super::*;
use crate::octo::{CurvePoint as Point, parse_decimal};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FanField {
    Mode,
    Power,
    Minimum,
    Maximum,
    Fallback,
    Target,
    Startup,
    Temperature(Point),
    Output(Point),
}

impl FanField {
    pub fn all() -> impl Iterator<Item = Self> {
        [
            Self::Mode,
            Self::Power,
            Self::Minimum,
            Self::Maximum,
            Self::Fallback,
            Self::Target,
            Self::Startup,
        ]
        .into_iter()
        .chain(Point::all().flat_map(|p| [Self::Temperature(p), Self::Output(p)]))
    }

    pub fn name(self) -> String {
        match self {
            Self::Mode => "mode",
            Self::Power => "power",
            Self::Minimum => "minimum-power",
            Self::Maximum => "maximum-power",
            Self::Fallback => "fallback-power",
            Self::Target => "target-temperature",
            Self::Startup => "startup-temperature",
            Self::Temperature(p) => return format!("curve{}.temperature", p.number()),
            Self::Output(p) => return format!("curve{}.power", p.number()),
        }
        .to_owned()
    }

    pub fn named(name: &str) -> Result<Self, String> {
        Self::all()
            .find(|field| field.name() == name)
            .ok_or_else(|| trf("Unknown D5 NEXT fan setting “{0}”.", &[&name]))
    }

    pub fn parse(self, value: &str) -> Result<i32, String> {
        let raw = if self == Self::Mode {
            match value {
                "power-preset" => 0,
                "target-temperature" => 1,
                "curve" => 2,
                _ => return Err(tr("Choose power-preset, target-temperature or curve.")),
            }
        } else {
            parse_decimal(value, 2).map_err(|e| e.to_string())?
        };
        self.check(raw)?;
        Ok(raw)
    }

    fn position(self) -> usize {
        let setup = Channel::Fan.setup_offset();
        let control = Channel::Fan.control_offset();
        match self {
            Self::Minimum => setup + SETUP_MINIMUM,
            Self::Maximum => setup + SETUP_MAXIMUM,
            Self::Fallback => setup + SETUP_FALLBACK,
            Self::Mode => control + CONTROL_MODE,
            Self::Power => control + CONTROL_POWER,
            Self::Target => control + CONTROL_TARGET,
            Self::Startup => control + CONTROL_CURVE_START,
            Self::Temperature(p) => control + CONTROL_CURVE_TEMPERATURES + 2 * p.index(),
            Self::Output(p) => control + CONTROL_CURVE_POWERS + 2 * p.index(),
        }
    }

    pub fn temperature(self) -> bool {
        matches!(self, Self::Target | Self::Startup | Self::Temperature(_))
    }

    fn check(self, value: i32) -> Result<(), String> {
        let range = if self == Self::Mode {
            0..=2
        } else if self.temperature() {
            -5000..=15000
        } else {
            0..=10000
        };
        if !range.contains(&value) {
            return Err(trf(
                "The D5 NEXT fan setting “{0}” is outside the known range.",
                &[&self.name()],
            ));
        }
        Ok(())
    }

    pub fn get(self, settings: &Settings) -> i32 {
        let at = self.position();
        if self == Self::Mode {
            settings.report[at].into()
        } else if self.temperature() {
            i16_at(&settings.report, at).into()
        } else {
            u16_at(&settings.report, at).into()
        }
    }
}

impl Settings {
    pub fn set_fan(&mut self, field: FanField, value: i32) -> Result<(), String> {
        field.check(value)?;
        field.check(field.get(self))?;
        let at = field.position();
        if field == FanField::Mode {
            self.report[at] = value as u8;
        } else {
            self.report[at..at + 2].copy_from_slice(&(value as i16).to_be_bytes());
        }
        seal_report(&mut self.report);
        Ok(())
    }

    pub fn check_fan(&self) -> Result<(), String> {
        use FanField::*;
        for field in [Mode, Minimum, Maximum, Fallback] {
            field.check(field.get(self))?;
        }
        if Minimum.get(self) > Maximum.get(self) {
            return Err(tr("Minimum fan power cannot exceed maximum fan power."));
        }
        let mode = Mode.get(self);
        if mode == 0 {
            return Power.check(Power.get(self));
        }
        if self.control(Channel::Fan).source.0 > SOFTWARE_SENSOR_COUNT as u16 {
            return Err(tr("The D5 NEXT fan has no known temperature source."));
        }
        if mode == 1 {
            return Target.check(Target.get(self));
        }
        Startup.check(Startup.get(self))?;
        let mut last = None;
        for point in Point::all() {
            let temperature = Temperature(point).get(self);
            Temperature(point).check(temperature)?;
            Output(point).check(Output(point).get(self))?;
            if last.is_some_and(|old| temperature <= old) {
                return Err(tr(
                    "Each curve temperature must be higher than the previous one.",
                ));
            }
            last = Some(temperature);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_fan_edit_changes_only_its_own_bytes_and_the_checksum() {
        use FanField::*;
        let mut report = [0xa5; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x30..0x36].fill(0);
        report[0x41..0x44].fill(0);
        report[0x46..0x48].fill(0);
        report[0x54..0x96].fill(0);
        seal_report(&mut report);
        let original = Settings::from_report(&report).unwrap();
        let mut cases = vec![
            (Mode, 0x41, 2),
            (Power, 0x42, 4321),
            (Minimum, 0x30, 2250),
            (Maximum, 0x32, 10000),
            (Fallback, 0x34, 8000),
            (Target, 0x46, 3160),
            (Startup, 0x54, -50),
        ];
        for p in Point::all() {
            cases.push((Temperature(p), 0x56 + 2 * p.index(), -250));
            cases.push((Output(p), 0x76 + 2 * p.index(), 9999));
        }
        for (field, at, value) in cases {
            let mut changed = original.clone();
            changed.set_fan(field, value).unwrap();
            let mut expected = report;
            if field == Mode {
                expected[at] = 2;
            } else {
                expected[at..at + 2].copy_from_slice(&(value as i16).to_be_bytes());
            }
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected);
            assert_eq!(field.get(&changed), value);
            changed.set_fan(field, 0).unwrap();
            assert_eq!(changed, original);
        }
    }
}
