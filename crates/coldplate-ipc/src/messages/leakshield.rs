pub const LEAKSHIELD_FEED_SINCE: u32 = 25;

enum Request {
    SetLeakshieldFeed {
        serial: String,
        revision: u64,
        sources: Option<leakshield::Sources>,
    },
}
