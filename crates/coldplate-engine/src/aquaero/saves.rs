use std::collections::BTreeSet;
use std::hash::RandomState;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_device::aquaero::settings_changed;
use coldplate_device::hidraw;
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::{Settings, Status};

use super::edits::Step;
use super::settings::{Access, check_connection};
use super::{Latest, changed, lock, open};

// The Windows software saves about 4.1 s after its last write.
pub(super) const AFTER: Duration = Duration::from_secs(4);
pub(super) const EARLIEST: Duration = Duration::from_millis(500);

pub(super) struct Unsaved {
    settings: Settings,
    status: Status,
    connection: Arc<RandomState>,
    written: Instant,
    step: Step,
    /// Why the save that was tried did not go through. It is not tried again.
    failed: Option<String>,
}

impl Unsaved {
    pub fn new(
        settings: Settings,
        status: Status,
        connection: Arc<RandomState>,
        step: Step,
    ) -> Self {
        Self {
            settings,
            status,
            connection,
            written: Instant::now(),
            step,
            failed: None,
        }
    }

    /// Waits until a save may follow the write.
    fn settle(&self) {
        thread::sleep(EARLIEST.saturating_sub(self.written.elapsed()));
    }

    /// Gives the save up, and says so to whoever waits for it.
    fn give_up(&mut self, reason: &str) -> String {
        // i18n: a line of the event log, after the aquaero's name; {0} is the reason
        let told = trf(
            "The last changes work but were not saved on the aquaero, so they may be lost when it loses power. {0}",
            &[&reason],
        );
        self.failed = Some(told.clone());
        told
    }

    fn due(&self) -> bool {
        self.failed.is_none() && self.written.elapsed() >= AFTER
    }

    /// The step a change of these settings goes on with.
    pub fn step(&self, settings: &Settings) -> Step {
        if self.settings == *settings {
            self.step.clone()
        } else {
            Step::default()
        }
    }
}

/// The next change starts a new undo, because what came before belongs to another profile.
pub(super) fn end_step(unsaved: &mut Option<Unsaved>) {
    if let Some(unsaved) = unsaved {
        unsaved.step = Step::default();
    }
}

/// A write holds this from its first check to its last, so a save and a write never overlap.
#[derive(Clone, Default)]
pub(super) struct Kept(Arc<Mutex<Option<Unsaved>>>);

impl Kept {
    pub fn hold(&self) -> MutexGuard<'_, Option<Unsaved>> {
        lock(&self.0)
    }

    fn look<T>(&self, look: impl FnOnce(Option<&Unsaved>) -> T) -> Option<T> {
        let kept = match self.0.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(kept)) => kept.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(look(kept.as_ref()))
    }

    fn due(&self) -> bool {
        self.look(|kept| kept.is_some_and(Unsaved::due)) == Some(true)
    }

    /// How the last changes ended up, or `None` while their save is still to come.
    fn ended(&self) -> Saved {
        self.look(|kept| match kept {
            None => Some(Ok(())),
            Some(unsaved) => unsaved.failed.clone().map(Err),
        })
        .flatten()
    }

    fn save(&self, early: bool, send: impl FnOnce(&Unsaved) -> Result<(), String>) -> Saved {
        let mut kept = self.hold();
        let unsaved = kept
            .as_mut()
            .filter(|u| u.due() || (early && u.failed.is_none()))?;
        // Marked before it is sent: one deadline sends one save at most.
        unsaved.failed = Some(changed());
        let result = send(unsaved).map_err(|reason| unsaved.give_up(&reason));
        if result.is_ok() {
            *kept = None;
        }
        Some(result)
    }
}

/// Saves the settings in use and then loads others. The save that was still to come goes out
/// here or is given up, so none lands after the load.
pub(super) fn save_then_load<D, T>(
    unsaved: &mut Option<Unsaved>,
    current: &Settings,
    device: &mut D,
    save: impl FnOnce(&mut D) -> Result<(), String>,
    load: impl FnOnce(&mut D) -> Result<T, String>,
) -> Result<T, String> {
    if let Some(unsaved) = unsaved {
        unsaved.settle();
        if unsaved.settings != *current {
            unsaved.give_up(&settings_changed());
        }
    }
    save(device).map_err(|reason| match unsaved {
        Some(unsaved) => unsaved.give_up(&reason),
        None => reason,
    })?;
    unsaved.take_if(|unsaved| unsaved.settings == *current);
    thread::sleep(EARLIEST);
    load(device)
}

/// `None` when nothing was due.
type Saved = Option<Result<(), String>>;

#[derive(Default)]
pub(super) struct Saver {
    pub kept: Kept,
    worker: Option<JoinHandle<Saved>>,
    told: BTreeSet<(u64, u32)>,
}

impl Saver {
    pub fn busy(&self) -> bool {
        self.worker.is_some()
    }

    /// Tells this client when its change is saved.
    pub fn tell(&mut self, client: u64, query: u32) {
        self.told.insert((client, query));
    }

    pub fn left(&mut self, client: u64) {
        self.told.retain(|(id, _)| *id != client);
    }

    pub fn told(&mut self) -> BTreeSet<(u64, u32)> {
        std::mem::take(&mut self.told)
    }

    pub fn poll(
        &mut self,
        found: &hidraw::Found,
        latest: &Latest,
        remembered: Option<&str>,
    ) -> Saved {
        let saved = self
            .worker
            .take_if(|worker| worker.is_finished())
            .and_then(finished);
        if self.worker.is_none() && self.kept.due() {
            let kept = self.kept.clone();
            let found = found.clone();
            let latest = Arc::clone(latest);
            let remembered = remembered.map(str::to_owned);
            // A thread that cannot start leaves the save due for the next look.
            self.worker = crate::threads::spawn("aquaero save", move || {
                kept.save(false, |unsaved| {
                    send(&found, &latest, remembered.as_deref(), unsaved)
                })
            })
            .ok();
        }
        saved.or_else(|| self.ended())
    }

    /// Waits for a write or save under way, then saves what is left.
    pub fn save_now(
        &mut self,
        found: &hidraw::Found,
        latest: &Latest,
        remembered: Option<&str>,
    ) -> Saved {
        let saved = self.worker.take().and_then(finished);
        self.kept
            .save(true, |unsaved| send(found, latest, remembered, unsaved))
            .or(saved)
            .or_else(|| self.ended())
    }

    fn ended(&self) -> Saved {
        let asked = self.worker.is_none() && !self.told.is_empty();
        asked.then(|| self.kept.ended()).flatten()
    }
}

fn finished(worker: JoinHandle<Saved>) -> Saved {
    worker.join().unwrap_or_else(|_| Some(Err(changed())))
}

fn send(
    found: &hidraw::Found,
    latest: &Latest,
    remembered: Option<&str>,
    unsaved: &Unsaved,
) -> Result<(), String> {
    let check = || {
        check_connection(
            Access::Primary,
            remembered,
            found,
            latest,
            &unsaved.connection,
        )
        .map(|_| ())
    };
    check()?;
    let mut device = open(found.node.as_ref().ok_or_else(changed)?, true)?;
    unsaved.settle();
    #[expect(
        clippy::disallowed_methods,
        reason = "the save that follows the last write to an aquaero"
    )]
    device.save(unsaved.status, &unsaved.settings, check)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use coldplate_proto::aquaero::{
        SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STRUCTURE_VERSION, USB_PRODUCT_ID,
    };

    use super::*;

    fn unsaved(age: Duration, mark: u8) -> Unsaved {
        let mut report = [mark; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        let status = Status {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 6000,
        };
        let settings = Settings::from_report(&report).unwrap();
        Unsaved {
            written: Instant::now().checked_sub(age).unwrap(),
            ..Unsaved::new(settings, status, Arc::default(), Step::default())
        }
    }

    fn kept(age: Duration) -> Kept {
        let kept = Kept::default();
        *kept.hold() = Some(unsaved(age, 1));
        kept
    }

    #[test]
    fn a_save_waits_for_the_last_write_and_goes_out_once() {
        let sent = Cell::new(0);
        let save = |kept: &Kept, early| {
            kept.save(early, |_| {
                sent.set(sent.get() + 1);
                Ok(())
            })
        };
        assert!(!Kept::default().due());
        assert_eq!(save(&Kept::default(), true), None);
        let kept = kept(AFTER);
        assert!(kept.due());
        *kept.hold() = Some(unsaved(Duration::ZERO, 2));
        assert!(!kept.due());
        assert_eq!(save(&kept, false), None);
        assert_eq!(sent.get(), 0);
        assert_eq!(save(&kept, true), Some(Ok(())));
        assert_eq!(sent.get(), 1);
        for early in [false, true] {
            assert_eq!(save(&kept, early), None);
        }
        assert_eq!(sent.get(), 1);
    }

    #[test]
    fn another_profile_ends_the_undo_group_and_keeps_the_save() {
        let first = unsaved(AFTER, 2).settings;
        let mut held = Some(unsaved(AFTER, 1));
        let now = held.as_ref().unwrap().settings.clone();
        held.as_mut().unwrap().step = Step::default().with(&first);
        let step = |held: &Option<Unsaved>| held.as_ref().unwrap().step(&now);
        assert_eq!(step(&held).0.as_ref(), Some(&first));
        end_step(&mut held);
        assert_eq!(step(&held).0, None);
        assert!(held.unwrap().due());
    }

    #[test]
    fn a_failed_save_is_told_and_not_repeated() {
        let kept = kept(AFTER);
        let failed = kept.save(false, |_| Err("unplugged".into()));
        let error = failed.unwrap().unwrap_err();
        assert!(error.ends_with("unplugged"), "{error}");
        assert!(!kept.due());
        assert_eq!(kept.save(true, |_| panic!("sent again")), None);
        assert_eq!(kept.ended(), Some(Err(error)));
        *kept.hold() = Some(unsaved(AFTER, 2));
        assert_eq!(kept.ended(), None);
        assert_eq!(kept.save(false, |_| Ok(())), Some(Ok(())));
        assert_eq!(kept.ended(), Some(Ok(())));
    }

    #[test]
    fn no_save_lands_after_a_profile_load() {
        let save = |sent: &mut Vec<_>| {
            sent.push("save");
            Ok(())
        };
        let load = |sent: &mut Vec<_>| {
            sent.push("load");
            Ok(())
        };
        let current = unsaved(AFTER, 1).settings;
        for kept in [kept(AFTER), kept(Duration::from_secs(1)), Kept::default()] {
            let mut sent = Vec::new();
            let loaded = thread::scope(|scope| {
                let mut write = kept.hold();
                let due = scope.spawn(|| kept.save(true, |_| panic!("a second save")));
                let loaded = save_then_load(&mut write, &current, &mut sent, save, load);
                drop(write);
                assert_eq!(due.join().unwrap(), None);
                loaded
            });
            assert_eq!(loaded, Ok(()));
            assert_eq!(sent, ["save", "load"]);
            assert_eq!(kept.ended(), Some(Ok(())));
        }

        let kept = kept(AFTER);
        let mut sent = Vec::new();
        let refused = |_: &mut Vec<_>| Err("changed at the device".to_owned());
        let told =
            save_then_load(&mut kept.hold(), &current, &mut sent, refused, load).unwrap_err();
        assert!(told.ends_with("changed at the device"), "{told}");
        assert!(sent.is_empty());
        assert_eq!(kept.ended(), Some(Err(told)));
        assert_eq!(kept.save(true, |_| panic!("a late save")), None);
    }

    #[test]
    fn who_waits_for_a_save_hears_how_a_profile_load_ended_it() {
        let current = unsaved(AFTER, 1).settings;
        for (mark, saved) in [(1, true), (2, false)] {
            let mut saver = Saver::default();
            *saver.kept.hold() = Some(unsaved(Duration::from_secs(1), mark));
            saver.tell(1, 7);
            assert_eq!(saver.ended(), None);
            let fine = |_: &mut ()| Ok(());
            let loaded = save_then_load(&mut saver.kept.hold(), &current, &mut (), fine, fine);
            assert_eq!(loaded, Ok(()));
            assert_eq!(saver.ended().unwrap().is_ok(), saved);
            assert_eq!(saver.kept.save(true, |_| panic!("a late save")), None);
        }
    }

    #[test]
    fn the_end_of_the_service_and_a_due_save_together_send_one_save() {
        let kept = kept(AFTER);
        let sent = AtomicUsize::new(0);
        thread::scope(|scope| {
            for early in [false, true, false, true] {
                let (kept, sent) = (&kept, &sent);
                scope.spawn(move || {
                    kept.save(early, |_| {
                        sent.fetch_add(1, Ordering::Relaxed);
                        thread::sleep(Duration::from_millis(20));
                        Ok(())
                    })
                });
            }
        });
        assert_eq!(sent.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_save_waits_for_a_write_under_way_and_takes_its_settings() {
        let kept = kept(AFTER);
        let mut write = kept.hold();
        assert!(!kept.due());
        thread::scope(|scope| {
            let save = scope.spawn(|| {
                let mut saved = None;
                let result = kept.save(true, |unsaved| {
                    saved = Some(unsaved.settings.clone());
                    Ok(())
                });
                (result, saved)
            });
            thread::sleep(Duration::from_millis(20));
            assert!(!save.is_finished());
            let last = unsaved(Duration::ZERO, 2);
            let settings = last.settings.clone();
            *write = Some(last);
            drop(write);
            assert_eq!(save.join().unwrap(), (Some(Ok(())), Some(settings)));
        });
    }

    #[test]
    fn an_unplugged_aquaero_is_told_and_gets_no_save_later() {
        let found = hidraw::Found {
            product_id: USB_PRODUCT_ID,
            name: "aquaero".into(),
            serial: "99999-99999".into(),
            driver: String::new(),
            node: Some("/dev/null/none".into()),
            hid: "none".into(),
            usb_interface: "0-0:1.2".into(),
        };
        let mut saver = Saver {
            kept: kept(Duration::ZERO),
            ..Saver::default()
        };
        let latest = Latest::default();
        assert_eq!(saver.poll(&found, &latest, None), None);
        saver.tell(1, 7);
        assert_eq!(saver.poll(&found, &latest, None), None);
        let failed = saver.save_now(&found, &latest, None).unwrap();
        let problem = failed.unwrap_err();
        assert!(problem.ends_with(&changed()), "{problem}");
        assert_eq!(saver.told(), BTreeSet::from([(1, 7)]));
        assert_eq!(saver.save_now(&found, &latest, None), None);
        assert_eq!(saver.poll(&found, &latest, None), None);
        saver.tell(2, 8);
        saver.tell(2, 9);
        assert_eq!(saver.poll(&found, &latest, None), Some(Err(problem)));
        assert_eq!(saver.told(), BTreeSet::from([(2, 8), (2, 9)]));
        *saver.kept.hold() = None;
        saver.tell(2, 10);
        assert_eq!(saver.poll(&found, &latest, None), Some(Ok(())));
    }
}
