use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use coldplate_device::hidraw::{self, Found};
use coldplate_device::highflow::{HighFlow, SAVE_DELAY};
use coldplate_ipc::highflow::{self, Edit, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, hex};
use coldplate_proto::highflow::{Settings, Status, alarms_firing_at_once};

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
        edit: Option<Edit>,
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
                .filter(|(read, review)| *read == edit.read && review.found == found)
                .ok_or_else(changed)?;
            let before = decode(&review.snapshot.settings).ok_or_else(changed)?;
            let after = edit.approved(&before, review.snapshot.alarms.as_ref())?;
            self.reviews.retain(|(_, s), _| *s != serial);
            Some((review.snapshot.firmware, before, after))
        } else {
            None
        };
        let folder = folder.to_owned();
        let awake = Arc::downgrade(&self.awake);
        let writing = write.is_some();
        let worker =
            crate::threads::spawn("high flow NEXT", move || run(found, awake, &folder, write))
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
    write: Option<(u16, Settings, Settings)>,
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
    let path = folder.join(&name).join("last.json");
    let Some((expected, before, after)) = write else {
        let previous = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok())
            .filter(|s| s.firmware == firmware && decode(&s.settings).as_ref() == Some(&current))
            .and_then(|s| decode(&s.previous?))
            .filter(|old| {
                highflow::apply(&current, &highflow::changes(&current, old)).as_ref() == Ok(old)
            });
        return Ok(Review {
            found,
            snapshot: Snapshot::new(firmware, &current, previous.as_ref())
                .with_alarms(highflow::samples(&status)),
        });
    };
    if firmware != expected || current != before {
        return Err(changed());
    }
    let snapshot = Snapshot::new(firmware, &after, Some(&before));
    let copy = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
    let pending = path.with_file_name("pending.json");
    crate::profiles::keep_found(folder, &name, before.as_report())
        .and_then(|_| crate::profiles::write_whole(&pending, &copy))
        .map_err(|e| {
            trf(
                "Could not keep the original high flow NEXT settings. Nothing was written. {0}",
                &[&e],
            )
        })?;
    let live = identify(&mut device, &found, &awake)?;
    if live.firmware != expected || device.read_settings().map_err(|e| e.to_string())? != before {
        return Err(changed());
    }
    highflow::check_alarms(&before, &after, &highflow::samples(&live))?;
    if !alarms_firing_at_once(&before, &after, &live).is_empty() {
        return Err(tr(
            "The new calibration could trigger an alarm or the reading is missing. Nothing was written.",
        ));
    }
    check(&found, &awake)?;
    device
        .write_settings(&after)
        .map_err(|e| format!("{} {e}", uncertain()))?;
    std::fs::rename(pending, path).map_err(|e| format!("{} {e}", uncertain()))?;
    thread::sleep(SAVE_DELAY);
    let confirm = |device: &mut HighFlow| {
        let status = identify(device, &found, &awake).map_err(|_| uncertain())?;
        if status.firmware != expected || device.read_settings().map_err(|_| uncertain())? != after
        {
            return Err(uncertain());
        }
        check(&found, &awake).map_err(|_| uncertain())?;
        Ok(highflow::samples(&status))
    };
    confirm(&mut device)?;
    device.save().map_err(|e| format!("{} {e}", uncertain()))?;
    let alarms = confirm(&mut device)?;
    Ok(Review {
        found,
        snapshot: snapshot.with_alarms(alarms),
    })
}
