#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowSensorType {
    HighFlow2,
    HighFlowLt,
    HighFlow,
    Digmesa56,
    Digmesa33,
}

impl FlowSensorType {
    pub const ALL: [Self; 5] = [
        Self::HighFlow2,
        Self::HighFlowLt,
        Self::HighFlow,
        Self::Digmesa56,
        Self::Digmesa33,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::HighFlow2 => "Aqua Computer high flow 2 (53292)",
            Self::HighFlowLt => "Aqua Computer high flow LT (53291)",
            Self::HighFlow => "Aqua Computer high flow (53068)",
            Self::Digmesa56 => "Digmesa 5.6 mm (53061)",
            Self::Digmesa33 => "Digmesa 3.3 mm (53024)",
        }
    }

    fn pulses(self) -> [[u16; 2]; 2] {
        match self {
            Self::HighFlow2 => [[144, 148], [147, 151]],
            Self::HighFlowLt => [[164, 173], [167, 177]],
            Self::HighFlow => [[153, 159], [157, 163]],
            Self::Digmesa56 => [[256, 256], [262, 262]],
            Self::Digmesa33 => [[509, 509], [522, 522]],
        }
    }

    pub fn minds_fittings(self) -> bool {
        self.pulses().iter().any(|row| row[0] != row[1])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coolant {
    DpUltra,
    Water,
}

impl Coolant {
    pub const ALL: [Self; 2] = [Self::DpUltra, Self::Water];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowSensorChoice {
    pub sensor: FlowSensorType,
    pub coolant: Coolant,
    pub small_fittings: bool,
}

impl FlowSensorChoice {
    pub fn pulses(self) -> u16 {
        let coolant = match self.coolant {
            Coolant::Water => 0,
            Coolant::DpUltra => 1,
        };
        self.sensor.pulses()[coolant][usize::from(self.small_fittings)]
    }

    pub fn from_pulses(pulses: u16, small_fittings: bool) -> Option<Self> {
        let mut found = None;
        for sensor in FlowSensorType::ALL {
            for coolant in Coolant::ALL {
                for small in [small_fittings, !small_fittings] {
                    let choice = Self {
                        sensor,
                        coolant,
                        small_fittings: small,
                    };
                    if choice.pulses() == pulses && found.is_none() {
                        found = Some(choice);
                    }
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(sensor: FlowSensorType, coolant: Coolant, small_fittings: bool) -> FlowSensorChoice {
        FlowSensorChoice {
            sensor,
            coolant,
            small_fittings,
        }
    }

    #[test]
    fn gives_the_pulses_seen_written_for_each_choice() {
        use Coolant::{DpUltra, Water};
        use FlowSensorType::*;
        let seen = [
            (HighFlow2, [144, 148, 147, 151]),
            (HighFlowLt, [164, 173, 167, 177]),
            (HighFlow, [153, 159, 157, 163]),
            (Digmesa56, [256, 256, 262, 262]),
            (Digmesa33, [509, 509, 522, 522]),
        ];
        for (sensor, pulses) in seen {
            let worked_out = [
                choice(sensor, Water, false).pulses(),
                choice(sensor, Water, true).pulses(),
                choice(sensor, DpUltra, false).pulses(),
                choice(sensor, DpUltra, true).pulses(),
            ];
            assert_eq!(worked_out, pulses, "{}", sensor.name());
        }
    }
}
