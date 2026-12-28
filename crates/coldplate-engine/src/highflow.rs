use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use coldplate_device::hidraw::{self, Found};
use coldplate_device::highflow::{HighFlow, SAVE_DELAY, reset_unconfirmed};
use coldplate_ipc::highflow::{self, Change, ResetVolume, Snapshot, Volume, names};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, hex};
use coldplate_proto::highflow::{Names, Settings, Status};

use crate::reviews::{Operation, Requests};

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
    written: Arc<AtomicBool>,
}

#[derive(Default)]
pub(crate) struct Watch {
    settings: Requests<Snapshot>,
    volume: Requests<Volume>,
}

fn busy() -> String {
    tr("The high flow NEXT is busy. Wait for it to finish and read it again.")
}

impl Watch {
    pub fn look(&mut self, nodes: &[Found]) {
        self.settings.look::<Status>(nodes);
        self.volume.look::<Status>(nodes);
    }

    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        with_names: bool,
        edit: Option<Change>,
        folder: &Path,
    ) -> Result<(), String> {
        if self.volume.writing(&serial) || edit.is_some() && self.volume.busy(&serial) {
            return Err(busy());
        }
        let found = HighFlow::selected(Some(&serial))?;
        let operation = if edit.is_some() {
            Operation::Write
        } else if with_names {
            Operation::ReadWithNames
        } else {
            Operation::Read
        };
        let Some(mut request) = self
            .settings
            .request(client, found, query, operation, busy)?
        else {
            return Ok(());
        };
        let write = if let Some(edit) = edit {
            let (_, review) = request.review(edit.read()).ok_or_else(changed)?;
            let before = decode(&review.settings).ok_or_else(changed)?;
            let target = match edit {
                Change::Settings(edit) => {
                    Target::Settings(edit.approved(&before, review.alarms.as_deref())?)
                }
                Change::Names(edit) => {
                    let original = review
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
            Some(Write {
                firmware: review.firmware,
                before,
                target,
                written: Arc::clone(&request.written),
            })
        } else {
            None
        };
        let folder = folder.to_owned();
        request.spawn(move |found, awake| run(found, awake, &folder, with_names, write))
    }

    pub fn volume(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        reset: Option<ResetVolume>,
    ) -> Result<(), String> {
        if self.settings.writing(&serial) || reset.is_some() && self.settings.busy(&serial) {
            return Err(busy());
        }
        let found = HighFlow::selected(Some(&serial))?;
        let Some(mut request) = self.volume.request(
            client,
            found,
            query,
            Operation::settings(reset.is_some()),
            busy,
        )?
        else {
            return Ok(());
        };
        let approval = if let Some(reset) = reset {
            let (read, review) = request.review(reset.read).ok_or_else(counter_changed)?;
            Some((reset, read, review))
        } else {
            None
        };
        request.spawn(move |found, awake| {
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
            Ok(snapshot)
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
        self.settings.invalidate();
        self.volume.invalidate();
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

pub(crate) fn open(found: &Found, writing: bool) -> Result<HighFlow, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    HighFlow::open_for_service(node, writing)
        .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))
}

fn recall<T: serde::de::DeserializeOwned, U>(
    path: &Path,
    pick: impl Fn(T) -> Option<U>,
) -> Option<U> {
    ["pending", "retry", "json"]
        .into_iter()
        .find_map(|extension| {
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
) -> Result<Snapshot, String> {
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
    Ok(snapshot)
}

impl Write {
    fn alarm_recovery(&self, path: &Path) -> Result<Option<&'static str>, String> {
        for extension in ["pending", "retry"] {
            let bytes = match std::fs::read(path.with_extension(extension)) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.to_string()),
            };
            let Some(old) = serde_json::from_slice(&bytes)
                .ok()
                .and_then(|copy| previous_settings(copy, self.firmware, &self.before))
            else {
                continue;
            };
            if highflow::alarm_review(&old, &self.before).is_none() {
                continue;
            }
            if let Target::Settings(after) = &self.target
                && old
                    .differences(&self.before)
                    .iter()
                    .all(|d| after.get(d.setting) != d.to)
            {
                return Ok(Some(extension));
            }
            return Err(if old.standby_affects_alarms(&self.before) {
                tr(
                    "The standby change is unconfirmed. On Standby, choose Restore Previous and review the change before saving another page.",
                )
            } else {
                tr(
                    "The alarm change is unconfirmed. On Alarms, choose Restore Previous and review the change before saving another page.",
                )
            });
        }
        Ok(None)
    }

    fn stage_copy(
        &self,
        path: &Path,
        copy: &[u8],
        recovery: Option<&str>,
    ) -> std::io::Result<PathBuf> {
        if let Some(keep) = recovery {
            let next = path.with_extension(if keep == "pending" {
                "retry"
            } else {
                "pending"
            });
            crate::profiles::write_whole(&next, copy)?;
            return Ok(next);
        }
        match &self.target {
            Target::Settings(_) => stage(path, copy, |s: Snapshot| {
                previous_settings(s, self.firmware, &self.before)
            }),
            Target::Names { before, .. } => {
                stage(path, copy, |s: names::Snapshot| s.restore(before))
            }
        }?;
        Ok(path.with_extension("pending"))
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
        let recovery = self.alarm_recovery(&folder.join(name).join("last.json"))?;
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
        let pending = keep.and_then(|_| self.stage_copy(&path, &copy, recovery))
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
        self.written.store(true, Ordering::Relaxed);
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
        std::fs::rename(pending, &path).map_err(|e| format!("{} {e}", uncertain()))?;
        if let Some(keep) = recovery {
            std::fs::remove_file(path.with_extension(keep))
                .map_err(|e| format!("{} {e}", uncertain()))?;
        }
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

    fn settings() -> Settings {
        let mut bytes = vec![0; SETTINGS_REPORT_LEN];
        bytes[..3].copy_from_slice(&[SETTINGS_REPORT_ID, 0, 1]);
        for i in 0..10 {
            let rate = 0x45 + 2 * i;
            bytes[rate..rate + 2].copy_from_slice(&((i as u16 + 1) * 200).to_be_bytes());
        }
        bytes[0x290..0x296].copy_from_slice(&[0xff, 0xf1, 0, 128, 1, 244]);
        bytes[0x298] = 0xa5;
        seal_report(&mut bytes);
        Settings::from_report(&bytes).unwrap()
    }

    #[test]
    fn a_display_change_waits_for_the_interrupted_alarm_change_to_be_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last.json");
        let mut original = settings();
        original.set(Setting::PageChange, 10).unwrap();
        original.set(Setting::AlarmStartupDelay, 10).unwrap();
        let mut live = original.clone();
        live.set(Setting::AlarmStartupDelay, 15).unwrap();
        let mut display = live.clone();
        display.set(Setting::PageChange, 20).unwrap();
        let request = |before: &Settings, after: &Settings| Write {
            firmware: 1017,
            before: before.clone(),
            target: Target::Settings(after.clone()),
            written: Arc::default(),
        };
        let pending = path.with_extension("pending");
        let copy = serde_json::to_vec(&Snapshot::new(1017, &live, Some(&original))).unwrap();
        std::fs::write(&pending, &copy).unwrap();
        let unrelated = request(&live, &display);
        assert!(unrelated.alarm_recovery(&path).is_err());
        assert_eq!(std::fs::read(&pending).unwrap(), copy);
        let undo = request(&live, &original);
        let held = undo.alarm_recovery(&path).unwrap();
        let reverse = serde_json::to_vec(&Snapshot::new(1017, &original, Some(&live))).unwrap();
        undo.stage_copy(&path, &reverse, held).unwrap();
        assert!(unrelated.alarm_recovery(&path).is_err());
        assert_eq!(
            recall(&path, |s| previous_settings(s, 1017, &live)),
            Some(original)
        );
        std::fs::rename(pending, &path).unwrap();
        assert_eq!(unrelated.alarm_recovery(&path), Ok(None));
    }

    #[test]
    fn a_write_whose_read_back_was_lost_still_offers_its_exact_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last.json");
        let older = settings();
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
