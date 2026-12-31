use std::hash::RandomState;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use coldplate_device::hidraw;
use coldplate_ipc::i18n::trf;
use coldplate_proto::aquaero::{Settings, Status};

use super::settings::{Access, check_connection};
use super::{Latest, changed, lock, open};

// The Windows software saves about 4.1 s after its last write.
const AFTER: Duration = Duration::from_secs(4);
const EARLIEST: Duration = Duration::from_millis(500);

pub(super) struct Unsaved {
    settings: Settings,
    status: Status,
    connection: Arc<RandomState>,
    written: Instant,
}

impl Unsaved {
    pub fn new(settings: Settings, status: Status, connection: Arc<RandomState>) -> Self {
        Self {
            settings,
            status,
            connection,
            written: Instant::now(),
        }
    }
}

/// A write holds this from its first check to its last, so a save and a write never overlap.
#[derive(Clone, Default)]
pub(super) struct Kept(Arc<Mutex<Option<Unsaved>>>);

impl Kept {
    pub fn hold(&self) -> MutexGuard<'_, Option<Unsaved>> {
        lock(&self.0)
    }

    fn due(&self) -> bool {
        let kept = match self.0.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(kept)) => kept.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        kept.as_ref().is_some_and(|u| u.written.elapsed() >= AFTER)
    }

    fn save(
        &self,
        early: bool,
        send: impl FnOnce(&Unsaved) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut kept = self.hold();
        // Taken before it is sent: one deadline sends one save at most.
        let Some(unsaved) = kept.take_if(|u| early || u.written.elapsed() >= AFTER) else {
            return Ok(());
        };
        send(&unsaved).map_err(|reason| {
            // i18n: a line of the event log, after the aquaero's name; {0} is the reason
            trf(
                "The last changes work but were not saved on the aquaero, so they may be lost when it loses power. {0}",
                &[&reason],
            )
        })
    }
}

#[derive(Default)]
pub(super) struct Saver {
    pub kept: Kept,
    worker: Option<JoinHandle<Result<(), String>>>,
}

impl Saver {
    pub fn busy(&self) -> bool {
        self.worker.is_some()
    }

    pub fn poll(
        &mut self,
        found: &hidraw::Found,
        latest: &Latest,
        remembered: Option<&str>,
    ) -> Option<String> {
        let problem = self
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
        problem
    }

    /// Waits for a write or save under way, then saves what is left.
    pub fn save_now(
        &mut self,
        found: &hidraw::Found,
        latest: &Latest,
        remembered: Option<&str>,
    ) -> Option<String> {
        let problem = self.worker.take().and_then(finished);
        let last = self
            .kept
            .save(true, |unsaved| send(found, latest, remembered, unsaved));
        last.err().or(problem)
    }
}

fn finished(worker: JoinHandle<Result<(), String>>) -> Option<String> {
    worker.join().unwrap_or_else(|_| Err(changed())).err()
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
    thread::sleep(EARLIEST.saturating_sub(unsaved.written.elapsed()));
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
            ..Unsaved::new(settings, status, Arc::default())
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
        assert_eq!(save(&Kept::default(), true), Ok(()));
        let kept = kept(AFTER);
        assert!(kept.due());
        *kept.hold() = Some(unsaved(Duration::ZERO, 2));
        assert!(!kept.due());
        assert_eq!(save(&kept, false), Ok(()));
        assert_eq!(sent.get(), 0);
        assert_eq!(save(&kept, true), Ok(()));
        assert_eq!(sent.get(), 1);
        for early in [false, true] {
            assert_eq!(save(&kept, early), Ok(()));
        }
        assert_eq!(sent.get(), 1);
    }

    #[test]
    fn a_failed_save_is_told_and_not_repeated() {
        let kept = kept(AFTER);
        let error = kept.save(false, |_| Err("unplugged".into())).unwrap_err();
        assert!(error.ends_with("unplugged"), "{error}");
        assert!(!kept.due());
        assert_eq!(kept.save(true, |_| panic!("sent again")), Ok(()));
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
            assert_eq!(save.join().unwrap(), (Ok(()), Some(settings)));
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
            worker: None,
        };
        let latest = Latest::default();
        assert_eq!(saver.poll(&found, &latest, None), None);
        let problem = saver.save_now(&found, &latest, None).unwrap();
        assert!(problem.ends_with(&changed()), "{problem}");
        assert_eq!(saver.save_now(&found, &latest, None), None);
    }
}
