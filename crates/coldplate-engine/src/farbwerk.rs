use std::fs;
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
            let after = farbwerk::apply(&before, &edit.changes)?;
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

fn run(
    found: Found,
    awake: Weak<()>,
    folder: &Path,
    write: Option<Write>,
) -> Result<Review<Snapshot>, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    let mut device = if write.is_some() {
        Farbwerk360::open_read_write(node)
    } else {
        Farbwerk360::open_read_only(node)
    }
    .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))?;
    let (firmware, current) = read(&mut device, &found, &awake)?;
    let name = format!("farbwerk360-{}-{firmware}", found.serial);
    let path = folder.join(&name).join("last.json");
    let snapshot = if let Some(write) = write {
        if firmware != write.firmware || current != write.before {
            return Err(changed());
        }
        let next = Snapshot::new(firmware, &write.after, Some(&current));
        let copy = serde_json::to_vec(&next).map_err(|e| e.to_string())?;
        let pending = path.with_extension("pending");
        crate::profiles::keep_found(folder, &name, current.as_report())
            .and_then(|_| crate::profiles::write_whole(&pending, &copy))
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
        fs::rename(pending, &path).map_err(|e| format!("{} {e}", uncertain()))?;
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
        let previous = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok())
            .filter(|s| s.firmware == firmware)
            .and_then(|s| s.restore(&current));
        Snapshot::new(firmware, &current, previous.as_ref())
    };
    Ok(Review { found, snapshot })
}
