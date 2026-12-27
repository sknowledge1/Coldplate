#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlarmField {
    Buzzer,
    Blink,
    Flow,
    FlowLimit,
    FullPump,
    Coolant,
    CoolantLimit,
    Fan,
}

impl AlarmField {
    pub const ALL: [Self; 8] = [
        Self::Buzzer,
        Self::Blink,
        Self::Flow,
        Self::FlowLimit,
        Self::FullPump,
        Self::Coolant,
        Self::CoolantLimit,
        Self::Fan,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Buzzer => "buzzer",
            Self::Blink => "blink",
            Self::Flow => "flow",
            Self::FlowLimit => "flow-limit",
            Self::FullPump => "full-pump",
            Self::Coolant => "coolant",
            Self::CoolantLimit => "coolant-limit",
            Self::Fan => "fan",
        }
    }
}
