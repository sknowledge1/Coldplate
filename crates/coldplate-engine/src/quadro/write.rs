use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;

use coldplate_device::hidraw::{self, Found};
use coldplate_device::quadro::{Quadro, SAVE_DELAY};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::quadro::{Status, USB_PRODUCT_ID, USB_VENDOR_ID};

use super::Report;

pub(super) fn changed() -> String {
    tr("The QUADRO, its profile, settings or names changed. Read it again and review the change.")
}

pub(super) fn uncertain() -> String {
    tr("The save is unconfirmed. Read the QUADRO again before making another change.")
}

/// One write, and what a single undo goes back to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Change {
    pub original: Report,
    pub after: Report,
}

impl Change {
    pub fn then(&self, after: Report) -> Self {
        let undone = after == self.original;
        Self {
            original: if undone { &self.after } else { &self.original }.clone(),
            after,
        }
    }
}

/// Changes that arrive before the save. Without a list the save is on its way.
pub(super) struct Further {
    waiting: Mutex<Option<VecDeque<Change>>>,
    arrived: Condvar,
}

impl Default for Further {
    fn default() -> Self {
        Self {
            waiting: Mutex::new(Some(VecDeque::new())),
            arrived: Condvar::new(),
        }
    }
}

impl Further {
    pub fn add(&self, change: Change) -> bool {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(changes) = waiting.as_mut() else {
            return false;
        };
        changes.push_back(change);
        self.arrived.notify_all();
        true
    }

    pub(super) fn next(&self, within: Duration) -> Option<Change> {
        let waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let nothing =
            |waiting: &mut Option<VecDeque<_>>| waiting.as_ref().is_some_and(VecDeque::is_empty);
        let (mut waiting, _) = self
            .arrived
            .wait_timeout_while(waiting, within, nothing)
            .unwrap_or_else(PoisonError::into_inner);
        let next = waiting.as_mut()?.pop_front();
        if next.is_none() {
            *waiting = None;
        }
        next
    }
}

trait Port {
    fn check(&mut self) -> Result<(), String>;
    fn read(&self, like: &Report) -> Result<Report, String>;
    fn keep(&mut self, before: &Report, after: &Report) -> Result<(), String>;
    fn write_and_check(&mut self, settings: &Report) -> Result<(), String>;
    fn written(&self);
    /// Another change, or nothing once the save is due.
    fn next(&self) -> Option<Change>;
    fn save(&mut self) -> Result<(), String>;
}

fn ready(port: &mut impl Port, before: &Report, change: &Change) -> Result<(), String> {
    port.check()?;
    if port.read(before)? != *before {
        return Err(changed());
    }
    port.keep(&change.original, &change.after)?;
    port.check()?;
    if port.read(before)? != *before {
        return Err(changed());
    }
    Ok(())
}

fn apply(port: &mut impl Port, mut change: Change) -> Result<Change, String> {
    ready(port, &change.original, &change)?;
    let mut refused = None;
    loop {
        #[expect(
            clippy::disallowed_methods,
            reason = "a QUADRO write, once the original is kept and unchanged"
        )]
        port.write_and_check(&change.after)?;
        port.written();
        if matches!(change.after, Report::Names(_)) {
            break;
        }
        let Some(next) = port.next() else { break };
        if let Err(problem) = ready(port, &change.after, &next) {
            refused = Some(problem);
            break;
        }
        change = next;
    }
    let after = &change.after;
    port.check().map_err(|_| uncertain())?;
    if port.read(after).map_err(|_| uncertain())? != *after {
        return Err(uncertain());
    }
    // The Windows software sends no save after names.
    if matches!(after, Report::Settings(_)) {
        #[expect(
            clippy::disallowed_methods,
            reason = "the save, once the QUADRO write reads back"
        )]
        port.save()?;
        if port.read(after).map_err(|_| uncertain())? != *after {
            return Err(uncertain());
        }
        port.check().map_err(|_| uncertain())?;
    }
    refused.map_or(Ok(change), Err)
}

struct Hardware {
    found: Found,
    expected: Status,
    connection: Weak<()>,
    folder: PathBuf,
    device: Quadro,
    written: Arc<AtomicUsize>,
    further: Arc<Further>,
}

impl Hardware {
    fn current(&self) -> Result<(), String> {
        if self.connection.strong_count() == 0 {
            return Err(changed());
        }
        let nodes = hidraw::nodes(USB_VENDOR_ID).map_err(|e| e.to_string())?;
        let mut matching = nodes
            .iter()
            .filter(|f| f.product_id == USB_PRODUCT_ID && f.serial == self.found.serial);
        if matching.next() != Some(&self.found) || matching.next().is_some() {
            return Err(changed());
        }
        Ok(())
    }
}

impl Port for Hardware {
    fn check(&mut self) -> Result<(), String> {
        self.current()?;
        if !self
            .device
            .still_connected(&self.expected)
            .map_err(|e| e.to_string())?
        {
            return Err(changed());
        }
        self.current()
    }

    fn read(&self, like: &Report) -> Result<Report, String> {
        match like {
            Report::Settings(_) => self.device.read_settings().map(Report::Settings),
            Report::Names(_) => self.device.read_names().map(Report::Names),
        }
        .map_err(|e| e.to_string())
    }

    fn keep(&mut self, report: &Report, after: &Report) -> Result<(), String> {
        let target = coldplate_ipc::quadro::Target::from_status(&self.expected);
        match report {
            Report::Settings(settings) => {
                let backup = target.backup(settings)?;
                crate::profiles::keep_found(&self.folder, &target.folder(), settings.as_report())
                    .and_then(|_| {
                        crate::profiles::write_whole(&target.last_copy(&self.folder), &backup)
                    })
            }
            Report::Names(names) => {
                crate::profiles::keep_names(&self.folder, &target.folder(), names.as_report())
                    .map(|_| ())
            }
        }
        .and_then(|()| {
            super::undo::stage(
                &self.folder,
                &target,
                report.part(),
                report.bytes(),
                after.bytes(),
            )
        })
        .map_err(|e| {
            trf(
                "Could not keep the original QUADRO data. Nothing was written. {0}",
                &[&e],
            )
        })
    }

    fn write_and_check(&mut self, report: &Report) -> Result<(), String> {
        self.current()?;
        match report {
            #[expect(
                clippy::disallowed_methods,
                reason = "the service's one way to write a QUADRO's settings"
            )]
            Report::Settings(s) => self.device.write_settings(s),
            #[expect(
                clippy::disallowed_methods,
                reason = "the service's one way to write a QUADRO's names"
            )]
            Report::Names(n) => self.device.write_names(n),
        }
        .map_err(|e| format!("{} {e}", uncertain()))
    }

    fn written(&self) {
        self.written.fetch_add(1, Ordering::Relaxed);
    }

    fn next(&self) -> Option<Change> {
        self.further.next(SAVE_DELAY)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the save that follows a QUADRO write"
    )]
    fn save(&mut self) -> Result<(), String> {
        self.current().map_err(|_| uncertain())?;
        self.device
            .save()
            .map_err(|e| format!("{} {e}", uncertain()))
    }
}

pub(crate) fn open(node: &Path) -> Result<Quadro, String> {
    Quadro::open_for_service(node, true)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

pub(super) fn run(
    found: Found,
    expected: Status,
    connection: Weak<()>,
    folder: PathBuf,
    written: Arc<AtomicUsize>,
    further: Arc<Further>,
    change: Change,
) -> Result<Change, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    let device = open(node)?;
    let mut port = Hardware {
        found,
        expected,
        connection,
        folder,
        device,
        written,
        further,
    };
    apply(&mut port, change)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::quadro::{
        NAMES_REPORT_ID, NAMES_REPORT_LEN, Names, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting,
        Settings,
    };

    #[derive(PartialEq, Clone, Copy)]
    enum Failure {
        None,
        Backup,
        Restart,
        ProfileAfterSave,
        ReadBack,
        Interference,
        Save,
    }

    struct StandIn {
        live: Report,
        kept: Option<Report>,
        writes: usize,
        saves: usize,
        reported: Cell<bool>,
        failure: Failure,
        further: RefCell<VecDeque<Report>>,
        log: Vec<Report>,
    }

    fn apply(port: &mut StandIn, before: &Report, after: Report) -> Result<Report, String> {
        let change = Change {
            original: before.clone(),
            after,
        };
        super::apply(port, change).map(|done| done.after)
    }

    impl StandIn {
        fn new(failure: Failure) -> Self {
            let mut bytes = [0; SETTINGS_REPORT_LEN];
            bytes[0] = SETTINGS_REPORT_ID;
            bytes[2] = 3;
            seal_report(&mut bytes);
            Self {
                live: Report::Settings(Settings::from_report(&bytes).unwrap()),
                kept: None,
                writes: 0,
                saves: 0,
                reported: Cell::new(false),
                failure,
                further: RefCell::default(),
                log: Vec::new(),
            }
        }
    }

    impl Port for StandIn {
        fn check(&mut self) -> Result<(), String> {
            if self.writes > 0 {
                match self.failure {
                    Failure::Restart => return Err(changed()),
                    Failure::ProfileAfterSave if self.saves > 0 => return Err(changed()),
                    Failure::Interference => self.live = self.kept.clone().unwrap(),
                    _ => {}
                }
            }
            Ok(())
        }
        fn read(&self, _: &Report) -> Result<Report, String> {
            Ok(self.live.clone())
        }
        fn keep(&mut self, settings: &Report, _: &Report) -> Result<(), String> {
            if self.failure == Failure::Backup {
                return Err(changed());
            }
            self.kept = Some(settings.clone());
            Ok(())
        }
        fn write_and_check(&mut self, settings: &Report) -> Result<(), String> {
            assert!(self.kept.is_some());
            self.writes += 1;
            self.log.push(settings.clone());
            self.live = settings.clone();
            if self.failure == Failure::ReadBack {
                return Err(uncertain());
            }
            Ok(())
        }
        fn written(&self) {
            self.reported.set(true);
        }
        fn next(&self) -> Option<Change> {
            assert!(self.reported.get());
            let after = self.further.borrow_mut().pop_front()?;
            let done = Change {
                original: self.kept.clone().unwrap(),
                after: self.live.clone(),
            };
            Some(done.then(after))
        }
        fn save(&mut self) -> Result<(), String> {
            self.saves += 1;
            if self.failure == Failure::Save {
                return Err(uncertain());
            }
            Ok(())
        }
    }

    #[test]
    fn the_quadro_must_still_match_the_address_review_after_saving() {
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 3;
        bytes[3] = 28;
        bytes[0x3bd] = 1;
        seal_report(&mut bytes);
        let before = Report::Settings(Settings::from_report(&bytes).unwrap());
        let review = coldplate_ipc::quadro::AquabusReview { from: 28, to: 29 };
        let after = before
            .edit(
                &coldplate_ipc::Request::ApplyQuadroSettings {
                    serial: "demo".into(),
                    read: 1,
                    query: 2,
                    changes: vec![review.change()],
                    allow_low: false,
                    aquabus_review: Some(review),
                },
                None,
            )
            .unwrap();
        bytes[3] = 29;
        seal_report(&mut bytes);
        assert_eq!(after.bytes(), bytes);
        for (failure, saves, success) in [
            (Failure::None, 1, true),
            (Failure::ReadBack, 0, false),
            (Failure::Restart, 0, false),
            (Failure::Interference, 0, false),
            (Failure::ProfileAfterSave, 1, false),
        ] {
            let mut port = StandIn::new(failure);
            port.live = before.clone();
            let result = apply(&mut port, &before, after.clone());
            assert_eq!(port.kept, Some(before.clone()));
            assert_eq!(
                (port.writes, port.saves, result.is_ok()),
                (1, saves, success)
            );
            assert_eq!(port.reported.get(), failure != Failure::ReadBack);
        }
        bytes[3] = 28;
        bytes[0x3bd] = 2;
        seal_report(&mut bytes);
        let mut port = StandIn::new(Failure::None);
        port.live = Report::Settings(Settings::from_report(&bytes).unwrap());
        assert!(apply(&mut port, &before, after).is_err());
        assert_eq!((port.writes, port.saves), (0, 0));
        assert!(!port.reported.get());
    }

    #[test]
    fn a_one_slot_undo_after_a_restart_writes_back_every_byte_of_the_kept_report() {
        use super::super::undo::{recall, stage};
        use coldplate_ipc::quadro::{EffectSlot, Part, SlotRestore, Target};
        use coldplate_proto::quadro::{LedColour, LedController, LedField, Template};
        let dir = tempfile::tempdir().unwrap();
        let target = Target {
            serial: "00000-00004".into(),
            firmware: 1034,
            profile: Some(1),
            demo: false,
        };
        let mut bytes = [0; SETTINGS_REPORT_LEN];
        bytes[0] = SETTINGS_REPORT_ID;
        bytes[2] = 3;
        bytes[3] = 28;
        bytes[0x37..0x39].copy_from_slice(&5000u16.to_be_bytes());
        bytes[0x3bd] = 1;
        bytes[0x1d3..0x219]
            .copy_from_slice(&coldplate_proto::quadro::SingleColour::empty_slot().to_bytes());
        seal_report(&mut bytes);
        let led = LedController::from_number(2).unwrap();
        let mut scanner = Settings::from_report(&bytes)
            .unwrap()
            .with_effect(led, Template::Scanner, 15, 15)
            .unwrap();
        let colour = LedColour::from_number(2).unwrap();
        scanner
            .set(Setting::Led(led, LedField::Hue(colour)), 700)
            .unwrap();
        let original = Report::Settings(scanner.clone());
        let request = |changes| coldplate_ipc::Request::ApplyQuadroSettings {
            serial: target.serial.clone(),
            read: 1,
            query: 2,
            changes,
            allow_low: false,
            aquabus_review: None,
        };
        let removal = EffectSlot { led, effect: None }.changes();
        let removed = original.edit(&request(removal), None).unwrap();
        let mut port = StandIn::new(Failure::None);
        port.live = original.clone();
        assert_eq!(
            apply(&mut port, &original, removed.clone()),
            Ok(removed.clone())
        );
        stage(
            dir.path(),
            &target,
            Part::Settings,
            original.bytes(),
            removed.bytes(),
        )
        .unwrap();

        let kept = recall(dir.path(), &target, Part::Settings, removed.bytes())
            .and_then(|bytes| removed.like(&bytes));
        assert_eq!(kept.as_ref(), Some(&original));
        let restore = SlotRestore { led }.changes();
        assert!(removed.edit(&request(restore.clone()), None).is_err());
        let other = Target {
            profile: Some(2),
            ..target.clone()
        };
        assert_eq!(
            recall(dir.path(), &other, Part::Settings, removed.bytes()),
            None
        );
        let mut wider = scanner;
        wider
            .set(
                Setting::PowerPreset(coldplate_proto::quadro::Fan::new(0).unwrap()),
                3000,
            )
            .unwrap();
        let wider = Report::Settings(wider);
        assert!(
            removed
                .edit(&request(restore.clone()), Some(&wider))
                .is_err()
        );
        let back = removed.edit(&request(restore), kept.as_ref()).unwrap();
        assert_eq!(back.bytes(), original.bytes());
        assert_eq!(apply(&mut port, &removed, back), Ok(original.clone()));
        assert_eq!((port.writes, port.saves), (2, 2));
        assert_eq!(port.live.bytes(), original.bytes());
    }

    #[test]
    fn a_name_change_keeps_the_original_names_and_sends_no_save() {
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        bytes[2] = 3;
        bytes[110] = 0xa5;
        seal_report(&mut bytes);
        let before = Report::Names(Names::from_report(&bytes).unwrap());
        let after = before
            .edit(
                &coldplate_ipc::Request::ApplyQuadroNames {
                    serial: "demo".into(),
                    read: 4,
                    query: 5,
                    changes: vec![coldplate_ipc::quadro::NameChange {
                        slot: "fan1".into(),
                        name: "Front".into(),
                    }],
                },
                None,
            )
            .unwrap();
        bytes[3..8].copy_from_slice(b"Front");
        seal_report(&mut bytes);
        assert_eq!(after.bytes(), bytes);
        for failure in [
            Failure::None,
            Failure::Backup,
            Failure::ReadBack,
            Failure::Restart,
            Failure::Interference,
            Failure::Save,
        ] {
            let mut port = StandIn::new(failure);
            port.live = before.clone();
            assert!(apply(&mut port, &after, before.clone()).is_err());
            assert_eq!(port.writes, 0);
            let result = apply(&mut port, &before, after.clone());
            assert_eq!(port.writes, usize::from(failure != Failure::Backup));
            assert_eq!(port.saves, 0, "names go without a save");
            assert_eq!(
                result.is_ok(),
                matches!(failure, Failure::None | Failure::Save)
            );
            if result.is_ok() {
                assert_eq!(port.kept, Some(before.clone()));
                assert_eq!(port.live, after);
            }
        }
    }

    #[test]
    fn a_newer_report_or_a_failed_backup_stops_a_write_and_only_the_reviewed_report_is_saved() {
        for (failure, writes, saves, success) in [
            (Failure::None, 1, 1, true),
            (Failure::Backup, 0, 0, false),
            (Failure::Restart, 1, 0, false),
            (Failure::ReadBack, 1, 0, false),
            (Failure::Interference, 1, 0, false),
            (Failure::Save, 1, 1, false),
        ] {
            let mut port = StandIn::new(failure);
            let before = port.live.clone();
            let Report::Settings(mut after) = before.clone() else {
                unreachable!()
            };
            after
                .set(
                    Setting::PowerPreset(coldplate_proto::quadro::Fan::new(0).unwrap()),
                    5600,
                )
                .unwrap();
            let after = Report::Settings(after);
            assert!(apply(&mut port, &after, before.clone()).is_err());
            assert_eq!((port.writes, port.saves), (0, 0));
            let result = apply(&mut port, &before, after.clone());
            assert_eq!(
                (port.writes, port.saves, result.is_ok()),
                (writes, saves, success)
            );
            if success {
                assert_eq!(result.unwrap(), after);
                assert_eq!(port.live, after);
                assert_eq!(port.kept, Some(before));
            }
        }
    }

    fn preset(from: &Report, power: i32) -> Report {
        let Report::Settings(settings) = from else {
            unreachable!()
        };
        let mut settings = settings.clone();
        let fan = coldplate_proto::quadro::Fan::new(0).unwrap();
        settings.set(Setting::PowerPreset(fan), power).unwrap();
        Report::Settings(settings)
    }

    #[test]
    fn changes_before_the_save_are_written_one_by_one_and_saved_and_undone_together() {
        let mut port = StandIn::new(Failure::None);
        let original = port.live.clone();
        let [first, second, third] = [3000, 4000, 5000].map(|power| preset(&original, power));
        port.further = RefCell::new([second.clone(), third.clone()].into());
        let change = Change {
            original: original.clone(),
            after: first.clone(),
        };
        let done = super::apply(&mut port, change).unwrap();
        assert_eq!(port.log, [first, second, third.clone()]);
        assert_eq!((port.writes, port.saves), (3, 1));
        assert_eq!(done.original, original);
        assert_eq!(done.after, third);
        assert_eq!(port.live, third);
    }

    #[test]
    fn an_undo_before_the_save_can_itself_be_undone() {
        let mut port = StandIn::new(Failure::None);
        let original = port.live.clone();
        let changed = preset(&original, 3000);
        port.further = RefCell::new([original.clone()].into());
        let change = Change {
            original: original.clone(),
            after: changed.clone(),
        };
        let done = super::apply(&mut port, change).unwrap();
        assert_eq!((port.writes, port.saves), (2, 1));
        assert_eq!(done.after, original);
        assert_eq!(done.original, changed);
    }

    #[test]
    fn a_further_change_that_cannot_be_kept_still_saves_the_one_before() {
        struct Full(StandIn);
        impl Port for Full {
            fn check(&mut self) -> Result<(), String> {
                self.0.check()
            }
            fn read(&self, like: &Report) -> Result<Report, String> {
                self.0.read(like)
            }
            fn keep(&mut self, before: &Report, after: &Report) -> Result<(), String> {
                if self.0.writes > 0 {
                    return Err("full".into());
                }
                self.0.keep(before, after)
            }
            #[expect(clippy::disallowed_methods, reason = "a stand-in")]
            fn write_and_check(&mut self, settings: &Report) -> Result<(), String> {
                self.0.write_and_check(settings)
            }
            fn written(&self) {
                self.0.written();
            }
            fn next(&self) -> Option<Change> {
                self.0.next()
            }
            #[expect(clippy::disallowed_methods, reason = "a stand-in")]
            fn save(&mut self) -> Result<(), String> {
                self.0.save()
            }
        }
        let mut port = Full(StandIn::new(Failure::None));
        let original = port.0.live.clone();
        let first = preset(&original, 3000);
        port.0.further = RefCell::new([preset(&original, 4000)].into());
        let change = Change {
            original,
            after: first.clone(),
        };
        assert_eq!(super::apply(&mut port, change), Err("full".into()));
        assert_eq!((port.0.writes, port.0.saves), (1, 1));
        assert_eq!(port.0.live, first);
    }

    #[test]
    fn a_change_is_taken_until_the_save_is_due_and_then_no_more() {
        let further = Further::default();
        let live = StandIn::new(Failure::None).live;
        let change = Change {
            original: live.clone(),
            after: preset(&live, 3000),
        };
        assert!(further.add(change.clone()));
        assert_eq!(further.next(Duration::ZERO), Some(change.clone()));
        assert_eq!(further.next(Duration::ZERO), None);
        assert!(!further.add(change));
        assert_eq!(further.next(Duration::ZERO), None);
    }
}
