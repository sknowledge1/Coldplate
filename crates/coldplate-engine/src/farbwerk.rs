use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use coldplate_device::farbwerk360::{Farbwerk360, SAVE_DELAY};
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::Event;
use coldplate_ipc::farbwerk::{self, Edit, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::farbwerk360::Settings;

use crate::profiles::{recall, stage};
use crate::reviews::{Operation, Requests};

fn changed() -> String {
    tr("The farbwerk 360 or its settings changed. Read the device again and review the change.")
}

fn uncertain() -> String {
    tr("The save is unconfirmed. Read the farbwerk 360 again before making another change.")
}

#[derive(Default)]
pub(crate) struct Watch {
    pub settings: Requests<Snapshot>,
}

struct Write {
    firmware: u16,
    before: Settings,
    after: Settings,
    written: Arc<AtomicBool>,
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
        let found = Farbwerk360::selected(Some(&serial))?;
        let Some(mut request) = self.settings.request(
            client,
            found,
            query,
            Operation::settings(edit.is_some()),
            || tr("The farbwerk 360 is busy. Wait for it to finish and read it again."),
        )?
        else {
            return Ok(());
        };
        let write = if let Some(edit) = edit {
            let (_, review) = request.review(edit.read).ok_or_else(changed)?;
            let before = review.current().ok_or_else(changed)?;
            let previous = review.restore(&before);
            let after = farbwerk::apply_edit(&before, previous.as_ref(), edit)?;
            Some(Write {
                firmware: review.firmware,
                before,
                after,
                written: Arc::clone(&request.written),
            })
        } else {
            None
        };
        let folder = folder.to_owned();
        request.spawn(move |found, awake| run(found, awake, &folder, write))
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

const UNDO: [&str; 2] = ["pending", "json"];

fn previous(bytes: &[u8], firmware: u16, current: &Settings) -> Option<Settings> {
    let saved: Snapshot = serde_json::from_slice(bytes).ok()?;
    (saved.firmware == firmware).then_some(())?;
    saved.restore(current)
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
) -> Result<Snapshot, String> {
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
            .and_then(|_| stage(&path, &copy, |pair| previous(pair, firmware, &current)))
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
        write.written.store(true, Ordering::Relaxed);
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
        let previous = recall(&path, &UNDO, |pair| previous(pair, firmware, &current));
        Snapshot::new(firmware, &current, previous.as_ref())
    };
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::farbwerk360::{Controller, SETTINGS_REPORT_LEN};

    use super::*;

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
            stage(&path, &copy, |pair| previous(pair, 1025, old)).unwrap();
            let undo = |firmware| recall(&path, &UNDO, |pair| previous(pair, firmware, new));
            assert_eq!(undo(1025).as_ref(), Some(old));
            assert_eq!(undo(1022), None);
            fs::rename(path.with_extension("pending"), &path).unwrap();
            let previous = undo(1025).unwrap();
            assert_eq!(previous.as_report(), old.as_report());
            let slot = farbwerk::slot_undo(new, &previous);
            assert_eq!(slot, Some(farbwerk::Slot::Undo { led: 1 }));
            let undo = farbwerk::edit(new, old, Some(&previous), 3, slot).unwrap();
            let undone = farbwerk::apply_edit(new, Some(&previous), &undo).unwrap();
            assert_eq!(undone.as_report(), old.as_report());
        }
    }
}
