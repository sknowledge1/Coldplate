use coldplate_ipc::graph::Kind;

/// Lines on a square of 24, drawn beside the formula in a block's heading.
pub(super) fn glyph(kind: &Kind) -> &'static str {
    match kind {
        Kind::Comment { .. } => "M4 5 L20 5 L20 16 L11 16 L7 20 L7 16 L4 16 Z",
        Kind::Source { .. } => "M9 4 L20 4 L20 20 L9 20 M3 12 L14 12 M10 8 L14 12 L10 16",
        Kind::Constant { .. } => {
            "M4 8 C4.500 5.500 6 5 8 5 L20 5 M9 5 L9 19 M16 5 L16 16 C16 19 18 19.500 20 18"
        }
        Kind::Process { .. } => "M3 5 L21 5 L21 19 L3 19 Z M3 9 L21 9",
        Kind::Random { .. } => {
            "M3 7 L7 7 L16 17 L21 17 M18 14 L21 17 L18 20 M3 17 L7 17 L16 7 L21 7 M18 4 L21 7 L18 10"
        }
        Kind::Ramp => "M4 4 L4 20 L20 20 M4 20 L19 6",
        Kind::Triangle => "M3 18 L9 6 L15 18 L21 6",
        Kind::Square => "M3 18 L3 6 L10 6 L10 18 L17 18 L17 6 L21 6",
        Kind::Sawtooth => "M3 18 L11 6 L11 18 L20 6 L20 18",
        Kind::Sine | Kind::Sin => "M3 12 C6 2 9 2 12 12 C15 22 18 22 21 12",
        Kind::Counter => "M5 9 L20 9 M4 15 L19 15 M10 4 L8 20 M16 4 L14 20",
        Kind::Add => "M12 5 L12 19 M5 12 L19 12",
        Kind::Subtract => "M5 12 L19 12",
        Kind::Multiply => "M6 6 L18 18 M18 6 L6 18",
        Kind::Divide => "M5 12 L19 12 M12 5.500 L12 7 M12 17 L12 18.500",
        Kind::Smaller => "M12 4 L12 15 M7 10 L12 15 L17 10 M5 20 L19 20",
        Kind::Larger => "M12 20 L12 9 M7 14 L12 9 L17 14 M5 4 L19 4",
        Kind::Mean => "M5 12 C5 3 19 3 19 12 C19 21 5 21 5 12 M5 20 L19 4",
        Kind::Round { .. } => "M8 20 L8 4 M4 8 L8 4 L12 8 M16 4 L16 20 M12 16 L16 20 L20 16",
        Kind::Table { .. } => "M4 4 L4 20 L20 20 M7 16 L11 10 L14 13 L19 5",
        Kind::Logarithm => "M4 4 L4 20 L20 20 M6 19 C7 10 12 7 20 6",
        Kind::Power => "M4 4 L4 20 L20 20 M5 18 C13 18 17 14 19 5",
        Kind::Cos => "M3 5 C8 5 8 19 12 19 C16 19 16 5 21 5",
        Kind::Tan => "M4 20 C10 19 10 14 12 12 C14 10 14 5 20 4",
        Kind::SquareRoot => "M3 13 L6 12 L10 19 L14 5 L21 5",
        Kind::Peak { .. } => "M3 18 L9 18 L12 7 L15 18 L21 18 M8 3 L16 3",
        Kind::Lowest { .. } => "M3 6 L9 6 L12 17 L15 6 L21 6 M8 21 L16 21",
        Kind::Average { .. } => "M3 12 L21 12 M3 16 L8 6 L13 18 L18 7",
        Kind::LowPass { .. } => "M3 7 L11 7 C15 7 16 12 17 19 M3 19 L21 19",
        Kind::Trend { .. } => "M3 17 L9 11 L13 15 L21 6 M15 6 L21 6 L21 12",
        Kind::Limit { .. } => "M3 5 L21 5 M3 19 L21 19 M5 16 L10 16 L14 8 L19 8",
        Kind::Rate { .. } => "M4 19 L10 19 L15 6 L20 6",
        Kind::Less => "M18 5 L6 12 L18 19",
        Kind::LessOrEqual => "M18 4 L6 10 L18 16 M6 20 L18 20",
        Kind::Equal => "M5 9 L19 9 M5 15 L19 15",
        Kind::GreaterOrEqual => "M6 4 L18 10 L6 16 M6 20 L18 20",
        Kind::Greater => "M6 5 L18 12 L6 19",
        Kind::NotEqual => "M5 9 L19 9 M5 15 L19 15 M16 4 L8 20",
        Kind::Hysteresis { .. } => "M3 19 L15 19 L15 5 M21 5 L9 5 L9 19",
        Kind::And => "M5 5 L12 5 C21 5 21 19 12 19 L5 19 Z",
        Kind::Or => "M4 5 C14 5 18 8 21 12 C18 16 14 19 4 19 C8 14 8 10 4 5 Z",
        Kind::Not => "M4 5 L17 12 L4 19 Z M18 12 L21 12",
        Kind::Switch => "M3 12 L8 12 L18 6 L21 6 M17 18 L21 18",
        Kind::Memory => "M3 19 L7 19 L7 12 L14 12 L14 5 L21 5",
        Kind::Trigger => "M13 3 L6 13 L12 13 L11 21 L18 11 L12 11 Z",
        Kind::Storage => "M5 4 L19 4 L19 20 L5 20 Z M9 4 L9 10 L15 10 L15 4",
        Kind::OnDelay { .. } => {
            "M12 4 C22.500 4 22.500 20 12 20 C1.500 20 1.500 4 12 4 M12 8 L12 12 L16 14"
        }
        Kind::OffDelay { .. } => {
            "M12 4 C22.500 4 22.500 20 12 20 C1.500 20 1.500 4 12 4 M12 8 L12 12 L8 14"
        }
        Kind::Out => "M13 4 L4 4 L4 20 L13 20 M9 12 L21 12 M17 8 L21 12 L17 16",
    }
}
