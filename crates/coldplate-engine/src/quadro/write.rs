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
    /// The report before the first change of this save.
    first: Report,
    /// The same, or what was there before that was undone.
    pub original: Report,
    pub after: Report,
}

impl Change {
    pub fn new(before: Report, after: Report) -> Self {
        Self {
            first: before.clone(),
            original: before,
            after,
        }
    }

    pub fn then(&self, after: Report) -> Self {
        let undone = after == self.first;
        Self {
            first: self.first.clone(),
            original: if undone { &self.after } else { &self.first }.clone(),
            after,
        }
    }
}

/// The last change that was written and saved.
#[derive(PartialEq, Eq, Debug)]
pub(super) struct Done {
    pub change: Change,
    /// Why the changes after it were not written.
    pub refused: Option<String>,
}

struct Queue {
    waiting: VecDeque<Change>,
    open: bool,
}

/// Changes that arrive before the save.
pub(super) struct Further {
    queue: Mutex<Queue>,
    arrived: Condvar,
}

impl Further {
    /// Names are not followed by a save, so nothing can still join them.
    pub fn new(open: bool) -> Self {
        Self {
            queue: Mutex::new(Queue {
                waiting: VecDeque::new(),
                open,
            }),
            arrived: Condvar::new(),
        }
    }

    pub fn open(&self) -> bool {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open
    }

    pub fn add(&self, change: Change) -> bool {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.open {
            queue.waiting.push_back(change);
            self.arrived.notify_all();
        }
        queue.open
    }

    pub(super) fn next(&self, within: Duration) -> Option<Change> {
        let queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut queue, _) = self
            .arrived
            .wait_timeout_while(queue, within, |queue| {
                queue.open && queue.waiting.is_empty()
            })
            .unwrap_or_else(PoisonError::into_inner);
        let next = queue.waiting.pop_front();
        queue.open &= next.is_some();
        next
    }

    fn close(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.open = false;
        queue.waiting.clear();
    }
}

/// However the write ends, no change may join it afterwards.
struct Closing(Arc<Further>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.close();
    }
}

trait Port {
    fn check(&mut self) -> Result<(), String>;
    fn read(&self, like: &Report) -> Result<Report, String>;
    fn keep(&mut self, live: &Report, change: &Change) -> Result<(), String>;
    fn write_and_check(&mut self, settings: &Report) -> Result<(), String>;
    fn written(&self);
    /// Another change, or nothing once the save is due.
    fn next(&self) -> Option<Change>;
    /// Takes no more changes and waits as long as before any save.
    fn stop(&self);
    fn save(&mut self) -> Result<(), String>;
}

fn ready(
    port: &mut impl Port,
    live: &Report,
    change: &Change,
    written: bool,
) -> Result<(), String> {
    port.check()?;
    if port.read(live)? != *live {
        return Err(changed());
    }
    port.keep(live, change).map_err(|error| {
        if written {
            // i18n: earlier changes were written; {0} is the system error
            trf(
                "Could not keep the original QUADRO data. This change was not written. {0}",
                &[&error],
            )
        } else {
            trf(
                "Could not keep the original QUADRO data. Nothing was written. {0}",
                &[&error],
            )
        }
    })?;
    port.check()?;
    if port.read(live)? != *live {
        return Err(changed());
    }
    Ok(())
}

fn apply(port: &mut impl Port, mut change: Change) -> Result<Done, String> {
    ready(port, &change.original, &change, false)?;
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
        if let Err(problem) = ready(port, &change.after, &next, true) {
            refused = Some(problem);
            port.stop();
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
    Ok(Done { change, refused })
}

struct Hardware {
    found: Found,
    expected: Status,
    /// Of the settings written so far. The status may follow a load, or not.
    profiles: Vec<u8>,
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
        let (expected, profiles) = (&self.expected, &self.profiles);
        let same = |status: &Status| {
            let loaded = status.profile.is_some_and(|now| profiles.contains(&now));
            status.same_session(expected) || loaded && status.same_start(expected)
        };
        if !self.device.still(same).map_err(|e| e.to_string())? {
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

    fn keep(&mut self, live: &Report, change: &Change) -> Result<(), String> {
        self.profiles.extend(change.after.profile());
        let report = &change.original;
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
                [report.bytes(), change.after.bytes()],
                live.bytes(),
            )
        })
        .map_err(|error| error.to_string())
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

    fn stop(&self) {
        self.further.close();
        std::thread::sleep(SAVE_DELAY);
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
) -> Result<Done, String> {
    let _closing = Closing(Arc::clone(&further));
    let node = found.node.as_ref().ok_or_else(changed)?;
    let device = open(node)?;
    let mut port = Hardware {
        found,
        expected,
        profiles: Vec::new(),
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

    impl Report {
        fn edit_here(
            &self,
            request: &coldplate_ipc::Request,
            previous: Option<&Self>,
        ) -> Result<Self, String> {
            let folders = super::super::Folders {
                undo: PathBuf::new(),
                profiles: PathBuf::new(),
            };
            self.edit(request, previous, &folders)
        }
    }

    struct StandIn {
        live: Report,
        kept: Option<Report>,
        change: Option<Change>,
        full: bool,
        stopped: Cell<bool>,
        writes: usize,
        saves: usize,
        reported: Cell<bool>,
        failure: Failure,
        further: RefCell<VecDeque<Report>>,
        log: Vec<Report>,
    }

    fn apply(port: &mut StandIn, before: &Report, after: Report) -> Result<Report, String> {
        let change = Change::new(before.clone(), after);
        super::apply(port, change).map(|done| done.change.after)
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
                change: None,
                full: false,
                stopped: Cell::new(false),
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
        fn keep(&mut self, live: &Report, change: &Change) -> Result<(), String> {
            assert_eq!(*live, self.live);
            if self.failure == Failure::Backup || (self.full && self.writes > 0) {
                return Err("full".into());
            }
            self.kept = Some(change.original.clone());
            self.change = Some(change.clone());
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
            Some(self.change.as_ref().unwrap().then(after))
        }
        fn stop(&self) {
            self.stopped.set(true);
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
            .edit_here(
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
        let removed = original.edit_here(&request(removal), None).unwrap();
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
            [original.bytes(), removed.bytes()],
            original.bytes(),
        )
        .unwrap();

        let kept = recall(dir.path(), &target, Part::Settings, removed.bytes())
            .and_then(|bytes| removed.like(&bytes));
        assert_eq!(kept.as_ref(), Some(&original));
        let restore = SlotRestore { led }.changes();
        assert!(removed.edit_here(&request(restore.clone()), None).is_err());
        let other = Target {
            profile: Some(2),
            ..target.clone()
        };
        assert_eq!(
            recall(dir.path(), &other, Part::Settings, removed.bytes()).as_deref(),
            Some(original.bytes()),
            "found again whatever profile the status reports"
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
                .edit_here(&request(restore.clone()), Some(&wider))
                .is_err()
        );
        let back = removed.edit_here(&request(restore), kept.as_ref()).unwrap();
        assert_eq!(back.bytes(), original.bytes());
        assert_eq!(apply(&mut port, &removed, back), Ok(original.clone()));
        assert_eq!((port.writes, port.saves), (2, 2));
        assert_eq!(port.live.bytes(), original.bytes());
    }

    #[test]
    fn a_load_and_an_edit_after_it_go_back_together_to_every_byte_after_a_restart() {
        use super::super::{Folders, profiles, undo};
        use coldplate_ipc::Request;
        use coldplate_ipc::quadro::{Part, Target, restore_previous};
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders {
            undo: dir.path().join("undo"),
            profiles: dir.path().join("profiles"),
        };
        let mut port = StandIn::new(Failure::None);
        let mut bytes = port.live.bytes().to_vec();
        bytes[3] = 28;
        bytes[0x3bd] = 1;
        bytes[0x300] = 0xa5;
        seal_report(&mut bytes);
        let original = port.live.like(&bytes).unwrap();
        port.live = original.clone();
        let Report::Settings(second) = preset(&original, 4000) else {
            unreachable!()
        };
        profiles::keep(&folders.profiles_of("demo"), 2, &second).unwrap();
        let load = Request::SwitchQuadroProfile {
            serial: "demo".into(),
            read: 1,
            query: 2,
            profile: 2,
        };
        let loaded = original.edit(&load, None, &folders).unwrap();
        let edited = preset(&loaded, 5000);
        port.further = RefCell::new([edited.clone()].into());
        let change = Change::new(original, loaded.clone());
        let done = super::apply(&mut port, change).unwrap().change;
        assert_eq!(port.log, [loaded.clone(), edited.clone()]);
        assert_eq!((port.saves, &port.live), (1, &edited));

        let target = |profile| Target {
            serial: "demo".into(),
            firmware: 1034,
            profile,
            demo: false,
        };
        // The status names the old profile while the second change is kept.
        let pair = [done.original.bytes(), done.after.bytes()];
        undo::stage(
            &folders.undo,
            &target(Some(1)),
            Part::Settings,
            pair,
            loaded.bytes(),
        )
        .unwrap();
        for status in [1, 2] {
            let target = target(Some(status));
            let kept = undo::recall(&folders.undo, &target, Part::Settings, port.live.bytes());
            let kept = kept.and_then(|kept| port.live.like(&kept));
            let restore = Request::ApplyQuadroSettings {
                serial: "demo".into(),
                read: 3,
                query: 4,
                changes: restore_previous(),
                allow_low: true,
                aquabus_review: None,
            };
            let back = port.live.edit_here(&restore, kept.as_ref()).unwrap();
            let mut port = StandIn::new(Failure::None);
            port.live = edited.clone();
            apply(&mut port, &edited, back).unwrap();
            assert_eq!(port.live.bytes(), bytes, "the profile number too");
        }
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
            .edit_here(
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
        let change = Change::new(original.clone(), first.clone());
        let done = super::apply(&mut port, change).unwrap();
        assert_eq!(port.log, [first, second, third.clone()]);
        assert_eq!((port.writes, port.saves), (3, 1));
        assert_eq!(done.change.original, original);
        assert_eq!(done.change.after, third);
        assert_eq!(done.refused, None);
        assert_eq!(port.live, third);
    }

    #[test]
    fn an_undo_before_the_save_can_be_undone_and_a_later_change_still_goes_back_to_the_start() {
        let start = StandIn::new(Failure::None).live;
        let [changed, later] = [3000, 4000].map(|power| preset(&start, power));
        for (further, after, original) in [
            (vec![&start], &start, &changed),
            (vec![&start, &later], &later, &start),
            (vec![&start, &changed], &changed, &start),
            (vec![&start, &later, &start], &start, &later),
        ] {
            let mut port = StandIn::new(Failure::None);
            let writes = 1 + further.len();
            port.further = RefCell::new(further.into_iter().cloned().collect());
            let change = Change::new(start.clone(), changed.clone());
            let done = super::apply(&mut port, change).unwrap();
            assert_eq!((port.writes, port.saves), (writes, 1));
            assert_eq!(done.change.after, *after);
            assert_eq!(done.change.original, *original);
        }
    }

    #[test]
    fn a_further_change_that_cannot_be_kept_still_saves_the_one_before() {
        let mut port = StandIn::new(Failure::None);
        port.full = true;
        let original = port.live.clone();
        let first = preset(&original, 3000);
        port.further = RefCell::new([preset(&original, 4000)].into());
        let change = Change::new(original.clone(), first.clone());
        let done = super::apply(&mut port, change).unwrap();
        assert!(port.stopped.get(), "the save waits as long as always");
        assert_eq!((port.writes, port.saves), (1, 1));
        assert_eq!(port.live, first);
        assert_eq!(
            (&done.change.original, &done.change.after),
            (&original, &first)
        );
        let refused = done.refused.unwrap();
        assert!(!refused.contains("Nothing was written"), "{refused}");
    }

    #[test]
    fn a_change_is_taken_until_the_save_is_due_and_then_no_more() {
        let live = StandIn::new(Failure::None).live;
        let change = Change::new(live.clone(), preset(&live, 3000));
        let further = Further::new(true);
        assert!(further.add(change.clone()));
        assert_eq!(further.next(Duration::ZERO), Some(change.clone()));
        assert_eq!(further.next(Duration::ZERO), None);
        assert!(!further.add(change.clone()));
        assert_eq!(further.next(Duration::ZERO), None);

        assert!(!Further::new(false).add(change.clone()), "names");
        let further = Arc::new(Further::new(true));
        drop(Closing(Arc::clone(&further)));
        assert!(!further.add(change), "a write that failed");
    }
}
