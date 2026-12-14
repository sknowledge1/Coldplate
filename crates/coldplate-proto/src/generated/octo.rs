pub(super) const KNOWN_SETUP_BITS: u8 = 3;
pub(super) fn setup(fan: Fan) -> usize {
    18 + 9 * fan.index()
}

macro_rules! controller_fields {
    (layout { $($layout:tt)* } kind { $($kind:tt)* } display($out:ident) { $($display:tt)* }) => {
        impl Setting {
            pub(crate) fn layout(self) -> Layout {
                match self {
                    Self::FlowPulsesPerLitre => Layout::U16(6),
                    Self::FlowCorrection => Layout::I16(8),
                    Self::TemperatureOffset(sensor) => Layout::I16(10 + 2 * sensor.index()),
                    Self::HoldMinimumPower(fan) => Layout::Bit8 { offset: setup(fan), mask: 1 },
                    Self::StartBoost(fan) => Layout::Bit8 { offset: setup(fan), mask: 2 },
                    Self::MinimumPower(fan) => Layout::U16(19 + 9 * fan.index()),
                    Self::MaximumPower(fan) => Layout::U16(21 + 9 * fan.index()),
                    Self::FallbackPower(fan) => Layout::U16(23 + 9 * fan.index()),
                    Self::ChartMaximumSpeed(fan) => Layout::U16(25 + 9 * fan.index()),
                    Self::Mode(fan) => Layout::U8(90 + 85 * fan.index()),
                    Self::PowerPreset(fan) => Layout::U16(91 + 85 * fan.index()),
                    Self::Source(fan) => Layout::U16(93 + 85 * fan.index()),
                    Self::TargetTemperature(fan) => Layout::I16(95 + 85 * fan.index()),
                    Self::FactorP(fan) => Layout::U16(97 + 85 * fan.index()),
                    Self::FactorI(fan) => Layout::U16(99 + 85 * fan.index()),
                    Self::FactorD(fan) => Layout::U16(101 + 85 * fan.index()),
                    Self::ResetTime(fan) => Layout::U16(103 + 85 * fan.index()),
                    Self::Hysteresis(fan) => Layout::U16(105 + 85 * fan.index()),
                    Self::StartupTemperature(fan) => Layout::I16(109 + 85 * fan.index()),
                    Self::CurveTemperature(fan, point) => Layout::I16(111 + 85 * fan.index() + 2 * point.index()),
                    Self::CurvePower(fan, point) => Layout::U16(143 + 85 * fan.index() + 2 * point.index()),
                    $($layout)*
                }
            }
            pub fn kind(self) -> Kind {
                match self {
                    Self::FlowPulsesPerLitre => Kind::Number { decimals: 0, unit: "pulses/l", min: 10, max: 1000 },
                    Self::FlowCorrection => Kind::Number { decimals: 2, unit: "%", min: -32768, max: 32767 },
                    Self::TemperatureOffset(..) => Kind::Number { decimals: 2, unit: "°C", min: -1500, max: 1500 },
                    Self::HoldMinimumPower(..) => Kind::Switch,
                    Self::StartBoost(..) => Kind::Switch,
                    Self::MinimumPower(..) => Kind::Number { decimals: 2, unit: "%", min: 0, max: 10000 },
                    Self::MaximumPower(..) => Kind::Number { decimals: 2, unit: "%", min: 0, max: 10000 },
                    Self::FallbackPower(..) => Kind::Number { decimals: 2, unit: "%", min: 0, max: 10000 },
                    Self::ChartMaximumSpeed(..) => Kind::Number { decimals: 0, unit: "rpm", min: 0, max: 65535 },
                    Self::Mode(..) => Kind::Mode,
                    Self::PowerPreset(..) => Kind::Number { decimals: 2, unit: "%", min: 0, max: 10000 },
                    Self::Source(..) => Kind::Source,
                    Self::TargetTemperature(..) => Kind::Number { decimals: 2, unit: "°C", min: -32768, max: 32767 },
                    Self::FactorP(..) => Kind::Number { decimals: 0, unit: "", min: 0, max: 65535 },
                    Self::FactorI(..) => Kind::Number { decimals: 0, unit: "", min: 0, max: 65535 },
                    Self::FactorD(..) => Kind::Number { decimals: 0, unit: "", min: 0, max: 65535 },
                    Self::ResetTime(..) => Kind::Number { decimals: 1, unit: "s", min: 0, max: 65535 },
                    Self::Hysteresis(..) => Kind::Number { decimals: 2, unit: "K", min: 0, max: 65535 },
                    Self::StartupTemperature(..) => Kind::Number { decimals: 2, unit: "°C", min: -32768, max: 32767 },
                    Self::CurveTemperature(..) => Kind::Number { decimals: 2, unit: "°C", min: -32768, max: 32767 },
                    Self::CurvePower(..) => Kind::Number { decimals: 2, unit: "%", min: 0, max: 10000 },
                    $($kind)*
                }
            }
        }
        impl fmt::Display for Setting {
            fn fmt(&self, $out: &mut fmt::Formatter<'_>) -> fmt::Result {
                match *self {
                    Self::FlowPulsesPerLitre => $out.write_str("flow.pulses-per-litre"),
                    Self::FlowCorrection => $out.write_str("flow.correction"),
                    Self::TemperatureOffset(sensor) => write!($out, "sensor{}.offset", sensor.number()),
                    Self::HoldMinimumPower(fan) => write!($out, "fan{}.hold-minimum-power", fan.number()),
                    Self::StartBoost(fan) => write!($out, "fan{}.start-boost", fan.number()),
                    Self::MinimumPower(fan) => write!($out, "fan{}.minimum-power", fan.number()),
                    Self::MaximumPower(fan) => write!($out, "fan{}.maximum-power", fan.number()),
                    Self::FallbackPower(fan) => write!($out, "fan{}.fallback-power", fan.number()),
                    Self::ChartMaximumSpeed(fan) => write!($out, "fan{}.chart-maximum-speed", fan.number()),
                    Self::Mode(fan) => write!($out, "fan{}.mode", fan.number()),
                    Self::PowerPreset(fan) => write!($out, "fan{}.power", fan.number()),
                    Self::Source(fan) => write!($out, "fan{}.source", fan.number()),
                    Self::TargetTemperature(fan) => write!($out, "fan{}.target-temperature", fan.number()),
                    Self::FactorP(fan) => write!($out, "fan{}.factor-p", fan.number()),
                    Self::FactorI(fan) => write!($out, "fan{}.factor-i", fan.number()),
                    Self::FactorD(fan) => write!($out, "fan{}.factor-d", fan.number()),
                    Self::ResetTime(fan) => write!($out, "fan{}.reset-time", fan.number()),
                    Self::Hysteresis(fan) => write!($out, "fan{}.hysteresis", fan.number()),
                    Self::StartupTemperature(fan) => write!($out, "fan{}.startup-temperature", fan.number()),
                    Self::CurveTemperature(fan, point) => write!($out, "fan{}.curve{}.temperature", fan.number(), point.number()),
                    Self::CurvePower(fan, point) => write!($out, "fan{}.curve{}.power", fan.number(), point.number()),
                    $($display)*
                }
            }
        }
    };
}

impl Setting {
    fn controller_key(parts: &[&str]) -> Option<Self> {
        match parts {
            ["flow", "pulses-per-litre"] => Some(Self::FlowPulsesPerLitre),
            ["flow", "correction"] => Some(Self::FlowCorrection),
            [sensor, "offset"] => Some(Self::TemperatureOffset(TemperatureSensor::from_number(numbered(sensor, "sensor")?)?)),
            [fan, "hold-minimum-power"] => Some(Self::HoldMinimumPower(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "start-boost"] => Some(Self::StartBoost(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "minimum-power"] => Some(Self::MinimumPower(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "maximum-power"] => Some(Self::MaximumPower(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "fallback-power"] => Some(Self::FallbackPower(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "chart-maximum-speed"] => Some(Self::ChartMaximumSpeed(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "mode"] => Some(Self::Mode(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "power"] => Some(Self::PowerPreset(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "source"] => Some(Self::Source(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "target-temperature"] => Some(Self::TargetTemperature(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "factor-p"] => Some(Self::FactorP(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "factor-i"] => Some(Self::FactorI(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "factor-d"] => Some(Self::FactorD(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "reset-time"] => Some(Self::ResetTime(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "hysteresis"] => Some(Self::Hysteresis(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, "startup-temperature"] => Some(Self::StartupTemperature(Fan::from_number(numbered(fan, "fan")?)?)),
            [fan, curve, "temperature"] => Some(Self::CurveTemperature(Fan::from_number(numbered(fan, "fan")?)?, CurvePoint::from_number(numbered(curve, "curve")?)?)),
            [fan, curve, "power"] => Some(Self::CurvePower(Fan::from_number(numbered(fan, "fan")?)?, CurvePoint::from_number(numbered(curve, "curve")?)?)),
            _ => None,
        }
    }

    fn controller_fields() -> Vec<Self> {
        let mut fields = Vec::new();
        fields.push(Self::FlowPulsesPerLitre);
        fields.push(Self::FlowCorrection);
        for sensor in TemperatureSensor::all() {
            fields.push(Self::TemperatureOffset(sensor));
        }
        for fan in Fan::all() {
            fields.push(Self::HoldMinimumPower(fan));
            fields.push(Self::StartBoost(fan));
            fields.push(Self::MinimumPower(fan));
            fields.push(Self::MaximumPower(fan));
            fields.push(Self::FallbackPower(fan));
            fields.push(Self::ChartMaximumSpeed(fan));
        }
        for fan in Fan::all() {
            fields.push(Self::Mode(fan));
            fields.push(Self::PowerPreset(fan));
            fields.push(Self::Source(fan));
            fields.push(Self::TargetTemperature(fan));
            fields.push(Self::FactorP(fan));
            fields.push(Self::FactorI(fan));
            fields.push(Self::FactorD(fan));
            fields.push(Self::ResetTime(fan));
            fields.push(Self::Hysteresis(fan));
            fields.push(Self::StartupTemperature(fan));
            fields.extend(CurvePoint::all().map(|point| Self::CurveTemperature(fan, point)));
            fields.extend(CurvePoint::all().map(|point| Self::CurvePower(fan, point)));
        }
        fields
    }

    pub fn controller_output(self) -> Option<Fan> {
        match self {
            Self::HoldMinimumPower(fan) => Some(fan),
            Self::StartBoost(fan) => Some(fan),
            Self::MinimumPower(fan) => Some(fan),
            Self::MaximumPower(fan) => Some(fan),
            Self::FallbackPower(fan) => Some(fan),
            Self::ChartMaximumSpeed(fan) => Some(fan),
            Self::Mode(fan) => Some(fan),
            Self::PowerPreset(fan) => Some(fan),
            Self::Source(fan) => Some(fan),
            Self::TargetTemperature(fan) => Some(fan),
            Self::FactorP(fan) => Some(fan),
            Self::FactorI(fan) => Some(fan),
            Self::FactorD(fan) => Some(fan),
            Self::ResetTime(fan) => Some(fan),
            Self::Hysteresis(fan) => Some(fan),
            Self::StartupTemperature(fan) => Some(fan),
            Self::CurveTemperature(fan, _) => Some(fan),
            Self::CurvePower(fan, _) => Some(fan),
            _ => None,
        }
    }

    pub fn demo_defaults() -> Vec<(Self, i32)> {
        let mut defaults = Vec::new();
        defaults.push((Self::FlowPulsesPerLitre, 169));
        for fan in Fan::all() {
            defaults.push((Self::MinimumPower(fan), 300));
            defaults.push((Self::MaximumPower(fan), 10000));
            defaults.push((Self::FallbackPower(fan), 10000));
            defaults.push((Self::ChartMaximumSpeed(fan), 2000));
            defaults.push((Self::TargetTemperature(fan), 3500));
            defaults.push((Self::FactorP(fan), 1400));
            defaults.push((Self::FactorI(fan), 1200));
            defaults.push((Self::ResetTime(fan), 40));
            defaults.push((Self::Hysteresis(fan), 20));
            defaults.push((Self::StartupTemperature(fan), 1350));
        }
        defaults
    }
}
