pub const AQUASTREAM_XT_SETTINGS_SINCE: u32 = 56;

enum Request {
    AquastreamXtSettings {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edit: Option<aquastream_xt::Edit>,
    },
}

enum Event {
    AquastreamXtSettings {
        serial: String,
        query: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        original: Option<u8>,
        report: Result<String, String>,
    },
}
