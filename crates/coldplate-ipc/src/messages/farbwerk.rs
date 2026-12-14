pub const FARBWERK_360_RETURN_SINCE: u32 = 55;
pub const FARBWERK_360_SLOTS_SINCE: u32 = 53;
pub const FARBWERK_360_OFFSETS_SINCE: u32 = 24;
pub const FARBWERK_360_SINCE: u32 = 23;

enum Request {
    Farbwerk360Settings {
        serial: String,
        query: u32,
        edit: Option<farbwerk::Edit>,
    },
}

enum Event {
    Farbwerk360Settings {
        serial: String,
        query: u32,
        result: Result<farbwerk::Snapshot, String>,
    },
}
