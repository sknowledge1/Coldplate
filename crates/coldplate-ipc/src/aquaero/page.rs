use std::time::Instant;

use coldplate_proto::aquaero::{Setting, Settings};

use super::{Outbox, Snapshot};
use crate::i18n::tr;
use crate::{AquaeroStatus, Request};

/// The aquaero a page belongs to. Another firmware, profile or right to write makes it another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub serial: String,
    pub status: AquaeroStatus,
    pub profile: Option<u8>,
    pub read_only: bool,
}

/// The settings of one aquaero as its pages show them: the last answer with every change since
/// laid over it.
pub struct Page {
    pub unit: Unit,
    /// The number of the last answer. A change has to name it.
    pub read: u32,
    device: Snapshot,
    /// What the aquaero has once the request under way is answered. Missing with an older service.
    base: Option<Settings>,
    shown: Snapshot,
    settings: Option<Settings>,
    outbox: Outbox,
    /// The number of a reading under way. Nothing is sent until it is answered.
    pub reading: Option<u32>,
    /// What waits goes out as soon as it can, without the pause for more changes.
    pub hurried: bool,
    /// Whether the last thing that happened is an answered change.
    pub applied: bool,
}

pub enum Undo {
    Nothing,
    /// The last changes had not left the page.
    TakenBack,
    Send,
}

pub enum Answer {
    Applied,
    /// The page has to be read again. `unsent` tells that a later change was given up too.
    Refused {
        problem: String,
        unsent: bool,
    },
}

impl Page {
    pub fn new(unit: Unit, read: u32, device: Snapshot) -> Self {
        let base = device.settings();
        Self {
            unit,
            read,
            shown: device.clone(),
            device,
            settings: base.clone(),
            base,
            outbox: Outbox::default(),
            reading: None,
            hurried: false,
            applied: false,
        }
    }

    pub fn shown(&self) -> &Snapshot {
        &self.shown
    }

    pub fn settings(&self) -> Option<&Settings> {
        self.settings.as_ref()
    }

    pub fn editable(&self) -> bool {
        self.base.is_some() && self.device.writable
    }

    /// Whether a change is on its way or still waits.
    pub fn busy(&self) -> bool {
        !self.outbox.is_empty()
    }

    pub fn asks(&self, query: u32) -> bool {
        self.outbox.asks(query) || self.reading == Some(query)
    }

    pub fn is_sent(&self) -> bool {
        self.outbox.is_sent()
    }

    /// Whether a change was made that no request holds yet.
    pub fn holds_back(&self) -> bool {
        self.outbox.waiting().next().is_some()
    }

    /// When the waiting changes go out, if nothing else has to be answered first.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let due = self.outbox.due().filter(|_| self.reading.is_none())?;
        Some(if self.hurried { now } else { due })
    }

    fn show(&mut self, settings: Settings) {
        // The layout is the one of the answer, so these settings can always be shown.
        if let Ok(shown) = self.device.with_settings(&settings) {
            self.shown = shown;
        }
        self.settings = Some(settings);
    }

    /// Takes all of these values or none.
    pub fn change(&mut self, changes: &[(Setting, i32)], now: Instant) -> Result<(), String> {
        let (Some(base), Some(model), true) = (&self.base, self.device.model(), self.editable())
        else {
            return Err(tr("Coldplate can only read these aquaero settings."));
        };
        let mut all: Vec<(Setting, i32)> = self
            .outbox
            .waiting()
            .filter(|(waiting, _)| changes.iter().all(|(changed, _)| changed != waiting))
            .collect();
        all.extend(changes);
        let after = base.with_changes(model, &all).map_err(|e| e.to_string())?;
        if self.settings.as_ref() == Some(&after) {
            return Ok(());
        }
        for &(setting, value) in changes {
            if base.get(setting) == value {
                self.outbox.unset(setting);
            } else {
                self.outbox.set(setting, value, now);
            }
        }
        self.applied = false;
        self.show(after);
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        self.holds_back()
            || (self.editable()
                && !self.busy()
                && self.reading.is_none()
                && self
                    .device
                    .undo()
                    .is_some_and(|changes| !changes.is_empty()))
    }

    /// The step back over everything since the last save, or over what has not left the page.
    pub fn undo(&mut self, now: Instant) -> Undo {
        if self.outbox.take_back() {
            self.hurried = false;
            if let Some(base) = self.base.clone() {
                self.show(base);
            }
            return Undo::TakenBack;
        }
        if !self.can_undo() {
            return Undo::Nothing;
        }
        let (Some(base), Some(before)) = (&self.base, self.device.previous_settings()) else {
            return Undo::Nothing;
        };
        // The values were on this aquaero before, so today's limits do not count.
        for (setting, value) in base.differences(&before) {
            self.outbox.set(setting, value, now);
        }
        self.applied = false;
        self.show(before);
        Undo::Send
    }

    pub fn send(&mut self, query: u32) -> Option<Request> {
        if self.reading.is_some() {
            return None;
        }
        let request = self.outbox.send(&self.unit.serial, self.read, query)?;
        self.hurried = false;
        self.base.clone_from(&self.settings);
        Some(request)
    }

    /// Whether an answer comes from another profile, which a waiting change was not made for. Both
    /// can hold the same settings.
    fn switched(&self, device: &Snapshot) -> bool {
        self.holds_back() && device.profile != self.device.profile
    }

    /// Takes a new reading. A waiting change stays unless another program changed the same setting.
    pub fn renewed(&mut self, query: u32, device: Snapshot) -> Result<(), String> {
        let switched = self.switched(&device);
        let before = std::mem::replace(&mut self.base, device.settings());
        self.reading = None;
        self.read = query;
        self.applied &= before == self.base;
        self.shown = device.clone();
        self.settings.clone_from(&self.base);
        self.device = device;
        let waiting: Vec<_> = self.outbox.waiting().collect();
        if waiting.is_empty() {
            return Ok(());
        }
        if switched {
            self.outbox.take_back();
            return Err(tr(
                "The aquaero loaded another profile. Your last change was not sent.",
            ));
        }
        let after = match (&before, &self.base, self.device.model()) {
            (Some(before), Some(base), Some(model))
                if self.editable()
                    && waiting.iter().all(|&(s, _)| base.get(s) == before.get(s)) =>
            {
                base.with_changes(model, &waiting).ok()
            }
            _ => None,
        };
        let Some(after) = after else {
            self.outbox.take_back();
            return Err(tr(
                "Another program changed the aquaero too. Your last change was not sent.",
            ));
        };
        self.show(after);
        Ok(())
    }

    pub fn answered(&mut self, query: u32, result: Result<Snapshot, String>) -> Answer {
        let result = result.and_then(|device| {
            if device.settings() != self.base {
                Err(tr(
                    "The aquaero did not confirm the change. Check the fan and read the settings again.",
                ))
            } else if self.switched(&device) {
                Err(tr("The aquaero loaded another profile."))
            } else {
                Ok(device)
            }
        });
        let waited = self.holds_back();
        self.outbox.answered(query, result.is_ok());
        match result {
            Ok(device) => {
                self.device = device;
                self.read = query;
                self.applied = !waited;
                if let Some(settings) = self.settings.clone() {
                    self.show(settings);
                }
                Answer::Applied
            }
            Err(problem) => Answer::Refused {
                problem,
                unsent: waited,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::GATHER;
    use super::super::tests::curve_report;
    use super::*;
    use crate::hex;

    const STATUS: AquaeroStatus = AquaeroStatus {
        structure: 1200,
        firmware: 2104,
        hardware: 6000,
    };

    fn setting(name: &str) -> Setting {
        name.parse().unwrap()
    }

    fn unit(hardware: u16) -> Unit {
        Unit {
            serial: "1".into(),
            status: AquaeroStatus { hardware, ..STATUS },
            profile: None,
            read_only: false,
        }
    }

    fn answer(settings: &Settings, before: Option<&Settings>, hardware: u16) -> Snapshot {
        let status = AquaeroStatus { hardware, ..STATUS };
        let mut snapshot = Snapshot::read(status, settings).unwrap();
        snapshot.writable = true;
        snapshot.previous_report = before.map(|before| hex::encode(before.as_report()));
        snapshot
    }

    fn first() -> Settings {
        Settings::from_report(&curve_report()).unwrap()
    }

    fn page() -> Page {
        Page::new(unit(6000), 1, answer(&first(), None, 6000))
    }

    fn sent(request: Option<Request>) -> (u32, Vec<(String, i32)>) {
        let Some(Request::ApplyAquaeroSettings { read, changes, .. }) = request else {
            panic!("{request:?}");
        };
        let changes = changes.into_iter().map(|c| (c.name, c.value)).collect();
        (read, changes)
    }

    fn refusal(answer: Answer) -> (String, bool) {
        match answer {
            Answer::Refused { problem, unsent } => (problem, unsent),
            Answer::Applied => panic!("not refused"),
        }
    }

    #[test]
    fn quick_changes_go_out_together_and_show_at_once() {
        let mut page = page();
        let now = Instant::now();
        page.change(&[(setting("preset1.power"), 4000)], now)
            .unwrap();
        let later = now + Duration::from_millis(400);
        page.change(&[(setting("fan1.source"), 0x5C)], later)
            .unwrap();
        page.change(&[(setting("preset1.power"), 5100)], later)
            .unwrap();
        assert_eq!(page.due(now), Some(later + GATHER));
        assert_eq!(page.shown().controllers.as_ref().unwrap().presets[0], 5100);
        let changes = vec![("fan1.source".into(), 0x5C), ("preset1.power".into(), 5100)];
        assert_eq!(sent(page.send(2)), (1, changes));

        page.change(&[(setting("preset2.power"), 6100)], later)
            .unwrap();
        let first = first();
        let done = first
            .with_changes(
                page.device.model().unwrap(),
                &[
                    (setting("fan1.source"), 0x5C),
                    (setting("preset1.power"), 5100),
                ],
            )
            .unwrap();
        assert!(page.send(3).is_none() && page.due(now).is_none());
        assert!(matches!(
            page.answered(2, Ok(answer(&done, Some(&first), 6000))),
            Answer::Applied
        ));
        let bank = page.shown().controllers.as_ref().unwrap();
        assert_eq!(bank.presets[..2], [5100, 6100]);
        assert!(page.busy() && !page.applied);
        assert_eq!(
            sent(page.send(3)),
            (2, vec![("preset2.power".into(), 6100)])
        );
    }

    #[test]
    fn a_value_set_back_by_hand_sends_nothing() {
        let mut page = page();
        let preset = setting("preset1.power");
        let stored = first().get(preset);
        page.change(&[(preset, 5100)], Instant::now()).unwrap();
        page.change(&[(preset, stored)], Instant::now()).unwrap();
        assert!(!page.busy() && page.send(2).is_none());
        assert_eq!(page.settings(), Some(&first()));
    }

    #[test]
    fn an_impossible_value_changes_nothing_and_keeps_what_waits() {
        let mut page = page();
        let now = Instant::now();
        page.change(&[(setting("preset1.power"), 5100)], now)
            .unwrap();
        let before = page.settings().cloned();
        for wrong in [
            [
                (setting("preset1.power"), 10_001),
                (setting("preset2.power"), 1),
            ],
            [
                (setting("fan1.minimum-power"), 9000),
                (setting("fan1.maximum-power"), 8000),
            ],
        ] {
            assert!(page.change(&wrong, now).is_err());
            assert_eq!(page.settings().cloned(), before);
        }
        assert_eq!(sent(page.send(2)).1, [("preset1.power".into(), 5100)]);
    }

    #[test]
    fn a_refused_change_is_not_sent_again_and_says_what_else_was_lost() {
        let mut page = page();
        let now = Instant::now();
        page.change(&[(setting("preset1.power"), 5100)], now)
            .unwrap();
        page.send(2).unwrap();
        assert_eq!(
            refusal(page.answered(2, Err("No.".into()))),
            ("No.".into(), false)
        );
        assert!(!page.busy() && page.send(3).is_none());

        let mut page = super::tests::page();
        page.change(&[(setting("preset1.power"), 5100)], now)
            .unwrap();
        page.send(2).unwrap();
        page.change(&[(setting("preset2.power"), 5100)], now)
            .unwrap();
        assert_eq!(
            refusal(page.answered(2, Err("No.".into()))),
            ("No.".into(), true)
        );
        assert!(!page.busy());
    }

    #[test]
    fn another_programs_change_stays_and_only_the_same_setting_is_given_up() {
        let mut page = page();
        let now = Instant::now();
        let model = page.device.model().unwrap();
        let elsewhere = |name, value| {
            first()
                .with_changes(model, &[(setting(name), value)])
                .unwrap()
        };
        page.reading = Some(2);
        page.change(&[(setting("preset1.power"), 5100)], now)
            .unwrap();
        assert!(page.due(now).is_none() && page.send(3).is_none());
        let theirs = elsewhere("preset2.power", 7000);
        page.renewed(2, answer(&theirs, None, 6000)).unwrap();
        assert_eq!(
            page.shown().controllers.as_ref().unwrap().presets[..2],
            [5100, 7000]
        );
        assert_eq!(
            sent(page.send(3)),
            (2, vec![("preset1.power".into(), 5100)])
        );

        let mut page = super::tests::page();
        page.reading = Some(2);
        page.change(&[(setting("preset2.power"), 5100)], now)
            .unwrap();
        assert!(page.renewed(2, answer(&theirs, None, 6000)).is_err());
        assert_eq!(page.settings(), Some(&theirs));
        assert!(!page.busy());
    }

    #[test]
    fn a_waiting_change_does_not_follow_to_another_profile_with_the_same_settings() {
        let now = Instant::now();
        let change = |name| [(setting(name), 5100)];
        let on = |profile, settings: &Settings| {
            let mut device = answer(settings, None, 6000);
            device.profile = Some(profile);
            device
        };
        let first = first();
        for (profile, waits) in [(1, true), (2, false)] {
            let mut page = Page::new(unit(6000), 1, on(1, &first));
            page.reading = Some(2);
            page.change(&change("preset1.power"), now).unwrap();
            assert_eq!(page.renewed(2, on(profile, &first)).is_ok(), waits);
            assert_eq!(page.send(3).is_some(), waits);

            let mut page = Page::new(unit(6000), 1, on(1, &first));
            page.change(&change("preset1.power"), now).unwrap();
            page.send(2).unwrap();
            page.change(&change("preset2.power"), now).unwrap();
            let model = page.device.model().unwrap();
            let done = first.with_changes(model, &change("preset1.power")).unwrap();
            match page.answered(2, Ok(on(profile, &done))) {
                Answer::Applied => assert!(waits),
                Answer::Refused { unsent, .. } => assert!(unsent && !waits),
            }
            assert_eq!(page.send(3).is_some(), waits);
        }
    }

    #[test]
    fn an_answer_with_other_settings_than_expected_is_a_refusal() {
        let mut page = page();
        page.change(&[(setting("preset1.power"), 5100)], Instant::now())
            .unwrap();
        page.send(2).unwrap();
        let (problem, _) = refusal(page.answered(2, Ok(answer(&first(), None, 6000))));
        assert!(problem.starts_with("The aquaero did not confirm the change."));
    }

    #[test]
    fn undo_takes_back_what_waits_first_and_then_everything_since_the_last_save() {
        let mut page = page();
        let now = Instant::now();
        assert!(!page.can_undo());
        let first = first();
        let done = first
            .with_changes(
                page.device.model().unwrap(),
                &[(setting("preset1.power"), 5100)],
            )
            .unwrap();
        page.change(&[(setting("preset1.power"), 5100)], now)
            .unwrap();
        page.send(2).unwrap();
        assert!(!page.can_undo());
        page.answered(2, Ok(answer(&done, Some(&first), 6000)));
        assert!(page.applied && page.can_undo());

        page.change(&[(setting("preset2.power"), 100)], now)
            .unwrap();
        assert!(matches!(page.undo(now), Undo::TakenBack));
        assert_eq!(page.settings(), Some(&done));
        assert!(!page.busy());

        assert!(matches!(page.undo(now), Undo::Send));
        assert_eq!(page.settings(), Some(&first));
        let stored = first.get(setting("preset1.power"));
        assert_eq!(
            sent(page.send(3)),
            (2, vec![("preset1.power".into(), stored)])
        );
        page.answered(3, Ok(answer(&first, Some(&done), 6000)));
        assert!(page.can_undo());
        page.undo(now);
        assert_eq!(page.settings(), Some(&done));
    }

    #[test]
    fn an_older_service_and_a_page_that_is_only_shown_take_no_change() {
        let mut old = answer(&first(), None, 6000);
        old.report = None;
        let mut shown = answer(&first(), None, 6000);
        shown.writable = false;
        for device in [old, shown] {
            let mut page = Page::new(unit(6000), 1, device);
            assert!(!page.editable() && !page.can_undo());
            let change = [(setting("preset1.power"), 5100)];
            assert!(page.change(&change, Instant::now()).is_err());
            assert!(!page.busy());
        }
    }

    #[test]
    fn an_aquaero_5_takes_only_its_own_settings() {
        let mut page = Page::new(unit(5600), 1, answer(&first(), None, 5600));
        let now = Instant::now();
        for (name, value) in [("preset1.power", 5100), ("fan4.control", 2)] {
            page.change(&[(setting(name), value)], now).unwrap();
        }
        for (name, value) in [
            ("fan1.control", 2),
            ("fan1.fuse-current", 900),
            ("relay.source", 0x40),
        ] {
            assert!(
                page.change(&[(setting(name), value)], now).is_err(),
                "{name}"
            );
        }
    }
}
