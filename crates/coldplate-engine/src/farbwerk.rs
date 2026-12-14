use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use coldplate_device::farbwerk360::{Farbwerk360, SAVE_DELAY};
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::Event;
use coldplate_ipc::farbwerk::{self, Edit, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::farbwerk360::Settings;

use crate::reviews::{Requests, Review};

fn changed() -> String {
    tr("The farbwerk 360 or its settings changed. Read the device again and review the change.")
}

fn uncertain() -> String {
    tr("The save is unconfirmed. Read the farbwerk 360 again before making another change.")
}

#[derive(Default)]
pub(crate) struct Watch {
    settings: Requests<Snapshot>,
    awake: Arc<()>,
}

struct Write {
    firmware: u16,
    before: Settings,
    after: Settings,
}

impl Watch {
    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        edit: Option<&Edit>,
        folder: &Path,
    ) -> Result<(), String> {
        if self.settings.busy(&serial) {
            return Err(tr(
                "The farbwerk 360 is busy. Wait for it to finish and read it again.",
            ));
        }
        let found = Farbwerk360::selected(Some(&serial))?;
        let review = self.settings.reviews.remove(&(client, serial.clone()));
        let write = if let Some(edit) = edit {
            let (_, review) = review
                .filter(|(read, review)| *read == edit.read && review.found == found)
                .ok_or_else(changed)?;
            let before = review.snapshot.current().ok_or_else(changed)?;
            let previous = review.snapshot.restore(&before);
            let after = farbwerk::apply_edit(&before, previous.as_ref(), edit)?;
            self.settings.reviews.retain(|(_, s), _| *s != serial);
            Some(Write {
                firmware: review.snapshot.firmware,
                before,
                after,
            })
        } else {
            None
        };
        let awake = Arc::downgrade(&self.awake);
        let folder = folder.to_owned();
        self.settings
            .start(client, serial, query, write.is_some(), move || {
                run(found, awake, &folder, write)
            })
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.settings.answers(
            &mut answers,
            |serial, query, result| Event::Farbwerk360Settings {
                serial,
                query,
                result,
            },
            changed,
            uncertain,
        );
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.settings.left(client);
    }

    pub fn invalidate(&mut self) {
        self.settings.reviews.clear();
        self.awake = Arc::new(());
    }

    pub fn finish(&mut self) {
        self.settings.finish();
    }
}

fn read(
    device: &mut Farbwerk360,
    found: &Found,
    awake: &Weak<()>,
) -> Result<(u16, Settings), String> {
    let firmware = device
        .verified_status(found, Duration::from_secs(3))?
        .firmware;
    let current = device.read_settings().map_err(|e| e.to_string())?;
    if awake.strong_count() == 0 || Farbwerk360::selected(Some(&found.serial))? != *found {
        return Err(changed());
    }
    Ok((firmware, current))
}

fn previous(bytes: &[u8], firmware: u16, current: &Settings) -> Option<Settings> {
    let saved: Snapshot = serde_json::from_slice(bytes).ok()?;
    (saved.firmware == firmware).then_some(())?;
    saved.restore(current)
}

fn recall(path: &Path, firmware: u16, current: &Settings) -> Option<Settings> {
    ["pending", "json"].into_iter().find_map(|extension| {
        previous(
            &fs::read(path.with_extension(extension)).ok()?,
            firmware,
            current,
        )
    })
}

fn stage(path: &Path, firmware: u16, current: &Settings, copy: &[u8]) -> io::Result<()> {
    let pending = path.with_extension("pending");
    if pending.try_exists()? && previous(&fs::read(&pending)?, firmware, current).is_some() {
        fs::rename(&pending, path)?;
    }
    crate::profiles::write_whole(&pending, copy)
}

pub(crate) fn open(node: &Path, writing: bool) -> Result<Farbwerk360, String> {
    Farbwerk360::open_for_service(node, writing)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

fn run(
    found: Found,
    awake: Weak<()>,
    folder: &Path,
    write: Option<Write>,
) -> Result<Review<Snapshot>, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    let mut device = open(node, write.is_some())?;
    let (firmware, current) = read(&mut device, &found, &awake)?;
    let name = format!("farbwerk360-{}-{firmware}", found.serial);
    let path = folder.join(&name).join("last.json");
    let snapshot = if let Some(write) = write {
        if firmware != write.firmware || current != write.before {
            return Err(changed());
        }
        let next = Snapshot::new(firmware, &write.after, Some(&current));
        let copy = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        crate::profiles::keep_found(folder, &name, current.as_report())
            .and_then(|_| stage(&path, firmware, &current, &copy))
            .map_err(|e| {
                trf(
                    "Could not keep the original farbwerk 360 settings. Nothing was written. {0}",
                    &[&e],
                )
            })?;
        let check = |device: &mut Farbwerk360, expected: &Settings| {
            let (live, settings) = read(device, &found, &awake)?;
            if firmware != live || settings != *expected {
                return Err(changed());
            }
            Ok(())
        };
        check(&mut device, &current)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the service's one way to write a farbwerk 360's settings"
        )]
        device
            .write_settings(&write.after)
            .map_err(|e| format!("{} {e}", uncertain()))?;
        fs::rename(path.with_extension("pending"), &path)
            .map_err(|e| format!("{} {e}", uncertain()))?;
        thread::sleep(SAVE_DELAY);
        check(&mut device, &write.after).map_err(|_| uncertain())?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the save that follows a farbwerk 360 settings write"
        )]
        device.save().map_err(|e| format!("{} {e}", uncertain()))?;
        check(&mut device, &write.after).map_err(|_| uncertain())?;
        next
    } else {
        let previous = recall(&path, firmware, &current);
        Snapshot::new(firmware, &current, previous.as_ref())
    };
    Ok(Review { found, snapshot })
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::farbwerk360::{Controller, SETTINGS_REPORT_LEN};

    use super::*;

    #[test]
    fn a_matching_copy_survives_lost_read_back_and_an_interrupted_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last.json");
        let mut bytes = vec![0; SETTINGS_REPORT_LEN];
        bytes[..3].copy_from_slice(&[3, 0, 1]);
        bytes[19..27].copy_from_slice(&[15, 1, 240, 0, 0, 0, 255, 255]);
        bytes[1419] = 1;
        seal_report(&mut bytes);
        let older = Settings::from_report(&bytes).unwrap();
        bytes[92] = 1;
        seal_report(&mut bytes);
        let before = Settings::from_report(&bytes).unwrap();
        let after = farbwerk::duplicate(&before, Controller::from_number(1).unwrap()).unwrap();
        let pair = |old, new| serde_json::to_vec(&Snapshot::new(1025, new, Some(old))).unwrap();
        fs::write(&path, pair(&older, &after)).unwrap();
        stage(&path, 1025, &before, &pair(&before, &after)).unwrap();
        assert_eq!(recall(&path, 1025, &after).as_ref(), Some(&before));
        assert_eq!(recall(&path, 1022, &after), None);
        assert_eq!(recall(&path, 1025, &before), None);

        stage(&path, 1025, &after, &pair(&after, &before)).unwrap();
        assert_eq!(recall(&path, 1025, &after).as_ref(), Some(&before));
        assert_eq!(recall(&path, 1025, &before).as_ref(), Some(&after));
        fs::write(path.with_extension("pending"), b"incomplete").unwrap();
        assert_eq!(recall(&path, 1025, &before), None);
        assert_eq!(recall(&path, 1025, &after).as_ref(), Some(&before));
    }

    #[test]
    fn a_removal_without_a_copy_and_a_put_back_are_undone_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last.json");
        let mut bytes = vec![0; SETTINGS_REPORT_LEN];
        bytes[..3].copy_from_slice(&[3, 0, 1]);
        bytes[19..27].copy_from_slice(&[15, 2, 240, 0, 0, 0, 255, 255]);
        bytes[41..49].copy_from_slice(&[0, 60, 0, 80, 0, 5, 0, 20]);
        bytes[1419..1422].copy_from_slice(&[1, 3, 40]);
        seal_report(&mut bytes);
        let placed = Settings::from_report(&bytes).unwrap();
        let led = Controller::from_number(1).unwrap();
        let removed = farbwerk::remove(&placed, led).unwrap();
        let back = farbwerk::put_back(&removed, &placed).unwrap();
        assert_eq!(back.as_report(), bytes);
        for (old, new) in [(&placed, &removed), (&removed, &back)] {
            let copy = serde_json::to_vec(&Snapshot::new(1025, new, Some(old))).unwrap();
            stage(&path, 1025, old, &copy).unwrap();
            fs::rename(path.with_extension("pending"), &path).unwrap();
            let previous = recall(&path, 1025, new).unwrap();
            assert_eq!(previous.as_report(), old.as_report());
            let slot = farbwerk::slot_undo(new, &previous);
            assert_eq!(slot, Some(farbwerk::Slot::Undo { led: 1 }));
            let undo = farbwerk::edit(new, old, Some(&previous), 3, slot).unwrap();
            let undone = farbwerk::apply_edit(new, Some(&previous), &undo).unwrap();
            assert_eq!(undone.as_report(), old.as_report());
        }
    }
}
