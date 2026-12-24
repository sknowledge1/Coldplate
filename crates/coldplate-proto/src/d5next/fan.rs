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
    FactorP,
    FactorI,
    FactorD,
    ResetTime,
    Hysteresis,
    Startup,
    Flow,
    Temperature(Point),
    Output(Point),
}

impl FanField {
    pub const FACTORS: [Self; 5] = [
        Self::FactorP,
        Self::FactorI,
        Self::FactorD,
        Self::ResetTime,
        Self::Hysteresis,
    ];

    pub fn all(channel: Channel) -> impl Iterator<Item = Self> {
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
        .chain(Self::FACTORS)
        .chain(channel.has_flow().then_some(Self::Flow))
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
            Self::FactorP => "factor-p",
            Self::FactorI => "factor-i",
            Self::FactorD => "factor-d",
            Self::ResetTime => "reset-time",
            Self::Hysteresis => "hysteresis",
            Self::Startup => "startup-temperature",
            Self::Flow => "flow",
            Self::Temperature(p) => return format!("curve{}.temperature", p.number()),
            Self::Output(p) => return format!("curve{}.power", p.number()),
        }
        .to_owned()
    }

    pub fn named(name: &str) -> Result<Self, String> {
        Self::named_on(Channel::Fan, name)
    }

    pub fn named_on(channel: Channel, name: &str) -> Result<Self, String> {
        Self::all(channel)
            .find(|field| field.name() == name)
            .ok_or_else(|| match channel {
                Channel::Fan => trf("Unknown D5 NEXT fan setting “{0}”.", &[&name]),
                Channel::Pump => trf("Unknown D5 NEXT pump setting “{0}”.", &[&name]),
            })
    }

    pub fn parse(self, value: &str) -> Result<i32, String> {
        self.parse_on(Channel::Fan, value)
    }

    pub fn parse_on(self, channel: Channel, value: &str) -> Result<i32, String> {
        let raw = if self == Self::Mode {
            match value {
                "power-preset" => 0,
                "target-temperature" => 1,
                "curve" => 2,
                "flow" if channel.has_flow() => 3,
                _ if channel.has_flow() => {
                    return Err(tr(
                        "Choose power-preset, target-temperature, curve or flow.",
                    ));
                }
                _ => return Err(tr("Choose power-preset, target-temperature or curve.")),
            }
        } else {
            let decimals = match self {
                Self::FactorP | Self::FactorI | Self::FactorD => 0,
                Self::Flow | Self::ResetTime => 1,
                _ => 2,
            };
            parse_decimal(value, decimals).map_err(|e| e.to_string())?
        };
        self.check(channel, raw)?;
        Ok(raw)
    }

    fn position(self, channel: Channel) -> usize {
        let setup = channel.setup_offset();
        let control = channel.control_offset();
        match self {
            Self::Minimum => setup + SETUP_MINIMUM,
            Self::Maximum => setup + SETUP_MAXIMUM,
            Self::Fallback => setup + SETUP_FALLBACK,
            Self::Mode => control + CONTROL_MODE,
            Self::Power => control + CONTROL_POWER,
            Self::Target => control + CONTROL_TARGET,
            Self::FactorP => control + CONTROL_FACTORS,
            Self::FactorI => control + CONTROL_FACTORS + 2,
            Self::FactorD => control + CONTROL_FACTORS + 4,
            Self::ResetTime => control + CONTROL_FACTORS + 6,
            Self::Hysteresis => control + CONTROL_FACTORS + 8,
            Self::Startup => control + CONTROL_CURVE_START,
            Self::Flow => control + CONTROL_FLOW,
            Self::Temperature(p) => control + CONTROL_CURVE_TEMPERATURES + 2 * p.index(),
            Self::Output(p) => control + CONTROL_CURVE_POWERS + 2 * p.index(),
        }
    }

    pub fn temperature(self) -> bool {
        matches!(self, Self::Target | Self::Startup | Self::Temperature(_))
    }

    pub fn factor(self) -> bool {
        Self::FACTORS.contains(&self)
    }

    fn check(self, channel: Channel, value: i32) -> Result<(), String> {
        let range = if self == Self::Mode {
            0..=if channel.has_flow() { 3 } else { 2 }
        } else if self == Self::Flow {
            FLOW_TARGETS
        } else if self.factor() {
            0..=u16::MAX.into()
        } else if self.temperature() {
            -5000..=15000
        } else {
            0..=10000
        };
        if !range.contains(&value) {
            let name = self.name();
            return Err(match channel {
                Channel::Fan => trf(
                    "The D5 NEXT fan setting “{0}” is outside the known range.",
                    &[&name],
                ),
                Channel::Pump => trf(
                    "The D5 NEXT pump setting “{0}” is outside the known range.",
                    &[&name],
                ),
            });
        }
        Ok(())
    }

    pub fn get(self, settings: &Settings) -> i32 {
        self.get_on(Channel::Fan, settings)
    }

    pub fn get_on(self, channel: Channel, settings: &Settings) -> i32 {
        let at = self.position(channel);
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
        self.set_control(Channel::Fan, field, value)
    }

    pub fn set_control(
        &mut self,
        channel: Channel,
        field: FanField,
        value: i32,
    ) -> Result<(), String> {
        if field != FanField::Flow || u16::try_from(value).is_err() {
            field.check(channel, value)?;
            field.check(channel, field.get_on(channel, self))?;
        }
        let at = field.position(channel);
        if field == FanField::Mode {
            self.report[at] = value as u8;
        } else {
            self.report[at..at + 2].copy_from_slice(&(value as i16).to_be_bytes());
        }
        seal_report(&mut self.report);
        Ok(())
    }

    pub fn check_fan(&self) -> Result<(), String> {
        self.check_control(Channel::Fan)
    }

    pub fn check_control(&self, channel: Channel) -> Result<(), String> {
        use FanField::*;
        let get = |field: FanField| field.get_on(channel, self);
        let check = |field: FanField| field.check(channel, get(field));
        for field in [Mode, Minimum, Maximum, Fallback] {
            check(field)?;
        }
        if get(Minimum) > get(Maximum) {
            return Err(match channel {
                Channel::Fan => tr("Minimum fan power cannot exceed maximum fan power."),
                Channel::Pump => tr("Minimum pump power cannot exceed maximum pump power."),
            });
        }
        let mode = get(Mode);
        if mode == 0 {
            return check(Power);
        }
        if mode == 3 {
            return check(Flow);
        }
        if self.control(channel).source.0 > SOFTWARE_SENSOR_COUNT as u16 {
            return Err(match channel {
                Channel::Fan => tr("The D5 NEXT fan has no known temperature source."),
                Channel::Pump => tr("The D5 NEXT pump has no known temperature source."),
            });
        }
        if mode == 1 {
            return check(Target);
        }
        check(Startup)?;
        let mut last = None;
        for point in Point::all() {
            let temperature = get(Temperature(point));
            check(Temperature(point))?;
            check(Output(point))?;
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
        report[0x46..0x52].fill(0);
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
            (FactorP, 0x48, 30000),
            (FactorI, 0x4a, 800),
            (FactorD, 0x4c, 500),
            (ResetTime, 0x4e, 600),
            (Hysteresis, 0x50, 1000),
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
