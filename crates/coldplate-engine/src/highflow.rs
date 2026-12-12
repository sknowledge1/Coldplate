use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use coldplate_device::hidraw::{self, Found};
use coldplate_device::highflow::{HighFlow, SAVE_DELAY};
use coldplate_ipc::highflow::{self, Change, Snapshot, names};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, hex};
use coldplate_proto::highflow::{Names, Settings, Status, alarms_firing_at_once};

fn changed() -> String {
    tr("The high flow NEXT or its settings changed. Read the device again and review the change.")
}

fn uncertain() -> String {
    tr("The save is unconfirmed. Read the high flow NEXT again before making another change.")
}

struct Review {
    found: Found,
    snapshot: Snapshot,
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

struct Job {
    client: Option<u64>,
    query: u32,
    writing: bool,
    worker: JoinHandle<Result<Review, String>>,
}

#[derive(Default)]
pub(crate) struct Watch {
    jobs: BTreeMap<String, Job>,
    reviews: BTreeMap<(u64, String), (u32, Review)>,
    awake: Arc<()>,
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
        if self.jobs.contains_key(&serial) {
            return Err(tr(
                "The high flow NEXT is busy. Wait for it to finish and read it again.",
            ));
        }
        let found = HighFlow::selected(Some(&serial))?;
        let review = self.reviews.remove(&(client, serial.clone()));
        let write = if let Some(edit) = edit {
            let (_, review) = review
                .filter(|(read, review)| *read == edit.read() && review.found == found)
                .ok_or_else(changed)?;
            let before = decode(&review.snapshot.settings).ok_or_else(changed)?;
            let target = match edit {
                Change::Settings(edit) => {
                    Target::Settings(edit.approved(&before, review.snapshot.alarms.as_ref())?)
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
            self.reviews.retain(|(_, s), _| *s != serial);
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
        let worker = crate::threads::spawn("high flow NEXT", move || {
            run(found, awake, &folder, with_names, write)
        })
        .map_err(|error| crate::threads::problem(&error))?;
        self.jobs.insert(
            serial,
            Job {
                client: Some(client),
                query,
                writing,
                worker,
            },
        );
        Ok(())
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        for (serial, job) in self.jobs.extract_if(.., |_, job| job.worker.is_finished()) {
            let Some(client) = job.client else { continue };
            let query = job.query;
            let result = job
                .worker
                .join()
                .unwrap_or_else(|_| Err(if job.writing { uncertain() } else { changed() }))
                .map(|review| {
                    let answer = review.snapshot.clone();
                    self.reviews
                        .insert((client, serial.clone()), (query, review));
                    answer
                });
            answers.push((
                client,
                Event::HighFlowSettings {
                    serial,
                    query,
                    result,
                },
            ));
        }
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.reviews.retain(|(id, _), _| *id != client);
        for job in self
            .jobs
            .values_mut()
            .filter(|job| job.client == Some(client))
        {
            job.client = None;
        }
    }

    pub fn invalidate(&mut self) {
        self.reviews.clear();
        self.awake = Arc::new(());
    }

    pub fn finish(&mut self) {
        for job in std::mem::take(&mut self.jobs)
            .into_values()
            .filter(|j| j.writing)
        {
            let _ = job.worker.join();
        }
    }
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

fn run(
    found: Found,
    awake: Weak<()>,
    folder: &Path,
    with_names: bool,
    write: Option<Write>,
) -> Result<Review, String> {
    let node = found.node.as_ref().ok_or_else(changed)?;
    let mut device = if write.is_some() {
        HighFlow::open_read_write(node)
    } else {
        HighFlow::open_read_only(node)
    }
    .map_err(|e| hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly))?;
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
    let previous = std::fs::read(dir.join("last.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok())
        .filter(|s| s.firmware == firmware && decode(&s.settings).as_ref() == Some(&current))
        .and_then(|s| decode(&s.previous?))
        .filter(|old| {
            highflow::apply(&current, &highflow::changes(&current, old)).as_ref() == Ok(old)
        });
    let mut snapshot = Snapshot::new(firmware, &current, previous.as_ref())
        .with_alarms(highflow::samples(&status));
    if with_names || written_names.is_some() {
        let result = written_names.map_or_else(|| device.read_names(), Ok);
        snapshot.names = Some(result.map_err(|e| e.to_string()).map(|names| {
            let previous = std::fs::read(dir.join("last-names.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<names::Snapshot>(&bytes).ok())
                .and_then(|copy| copy.restore(&names));
            names::Snapshot::new(&names, previous.as_ref())
        }));
    }
    check(&found, &awake)?;
    Ok(Review { found, snapshot })
}

impl Write {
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
        keep.and_then(|_| crate::profiles::write_whole(&pending, &copy))
            .map_err(|e| {
                trf(
                    "Could not keep a copy of the original high flow NEXT data. Nothing was written. {0}",
                    &[&e],
                )
            })?;
        let live = identify(device, found, awake)?;
        if live.firmware != self.firmware
            || device.read_settings().map_err(|e| e.to_string())? != self.before
        {
            return Err(changed());
        }
        let (settings, names) = match self.target {
            Target::Settings(after) => {
                highflow::check_alarms(&self.before, &after, &highflow::samples(&live))?;
                if !alarms_firing_at_once(&self.before, &after, &live).is_empty() {
                    return Err(tr(
                        "The new calibration could trigger an alarm or the reading is missing. Nothing was written.",
                    ));
                }
                check(found, awake)?;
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
                device
                    .write_names(&after)
                    .map_err(|e| format!("{} {e}", uncertain()))?;
                (self.before, Some(after))
            }
        };
        std::fs::rename(pending, path).map_err(|e| format!("{} {e}", uncertain()))?;
        thread::sleep(SAVE_DELAY);
        let confirm = |device: &mut HighFlow| {
            let status = identify(device, found, awake).map_err(|_| uncertain())?;
            if status.firmware != self.firmware
                || device.read_settings().map_err(|_| uncertain())? != settings
                || (names.is_some() && device.read_names().ok() != names)
            {
                return Err(uncertain());
            }
            check(found, awake).map_err(|_| uncertain())?;
            Ok(status)
        };
        confirm(device)?;
        device.save().map_err(|e| format!("{} {e}", uncertain()))?;
        let status = confirm(device)?;
        Ok((settings, names, status))
    }
}
