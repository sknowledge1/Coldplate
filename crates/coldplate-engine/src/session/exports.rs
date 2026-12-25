use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::{ExportFormat, ExportSet, taking};

use super::in_quotes;
use crate::events::EventLog;
use crate::storage::{self, Queue};
use crate::threads;

pub(super) type Labels = HashMap<String, (String, &'static str)>;
type Row = (String, String, Option<f64>, &'static str);

pub(super) struct Snapshot {
    time: u64,
    rows: Vec<Row>,
}

impl Snapshot {
    pub(super) fn capture(
        time: u64,
        export: &ExportSet,
        labels: &Labels,
        read: impl Fn(&String) -> Option<f64>,
    ) -> Self {
        let rows = export
            .values
            .iter()
            .map(|id| {
                let (name, unit) = labels
                    .get(id)
                    .map_or((id, ""), |(name, unit)| (name, *unit));
                (id.clone(), name.clone(), read(id), unit)
            })
            .collect();
        Self { time, rows }
    }

    fn bytes(&self, target: &Target) -> usize {
        2 * size_of::<Job>()
            + 4 * size_of::<usize>()
            + size_of::<Target>()
            + target.path.capacity()
            + target.id.capacity()
            + target.name.capacity()
            + size_of::<Mutex<Option<Self>>>()
            + self.rows.capacity() * size_of::<Row>()
            + self
                .rows
                .iter()
                .map(|(id, name, ..)| id.capacity() + name.capacity())
                .sum::<usize>()
    }
}

pub(super) struct Target {
    id: String,
    pub(super) path: PathBuf,
    name: String,
    format: ExportFormat,
}

#[derive(Clone)]
enum Job {
    Write {
        target: Arc<Target>,
        sequence: u64,
        slot: Arc<Mutex<Option<Snapshot>>>,
    },
    Flush(Instant),
}

impl Job {
    fn run(self, folder: &Path) -> io::Result<Instant> {
        if let Self::Write { target, slot, .. } = self {
            let snapshot = slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .ok_or_else(|| io::Error::other(storage::stopped()))?;
            target.write(folder, snapshot)?;
        }
        Ok(Instant::now())
    }

    fn replace(
        &mut self,
        target: &Arc<Target>,
        next: u64,
        snapshot: &mut Option<Snapshot>,
    ) -> bool {
        if let Self::Write {
            target: old,
            sequence,
            slot,
        } = self
            && Arc::ptr_eq(old, target)
            && let Ok(mut pending) = slot.try_lock()
            && pending.is_some()
        {
            *pending = snapshot.take();
            *sequence = next;
            return true;
        }
        false
    }

    fn writes(&self, path: &Path) -> bool {
        matches!(self, Self::Write { target, .. } if target.path == path)
    }
}

type Writer = Queue<Job, Job, io::Result<Instant>>;

enum Submission {
    Queued,
    Replaced,
}

struct Entry {
    target: Arc<Target>,
    last: Option<u64>,
    problem: Option<String>,
    skipped: usize,
    recover_after: u64,
}

impl Entry {
    fn report_skipped(&mut self, events: &EventLog) {
        if self.skipped > 0 {
            // i18n: {0} is an export name, {n} how many scheduled writes were skipped
            events.note(&trn(
                "Export {0} skipped {n} write.",
                "Export {0} skipped {n} writes.",
                self.skipped,
                &[&in_quotes(&self.target.name)],
            ));
            self.skipped = 0;
        }
    }

    fn failed(&mut self, problem: String, events: &EventLog) -> bool {
        if self.problem.is_none() {
            // i18n: {0} is the name of an automatic export, {1} what went wrong
            events.note(&trf(
                "Export {0} cannot be written: {1}. It is tried again at its next time.",
                &[
                    &in_quotes(&self.target.name),
                    &problem.trim_end_matches('.'),
                ],
            ));
        }
        let changed = self.problem.as_ref() != Some(&problem);
        self.problem = Some(problem);
        changed
    }

    fn written(&mut self, sequence: u64, events: &EventLog) -> bool {
        if sequence < self.recover_after {
            return false;
        }
        self.report_skipped(events);
        if self.problem.take().is_some() {
            // i18n: {0} is the name of an automatic export
            events.note(&trf(
                "Export {0} writes again.",
                &[&in_quotes(&self.target.name)],
            ));
            return true;
        }
        false
    }
}

#[derive(Default)]
pub(super) struct Automatic {
    queue: Option<Writer>,
    entries: HashMap<String, Entry>,
    sequence: u64,
}

impl Automatic {
    #[cfg(test)]
    pub(super) fn stall(&mut self, folder: PathBuf, release: std::sync::mpsc::Receiver<()>) {
        self.queue = Some(
            Queue::start("test-export", move |job: Job| {
                assert!(!matches!(
                    release.recv_timeout(std::time::Duration::from_secs(15)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ));
                job.run(&folder)
            })
            .unwrap(),
        );
    }

    pub(super) fn problems(&self) -> BTreeMap<String, String> {
        self.entries
            .iter()
            .filter_map(|(id, entry)| Some((id.clone(), entry.problem.clone()?)))
            .collect()
    }

    pub(super) fn reconfigure(&mut self, old: &[ExportSet], new: &[ExportSet], events: &EventLog) {
        self.entries.retain(|id, entry| {
            entry.last = None;
            let unchanged = new
                .iter()
                .any(|export| &export.id == id && old.contains(export));
            if !unchanged {
                entry.report_skipped(events);
            }
            unchanged
        });
    }

    pub(super) fn due(&mut self, export: &ExportSet, time: u64) -> Option<Arc<Target>> {
        if !self.entries.contains_key(&export.id) {
            let target = Arc::new(Target {
                id: export.id.clone(),
                path: export.file()?,
                name: export.name.clone(),
                format: export.format,
            });
            self.entries.insert(
                export.id.clone(),
                Entry {
                    target,
                    last: None,
                    problem: None,
                    skipped: 0,
                    recover_after: 0,
                },
            );
        }
        let entry = self.entries.get_mut(&export.id)?;
        if entry
            .last
            .is_some_and(|last| time >= last && time - last < u64::from(export.interval))
        {
            return None;
        }
        entry.last = Some(time);
        Some(Arc::clone(&entry.target))
    }

    pub(super) fn busy(&self) -> bool {
        self.queue.as_ref().is_some_and(|queue| queue.len() != 0)
    }

    pub(super) fn writing(&self, path: &Path) -> bool {
        self.queue
            .as_ref()
            .is_some_and(|queue| queue.tags().any(|job| job.writes(path)))
    }

    pub(super) fn submit(
        &mut self,
        target: Arc<Target>,
        snapshot: Snapshot,
        in_use: bool,
        folder: &Path,
        events: &EventLog,
    ) -> bool {
        self.sequence += 1;
        let result = if in_use {
            Err(tr("Another export is writing this file."))
        } else {
            self.enqueue(&target, snapshot, folder)
        };
        if matches!(result, Ok(Submission::Queued)) {
            return false;
        }
        let Some(entry) = self.entries.get_mut(&target.id) else {
            return false;
        };
        entry.skipped += 1;
        entry.recover_after = self.sequence;
        result.is_err_and(|problem| entry.failed(problem, events))
    }

    fn enqueue(
        &mut self,
        target: &Arc<Target>,
        snapshot: Snapshot,
        folder: &Path,
    ) -> Result<Submission, String> {
        let queue = if let Some(queue) = &mut self.queue {
            queue
        } else {
            let folder = folder.to_owned();
            self.queue.insert(
                Queue::start("coldplate-automatic", move |job: Job| job.run(&folder))
                    .map_err(|e| threads::problem(&e))?,
            )
        };
        let bytes = snapshot.bytes(target);
        let mut snapshot = Some(snapshot);
        if target.format != ExportFormat::Csv
            && queue.revise_latest(
                bytes,
                |job| matches!(job, Job::Flush(_)) || job.writes(&target.path),
                |job| job.replace(target, self.sequence, &mut snapshot),
            )
        {
            return Ok(Submission::Replaced);
        }
        let job = Job::Write {
            target: Arc::clone(target),
            sequence: self.sequence,
            slot: Arc::new(Mutex::new(snapshot)),
        };
        queue.push(job.clone(), job, bytes)?;
        Ok(Submission::Queued)
    }

    pub(super) fn completed(&mut self, events: &EventLog) -> bool {
        let mut changed = false;
        while let Some((job, result)) = self.queue.as_mut().and_then(Queue::take) {
            let result = result.and_then(|outcome| outcome.map_err(|e| e.to_string()));
            match job {
                Job::Flush(deadline) => match result {
                    Ok(at) if at > deadline => events.note(&tr(
                        "Automatic exports finished flushing after their deadline.",
                    )),
                    Ok(_) => {}
                    Err(error) => events.note(&error),
                },
                Job::Write {
                    target, sequence, ..
                } => {
                    if let Some(entry) = self.entries.get_mut(&target.id)
                        && Arc::ptr_eq(&entry.target, &target)
                    {
                        changed |= match result {
                            Ok(_) => entry.written(sequence, events),
                            Err(error) => entry.failed(error, events),
                        };
                    } else if let Err(error) = result {
                        // i18n: {0} is an export name, {1} what went wrong
                        events.note(&trf(
                            "An earlier write of export {0} failed: {1}",
                            &[&in_quotes(&target.name), &error],
                        ));
                    }
                }
            }
        }
        changed
    }

    pub(super) fn flush(&mut self, deadline: Instant, events: &EventLog) {
        if let Some(queue) = &mut self.queue
            && let Err(error) = queue.flush(Job::Flush(deadline), Job::Flush(deadline))
        {
            events.note(&error);
        }
    }

    pub(super) fn resume(&self, events: &EventLog) {
        if let Some(queue) = &self.queue
            && queue.tags().any(|job| matches!(job, Job::Flush(_)))
        {
            events.note(&storage::late(queue.len()));
        }
    }

    pub(super) fn close(&mut self) {
        if let Some(queue) = &mut self.queue {
            queue.close();
        }
    }

    pub(super) fn finish(&mut self, deadline: Instant, events: &EventLog) -> bool {
        if let Some(queue) = &mut self.queue {
            queue.join(deadline);
        }
        let changed = self.completed(events);
        if let Some(queue) = &mut self.queue
            && queue.len() != 0
        {
            events.note(&storage::late(queue.len()));
            queue.unconfirmed();
        }
        for entry in self.entries.values_mut() {
            entry.report_skipped(events);
        }
        changed
    }
}

pub(super) fn shared_file(exports: &[ExportSet], saved: &[ExportSet]) -> Option<String> {
    let shared = |list: &[ExportSet], one: &str, other: &str| {
        let find = |id: &str| list.iter().find(|export| export.id == id);
        find(one)
            .zip(find(other))
            .is_some_and(|(one, other)| one.shares_file(other))
    };
    exports.iter().enumerate().find_map(|(index, export)| {
        let other = exports[..index].iter().find(|other| {
            other.shares_file(export) && !shared(saved, &other.id, &export.id)
        })?;
        // i18n: {0} and {1} are the names of automatic exports
        Some(trf(
            "Export {0} and export {1} cannot write to the same file. Choose another file for one of them.",
            &[&in_quotes(&other.name), &in_quotes(&export.name)],
        ))
    })
}

fn xml_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

impl Target {
    fn write(&self, folder: &Path, snapshot: Snapshot) -> io::Result<()> {
        let Snapshot { time, rows } = snapshot;
        let path = &self.path;
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                // i18n: why an export is not written
                tr("the path is not a full one, beginning with /"),
            ));
        }
        if taking::within(path, folder).is_some()
            && let Some(folder) = path.parent()
        {
            fs::create_dir_all(folder)?;
        }
        let path = if std::env::var_os("FLATPAK_ID").is_some() {
            path.to_path_buf()
        } else {
            crate::portal::outside(path)
        };
        let quoted = |field: &str| {
            if field.contains([',', '"', '\n']) {
                format!("\"{}\"", field.replace('"', "\"\""))
            } else {
                field.to_string()
            }
        };
        let text = match self.format {
            ExportFormat::Json => {
                let values: Vec<serde_json::Value> = rows
                    .iter()
                    .map(|(id, name, value, unit)| {
                        serde_json::json!({"id": id, "name": name, "value": value, "unit": unit})
                    })
                    .collect();
                let mut text = serde_json::to_string_pretty(
                    &serde_json::json!({"time": time, "values": values}),
                )?;
                text.push('\n');
                text
            }
            ExportFormat::Xml => {
                let mut text = format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<coldplate time=\"{time}\">\n"
                );
                for (id, name, value, unit) in &rows {
                    let value = value.map_or_else(String::new, |value| value.to_string());
                    text.push_str(&format!(
                        "  <value id=\"{}\" name=\"{}\" unit=\"{}\">{value}</value>\n",
                        xml_text(id),
                        xml_text(name),
                        xml_text(unit)
                    ));
                }
                text.push_str("</coldplate>\n");
                text
            }
            ExportFormat::Csv => {
                let mut heading = String::from("time");
                for (_, name, _, unit) in &rows {
                    let column = if unit.is_empty() {
                        name.clone()
                    } else {
                        format!("{name} ({unit})")
                    };
                    heading.push(',');
                    heading.push_str(&quoted(&column));
                }
                let mut row = time.to_string();
                for (_, _, value, _) in &rows {
                    row.push(',');
                    if let Some(value) = value {
                        row.push_str(&value.to_string());
                    }
                }
                use std::io::BufRead as _;
                let mut first = String::new();
                match fs::File::open(&path) {
                    Ok(file) => {
                        io::BufReader::new(file).read_line(&mut first)?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                let same_heading = first.trim_end_matches(['\r', '\n']) == heading;
                if !same_heading && !first.is_empty() {
                    let mut kept = path.as_os_str().to_owned();
                    kept.push(format!(".until-{time}"));
                    fs::rename(&path, kept)?;
                }
                let mut file = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)?;
                if !same_heading {
                    writeln!(file, "{heading}")?;
                }
                writeln!(file, "{row}")?;
                return file.sync_data();
            }
        };
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_data()?;
        drop(file);
        fs::rename(&temporary, path)
    }
}
