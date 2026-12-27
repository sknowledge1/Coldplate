pub const AQUAERO_4_NAMES_SINCE: u32 = 75;

enum Request {
    ReadAquaero4Names {
        serial: String,
        query: u32,
    },
    SetAquaero4Names {
        serial: String,
        query: u32,
        edit: Aquaero4Edit,
    },
}

enum Event {
    Aquaero4Names {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<Aquaero4Outcome>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        note: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        names: Option<Box<Aquaero4Names>>,
    },
}
