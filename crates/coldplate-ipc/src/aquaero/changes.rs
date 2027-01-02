use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use coldplate_proto::aquaero::Setting;

use crate::{Request, SettingChange};

/// How long a page waits for another change before it sends one.
pub const GATHER: Duration = Duration::from_secs(1);

/// What an aquaero page changed and the service has not confirmed. After a lost connection the
/// page starts with an empty one.
#[derive(Debug, Default)]
pub struct Outbox {
    waiting: BTreeMap<String, (Setting, i32)>,
    changed: Option<Instant>,
    sent: Option<u32>,
}

impl Outbox {
    /// A later value for the same setting replaces the earlier one.
    pub fn set(&mut self, setting: Setting, value: i32, now: Instant) {
        self.waiting.insert(setting.to_string(), (setting, value));
        self.changed = Some(now);
    }

    /// For a value that is back at what the aquaero has once the request under way is answered.
    pub fn unset(&mut self, setting: Setting) {
        self.waiting.remove(&setting.to_string());
        if self.waiting.is_empty() {
            self.changed = None;
        }
    }

    /// Whether there was anything to take back that no request holds yet.
    pub fn take_back(&mut self) -> bool {
        self.changed = None;
        !std::mem::take(&mut self.waiting).is_empty()
    }

    /// What no request holds yet.
    pub fn waiting(&self) -> impl Iterator<Item = (Setting, i32)> {
        self.waiting.values().copied()
    }

    pub fn is_sent(&self) -> bool {
        self.sent.is_some()
    }

    pub fn asks(&self, query: u32) -> bool {
        self.sent == Some(query)
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty() && self.sent.is_none()
    }

    /// When the next request may go out. Nothing is due while one has no answer.
    pub fn due(&self) -> Option<Instant> {
        self.changed
            .filter(|_| self.sent.is_none())
            .map(|changed| changed + GATHER)
    }

    /// `read` is the answer the page shows. Also sends early, such as when the page closes.
    pub fn send(&mut self, serial: &str, read: u32, query: u32) -> Option<Request> {
        if self.sent.is_some() || self.waiting.is_empty() {
            return None;
        }
        self.sent = Some(query);
        self.changed = None;
        Some(Request::ApplyAquaeroSettings {
            serial: serial.to_owned(),
            read,
            query,
            changes: std::mem::take(&mut self.waiting)
                .into_iter()
                .map(|(name, (_, value))| SettingChange { name, value })
                .collect(),
        })
    }

    /// Whether the answer belongs to the last request. After a refusal nothing is sent again by
    /// itself, and what waited goes too, because it was chosen on settings that may be gone.
    pub fn answered(&mut self, query: u32, accepted: bool) -> bool {
        if self.sent != Some(query) {
            return false;
        }
        if accepted {
            self.sent = None;
        } else {
            *self = Self::default();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(name: &str) -> Setting {
        name.parse().unwrap()
    }

    fn values(request: Option<Request>) -> Vec<(String, i32)> {
        let Some(Request::ApplyAquaeroSettings { changes, .. }) = request else {
            panic!("{request:?}");
        };
        changes.into_iter().map(|c| (c.name, c.value)).collect()
    }

    #[test]
    fn values_gather_for_a_second_and_the_next_request_waits_for_the_answer() {
        let start = Instant::now();
        let mut outbox = Outbox::default();
        assert_eq!((outbox.due(), outbox.send("1", 1, 2)), (None, None));
        outbox.set(setting("preset1.power"), 4000, start);
        let later = start + Duration::from_millis(300);
        outbox.set(setting("preset1.power"), 5000, later);
        outbox.set(setting("fan1.source"), 0x5C, later);
        assert_eq!(outbox.due(), Some(later + GATHER));
        assert_eq!(
            values(outbox.send("1", 1, 2)),
            [("fan1.source".into(), 0x5C), ("preset1.power".into(), 5000)]
        );
        outbox.set(setting("preset1.power"), 6000, later);
        assert_eq!((outbox.due(), outbox.send("1", 1, 3)), (None, None));
        assert!(!outbox.answered(1, true));
        assert!(outbox.answered(2, true));
        assert_eq!(outbox.due(), Some(later + GATHER));
        assert_eq!(
            values(outbox.send("1", 2, 3)),
            [("preset1.power".into(), 6000)]
        );
        assert!(!outbox.is_empty());
        assert!(outbox.answered(3, true));
        assert!(outbox.is_empty());
    }

    #[test]
    fn a_value_set_back_and_one_taken_back_are_not_sent() {
        let now = Instant::now();
        let mut outbox = Outbox::default();
        outbox.set(setting("preset1.power"), 4000, now);
        outbox.set(setting("preset2.power"), 4000, now);
        outbox.unset(setting("preset1.power"));
        let left: Vec<_> = outbox.waiting().collect();
        assert_eq!(left, [(setting("preset2.power"), 4000)]);
        assert!(outbox.due().is_some());
        outbox.unset(setting("preset2.power"));
        assert_eq!((outbox.due(), outbox.send("1", 1, 2)), (None, None));

        outbox.set(setting("preset1.power"), 4000, now);
        assert!(outbox.send("1", 1, 2).is_some());
        assert!(!outbox.take_back());
        outbox.set(setting("preset1.power"), 5000, now);
        assert!(outbox.take_back());
        assert!(outbox.asks(2) && outbox.answered(2, true) && outbox.is_empty());
    }

    #[test]
    fn a_refusal_sends_nothing_again() {
        let now = Instant::now();
        let mut outbox = Outbox::default();
        outbox.set(setting("preset1.power"), 4000, now);
        assert!(outbox.send("1", 1, 2).is_some());
        outbox.set(setting("preset2.power"), 4000, now);
        assert!(outbox.answered(2, false));
        assert!(outbox.is_empty());
        assert_eq!((outbox.due(), outbox.send("1", 3, 4)), (None, None));
    }
}
