use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use coldplate_device::hidraw::{self, Found};
use coldplate_device::highflow::{HighFlow, SAVE_DELAY, reset_unconfirmed};
use coldplate_ipc::highflow::{self, Change, ResetVolume, Snapshot, Volume, names};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, hex};
use coldplate_proto::highflow::{Names, Settings, Status};

use crate::reviews::{Requests, Review};

fn changed() -> String {
    tr("The high flow NEXT or its settings changed. Read the device again and review the change.")
}

fn uncertain() -> String {
    tr("The save is unconfirmed. Read the high flow NEXT again before making another change.")
}

enum Target {
    Settings(Settings),
    Names { before: Names, after: Names },
}

struct Write {
    firmware: u16,
    before: Settings,
    target: Target,
}

#[derive(Default)]
pub(crate) struct Watch {
    settings: Requests<Snapshot>,
    volume: Requests<Volume>,
    awake: Arc<()>,
}

fn busy() -> String {
    tr("The high flow NEXT is busy. Wait for it to finish and read it again.")
}

impl Watch {
    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        with_names: bool,
        edit: Option<Change>,
        folder: &Path,
    ) -> Result<(), String> {
        if self.settings.busy(&serial) || self.volume.writing(&serial) {
            return Err(busy());
        }
        let found = HighFlow::selected(Some(&serial))?;
        let review = self.settings.reviews.remove(&(client, serial.clone()));
        let write = if let Some(edit) = edit {
            let (_, review) = review
                .filter(|(read, review)| *read == edit.read() && review.found == found)
                .ok_or_else(changed)?;
            let before = decode(&review.snapshot.settings).ok_or_else(changed)?;
            let target = match edit {
                Change::Settings(edit) => {
                    Target::Settings(edit.approved(&before, review.snapshot.alarms.as_deref())?)
                }
                Change::Names(edit) => {
                    let original = review
                        .snapshot
                        .names
                        .and_then(Result::ok)
                        .and_then(|n| n.decode())
                        .ok_or_else(changed)?;
                    let after = names::renamed(&original, &edit.names)?;
                    Target::Names {
                        before: original,
                        after,
                    }
                }
            };
            self.settings.reviews.retain(|(_, s), _| *s != serial);
            Some(Write {
                firmware: review.snapshot.firmware,
                before,
                target,
            })
        } else {
            None
        };
        let folder = folder.to_owned();
        let awake = Arc::downgrade(&self.awake);
        let writing = write.is_some();
        self.settings
            .start(client, serial, query, writing, move || {
                run(found, awake, &folder, with_names, write)
            })
    }

    pub fn volume(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        reset: Option<ResetVolume>,
    ) -> Result<(), String> {
        if self.volume.busy(&serial) || self.settings.writing(&serial) {
            return Err(busy());
        }
        let found = HighFlow::selected(Some(&serial))?;
        let review = self.volume.reviews.remove(&(client, serial.clone()));
        let approval = if let Some(reset) = reset {
            let (read, review) = review
                .filter(|(_, review)| review.found == found)
                .ok_or_else(counter_changed)?;
            self.volume.reviews.retain(|(_, s), _| *s != serial);
            Some((reset, read, review.snapshot))
        } else {
            None
        };
        let awake = Arc::downgrade(&self.awake);
        self.volume
            .start(client, serial, query, approval.is_some(), move || {
                let mut device = open(&found, approval.is_some())?;
                let status = identify(&mut device, &found, &awake)?;
                let mut snapshot = Volume::from(&status);
                if let Some((reset, read, reviewed)) = approval {
                    if !reset.approved(read, reviewed, snapshot) {
                        return Err(counter_changed());
                    }
                    check(&found, &awake)?;
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "the service's one way to reset a high flow NEXT's volume counter"
                    )]
                    let after = device.reset_and_check_volume(&found, &status)?;
                    snapshot = Volume::from(&after);
                    check(&found, &awake).map_err(|_| reset_unconfirmed())?;
                }
                Ok(Review { found, snapshot })
            })
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.settings.answers(
            &mut answers,
            |serial, query, result| Event::HighFlowSettings {
                serial,
                query,
                result,
            },
            changed,
            uncertain,
        );
        self.volume.answers(
            &mut answers,
            |serial, query, result| Event::HighFlowVolume {
                serial,
                query,
                result,
            },
            counter_changed,
            reset_unconfirmed,
        );
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.settings.left(client);
        self.volume.left(client);
    }

    pub fn invalidate(&mut self) {
        self.settings.reviews.clear();
        self.volume.reviews.clear();
        self.awake = Arc::new(());
    }

    pub fn finish(&mut self) {
        self.settings.finish();
        self.volume.finish();
    }
}

fn counter_changed() -> String {
    tr("The high flow NEXT volume counter changed. Read it again before resetting it.")
}

fn decode(text: &str) -> Option<Settings> {
    Settings::from_report(&hex::decode(text)?).ok()
}

fn check(found: &Found, awake: &Weak<()>) -> Result<(), String> {
    if awake.strong_count() == 0 || HighFlow::selected(Some(&found.serial))? != *found {
        return Err(changed());
    }
    Ok(())
}

fn identify(device: &mut HighFlow, found: &Found, awake: &Weak<()>) -> Result<Status, String> {
    let status = device.verified_status(found, Duration::from_secs(3))?;
    if awake.strong_count() == 0 {
        return Err(changed());
    }
    Ok(status)
}

fn open(found: &Found, writing: bool) -> Result<HighFlow, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    if writing {
        HighFlow::open_read_write(node)
    } else {
        HighFlow::open_read_only(node)
    }
    .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

fn recall<T: serde::de::DeserializeOwned, U>(
    path: &Path,
    pick: impl Fn(T) -> Option<U>,
) -> Option<U> {
    ["pending", "json"].into_iter().find_map(|extension| {
        let bytes = std::fs::read(path.with_extension(extension)).ok()?;
        pick(serde_json::from_slice(&bytes).ok()?)
    })
}

fn stage<T: serde::de::DeserializeOwned, U>(
    path: &Path,
    copy: &[u8],
    pick: impl FnOnce(T) -> Option<U>,
) -> std::io::Result<()> {
    let pending = path.with_extension("pending");
    if pending.try_exists()?
        && serde_json::from_slice(&std::fs::read(&pending)?)
            .ok()
            .and_then(pick)
            .is_some()
    {
        std::fs::rename(&pending, path)?;
    }
    crate::profiles::write_whole(&pending, copy)
}

fn previous_settings(copy: Snapshot, firmware: u16, current: &Settings) -> Option<Settings> {
    (copy.firmware == firmware && decode(&copy.settings).as_ref() == Some(current)).then_some(())?;
    decode(&copy.previous?).filter(|old| {
        highflow::apply(current, &highflow::changes(current, old)).as_ref() == Ok(old)
    })
}

fn run(
    found: Found,
    awake: Weak<()>,
    folder: &Path,
    with_names: bool,
    write: Option<Write>,
) -> Result<Review<Snapshot>, String> {
    let mut device = open(&found, write.is_some())?;
    let status = identify(&mut device, &found, &awake)?;
    let firmware = status.firmware;
    let current = device.read_settings().map_err(|e| e.to_string())?;
    check(&found, &awake)?;
    let name = format!("highflow-{}-{firmware}", found.serial);
    let (current, written_names, status) = if let Some(write) = write {
        if firmware != write.firmware || current != write.before {
            return Err(changed());
        }
        write.save(&mut device, &found, &awake, folder, &name)?
    } else {
        (current, None, status)
    };
    let dir = folder.join(&name);
    let previous = recall(&dir.join("last.json"), |s: Snapshot| {
        previous_settings(s, firmware, &current)
    });
    let mut snapshot = Snapshot::new(firmware, &current, previous.as_ref())
        .with_alarms(highflow::samples(&status));
    if with_names || written_names.is_some() {
        let result = written_names.map_or_else(|| device.read_names(), Ok);
        snapshot.names = Some(result.map_err(|e| e.to_string()).map(|names| {
            let previous = recall(&dir.join("last-names.json"), |copy: names::Snapshot| {
                copy.restore(&names)
            });
            names::Snapshot::new(&names, previous.as_ref())
        }));
    }
    check(&found, &awake)?;
    Ok(Review { found, snapshot })
}

impl Write {
    fn stage_copy(&self, path: &Path, copy: &[u8]) -> std::io::Result<()> {
        match &self.target {
            Target::Settings(_) => stage(path, copy, |s: Snapshot| {
                previous_settings(s, self.firmware, &self.before)
            }),
            Target::Names { before, .. } => {
                stage(path, copy, |s: names::Snapshot| s.restore(before))
            }
        }
    }

    fn save(
        self,
        device: &mut HighFlow,
        found: &Found,
        awake: &Weak<()>,
        folder: &Path,
        name: &str,
    ) -> Result<(Settings, Option<Names>, Status), String> {
        if let Target::Names { before, .. } = &self.target
            && device.read_names().map_err(|e| e.to_string())? != *before
        {
            return Err(changed());
        }
        let (keep, copy, file) = match &self.target {
            Target::Settings(after) => (
                crate::profiles::keep_found(folder, name, self.before.as_report()),
                serde_json::to_vec(&Snapshot::new(self.firmware, after, Some(&self.before))),
                "last.json",
            ),
            Target::Names { before, after } => (
                crate::profiles::keep_names(folder, name, before.as_report()),
                serde_json::to_vec(&names::Snapshot::new(after, Some(before))),
                "last-names.json",
            ),
        };
        let copy = copy.map_err(|e| e.to_string())?;
        let path = folder.join(name).join(file);
        let pending = path.with_extension("pending");
        keep.and_then(|_| self.stage_copy(&path, &copy))
            .map_err(|e| {
                trf(
                    "Could not keep a copy of the original high flow NEXT data. Nothing was written. {0}",
                    &[&e],
                )
            })?;
        let fresh = |device: &mut HighFlow| {
            let status =
                device.fresh_verified_status(found, self.firmware, Duration::from_secs(3))?;
            check(found, awake)?;
            Ok::<_, String>(status)
        };
        let live = fresh(device)?;
        if device.read_settings().map_err(|e| e.to_string())? != self.before {
            return Err(changed());
        }
        let (settings, names) = match self.target {
            Target::Settings(after) => {
                highflow::check_status(&self.before, &after, &live)?;
                check(found, awake)?;
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the service's one way to write a high flow NEXT's settings"
                )]
                device
                    .write_settings(&after)
                    .map_err(|e| format!("{} {e}", uncertain()))?;
                (after, None)
            }
            Target::Names { before, after } => {
                if device.read_names().map_err(|e| e.to_string())? != before {
                    return Err(changed());
                }
                check(found, awake)?;
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the service's one way to write a high flow NEXT's names"
                )]
                device
                    .write_names(&after)
                    .map_err(|e| format!("{} {e}", uncertain()))?;
                (self.before, Some(after))
            }
        };
        std::fs::rename(pending, path).map_err(|e| format!("{} {e}", uncertain()))?;
        thread::sleep(SAVE_DELAY);
        let confirm = |device: &mut HighFlow| {
            let status = fresh(device).map_err(|_| uncertain())?;
            if device.read_settings().map_err(|_| uncertain())? != settings
                || (names.is_some() && device.read_names().ok() != names)
            {
                return Err(uncertain());
            }
            check(found, awake).map_err(|_| uncertain())?;
            Ok(status)
        };
        confirm(device)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the save that follows a high flow NEXT write"
        )]
        device.save().map_err(|e| format!("{} {e}", uncertain()))?;
        let status = confirm(device)?;
        Ok((settings, names, status))
    }
}

#[cfg(test)]
mod tests {
    use coldplate_proto::checksum::seal_report;
    use coldplate_proto::highflow::{
        NAMES_REPORT_ID, NAMES_REPORT_LEN, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, Setting,
    };

    use super::*;

    #[test]
    fn a_write_whose_read_back_was_lost_still_offers_its_exact_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last.json");
        let mut bytes = vec![0; SETTINGS_REPORT_LEN];
        bytes[..3].copy_from_slice(&[SETTINGS_REPORT_ID, 0, 1]);
        for i in 0..10 {
            let rate = 0x45 + 2 * i;
            bytes[rate..rate + 2].copy_from_slice(&((i as u16 + 1) * 200).to_be_bytes());
        }
        bytes[0x290..0x296].copy_from_slice(&[0xff, 0xf1, 0, 128, 1, 244]);
        bytes[0x298] = 0xa5;
        seal_report(&mut bytes);
        let older = Settings::from_report(&bytes).unwrap();
        let mut before = older.clone();
        before.set(Setting::InternalOffset, 100).unwrap();
        let mut after = before.clone();
        after.set(Setting::InternalOffset, 250).unwrap();
        let pair = |new, old| serde_json::to_vec(&Snapshot::new(1017, new, Some(old))).unwrap();
        let undo = |current: &Settings, firmware| {
            recall(&path, |copy| previous_settings(copy, firmware, current))
        };
        let staged = |current: &Settings, copy: Vec<u8>| {
            stage(&path, &copy, |s| previous_settings(s, 1017, current)).unwrap();
        };
        std::fs::write(&path, pair(&before, &older)).unwrap();
        staged(&before, pair(&after, &before));
        assert_eq!(undo(&after, 1017).as_ref(), Some(&before));
        assert_eq!(undo(&before, 1017).as_ref(), Some(&older));
        assert_eq!(undo(&after, 1019), None);

        staged(&after, pair(&before, &after));
        assert_eq!(undo(&after, 1017).as_ref(), Some(&before));
        assert_eq!(undo(&before, 1017).as_ref(), Some(&after));
        std::fs::write(path.with_extension("pending"), b"incomplete").unwrap();
        assert_eq!(undo(&after, 1017).as_ref(), Some(&before));
        assert_eq!(undo(&before, 1017), None);
    }

    #[test]
    fn lost_names_read_back_and_an_interrupted_undo_keep_the_exact_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last-names.json");
        let mut bytes = [0; NAMES_REPORT_LEN];
        bytes[0] = NAMES_REPORT_ID;
        bytes[2] = 1;
        bytes[3..8].copy_from_slice(b"Meter");
        seal_report(&mut bytes);
        let older = Names::from_report(&bytes).unwrap();
        let rename = |names: &Names, name: &str| {
            let change = names::Change {
                slot: "flow".into(),
                name: name.into(),
            };
            names::renamed(names, &[change]).unwrap()
        };
        let before = rename(&older, "Loop");
        let after = rename(&before, "Pump");
        let pair = |new, old| serde_json::to_vec(&names::Snapshot::new(new, Some(old))).unwrap();
        let undo = |current: &Names| recall(&path, |copy: names::Snapshot| copy.restore(current));
        let staged = |current: &Names, copy: Vec<u8>| {
            stage(&path, &copy, |s: names::Snapshot| s.restore(current)).unwrap();
        };
        std::fs::write(&path, pair(&before, &older)).unwrap();
        staged(&before, pair(&after, &before));
        assert_eq!(undo(&after).as_ref(), Some(&before));
        assert_eq!(undo(&before).as_ref(), Some(&older));

        staged(&after, pair(&before, &after));
        assert_eq!(undo(&after).as_ref(), Some(&before));
        assert_eq!(undo(&before).as_ref(), Some(&after));
        std::fs::write(path.with_extension("pending"), b"incomplete").unwrap();
        assert_eq!(undo(&after).as_ref(), Some(&before));
        assert_eq!(undo(&before), None);
    }
}
