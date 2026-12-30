use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf, trn};
use coldplate_ipc::logfile::{Layout, recorded};
use coldplate_ipc::{ExportFormat, ExportSet, logfile, taking};

use super::in_quotes;
use crate::events::EventLog;
use crate::storage::{self, Queue};
use crate::{stamp, threads};

mod windows;

/// How long the first write of an export waits for sensors that are still missing.
const HEADING_WAIT: u64 = 10;

/// The names and units of the sensors that are there.
pub(super) type Labels = HashMap<String, Label>;

pub(super) struct Label {
    pub name: String,
    pub unit: &'static str,
    /// The serial number of an OCTO.
    pub serial: Option<String>,
    /// What the Windows software calls this value, and whether it is a number with decimals.
    pub title: String,
    pub decimal: bool,
    pub column: Column,
}

/// What is known about a sensor's CSV column.
#[derive(Clone)]
pub(super) enum Column {
    Known {
        name: String,
        unit: &'static str,
    },
    /// Nothing feeds this software sensor now. The OCTO may still hold a value in a unit of its own.
    Unfed {
        name: String,
        held: Option<&'static str>,
    },
    Missing,
}

struct Row {
    id: String,
    name: String,
    value: Option<f64>,
    unit: &'static str,
    serial: Option<String>,
    title: String,
    decimal: bool,
    column: Column,
}

pub(super) struct Snapshot {
    time: u64,
    /// The same moment in milliseconds.
    at: i64,
    rows: Vec<Row>,
    waits: bool,
}

impl Snapshot {
    pub(super) fn capture(
        time: u64,
        export: &ExportSet,
        labels: &Labels,
        waits: bool,
        read: impl Fn(&String) -> Option<f64>,
    ) -> Self {
        let rows = export
            .values
            .iter()
            .map(|id| {
                let label = labels.get(id);
                Row {
                    id: id.clone(),
                    name: label.map_or(id, |label| &label.name).clone(),
                    value: read(id),
                    unit: label.map_or("", |label| label.unit),
                    serial: label.and_then(|label| label.serial.clone()),
                    title: label.map_or(id, |label| &label.title).clone(),
                    decimal: label.is_some_and(|label| label.decimal),
                    column: label.map_or(Column::Missing, |label| label.column.clone()),
                }
            })
            .collect();
        Self {
            time,
            at: stamp::now_near(time),
            rows,
            waits,
        }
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
                .map(|row| {
                    row.id.capacity()
                        + row.name.capacity()
                        + row.title.capacity()
                        + row.serial.as_ref().map_or(0, String::capacity)
                        + row.column.capacity()
                })
                .sum::<usize>()
    }
}

pub(super) struct Target {
    id: String,
    pub(super) path: PathBuf,
    name: String,
    format: ExportFormat,
    layout: Layout,
    /// Set up or changed since the service started, so a file with another heading makes way at once.
    chosen: bool,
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

enum Outcome {
    Written,
    /// Nothing was written yet, because a sensor is still missing.
    Waiting,
    Flushed(Instant),
}

impl Job {
    fn run(self, folder: &Path) -> io::Result<Outcome> {
        if let Self::Write { target, slot, .. } = self {
            let snapshot = slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .ok_or_else(|| io::Error::other(storage::stopped()))?;
            return target.write(folder, snapshot);
        }
        Ok(Outcome::Flushed(Instant::now()))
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

type Writer = Queue<Job, Job, io::Result<Outcome>>;

enum Submission {
    Queued,
    Replaced,
}

struct Entry {
    target: Arc<Target>,
    since: u64,
    written: bool,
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
    chosen: HashSet<String>,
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
        let changed = new.iter().filter(|export| !old.contains(export));
        self.chosen.extend(changed.map(|export| export.id.clone()));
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

    pub(super) fn due(&mut self, export: &ExportSet, time: u64) -> Option<(Arc<Target>, bool)> {
        if !self.entries.contains_key(&export.id) {
            let target = Arc::new(Target {
                id: export.id.clone(),
                path: export.file()?,
                name: export.name.clone(),
                format: export.format,
                layout: export.layout,
                chosen: self.chosen.contains(&export.id),
            });
            self.entries.insert(
                export.id.clone(),
                Entry {
                    target,
                    since: time,
                    written: false,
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
        let waits = !entry.written
            && time
                .checked_sub(entry.since)
                .is_some_and(|passed| passed < HEADING_WAIT);
        Some((Arc::clone(&entry.target), waits))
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
                    Ok(Outcome::Flushed(at)) if at > deadline => events.note(&tr(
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
                            Ok(Outcome::Waiting) => {
                                entry.last = None;
                                false
                            }
                            Ok(_) => {
                                entry.written = true;
                                entry.written(sequence, events)
                            }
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

impl Column {
    fn capacity(&self) -> usize {
        match self {
            Self::Known { name, .. } | Self::Unfed { name, .. } => name.capacity(),
            Self::Missing => 0,
        }
    }

    /// The name and the unit, once both are known.
    fn labels(&self) -> Option<(&str, &'static str)> {
        match self {
            Self::Known { name, unit }
            | Self::Unfed {
                name,
                held: Some(unit),
            } => Some((name, unit)),
            Self::Unfed { held: None, .. } | Self::Missing => None,
        }
    }

    fn text(&self) -> Option<String> {
        self.labels()
            .map(|(name, unit)| logfile::csv_column(name, unit))
    }

    fn is(&self, cell: &str, used: &HashSet<String>) -> bool {
        self.text()
            .is_some_and(|column| cell == logfile::unique_column(&column, used))
    }
}

impl Row {
    /// A sensor without a known unit goes under its ID until its real name begins a new file.
    fn heading(&self) -> String {
        self.column.text().unwrap_or_else(|| self.id.clone())
    }

    fn goes_under(&self, cell: &str, used: &HashSet<String>) -> bool {
        match &self.column {
            Column::Known { .. } => self.column.is(cell, used),
            Column::Unfed { name, held } => {
                (held.is_none() && cell == self.id)
                    || cell.strip_prefix(name.as_str()).is_some_and(|rest| {
                        rest.is_empty() || rest.starts_with(" (") || rest.starts_with(" #")
                    })
            }
            Column::Missing => true,
        }
    }
}

fn heading_cells(line: &str, between: char) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut quoted = false;
    let mut begins = true;
    let mut signs = line.chars().peekable();
    while let Some(sign) = signs.next() {
        match sign {
            '"' if quoted && signs.next_if_eq(&'"').is_some() => {}
            '"' if quoted => {
                quoted = false;
                continue;
            }
            // Only a sign at the start of a field puts it in quotes. Any other belongs to a name.
            '"' if begins => {
                quoted = true;
                begins = false;
                continue;
            }
            sign if sign == between && !quoted => {
                cells.push(String::new());
                begins = true;
                continue;
            }
            _ => {}
        }
        begins = false;
        if let Some(cell) = cells.last_mut() {
            cell.push(sign);
        }
    }
    cells
}

/// The fields of these sensors for a CSV file with this heading, or none if it is another
/// heading. A missing sensor counts as unchanged. A value never goes under another name or unit.
fn fields(cells: &[String], rows: &[Row]) -> Option<Vec<Option<f64>>> {
    let (time, cells) = cells.split_first()?;
    if time != "time" || cells.len() != rows.len() {
        return None;
    }
    let mut used = HashSet::from([time.clone()]);
    cells
        .iter()
        .zip(rows)
        .map(|(cell, row)| {
            let same = row.goes_under(cell, &used);
            let value = row.value.filter(|_| row.column.is(cell, &used));
            used.insert(cell.clone());
            same.then_some(value)
        })
        .collect()
}

/// Whether an export wrote CSV rows to this file before its type changed. A file that cannot be
/// read is replaced as ever, and a pipe is not opened, because that could stop all exports.
fn holds_csv(path: &Path) -> bool {
    let mut start = Vec::new();
    let recorded = recorded::IDENTIFIER.as_bytes();
    fs::metadata(path).is_ok_and(|file| file.is_file())
        && fs::File::open(path).is_ok_and(|file| {
            file.take(recorded.len() as u64)
                .read_to_end(&mut start)
                .is_ok()
        })
        && (start.starts_with(b"time,") || start.starts_with(b"time\n") || start == recorded)
}

fn free_name(path: &Path, time: u64) -> PathBuf {
    (1u32..)
        .map(|n| {
            let mut kept = path.as_os_str().to_owned();
            kept.push(format!(".until-{time}"));
            if n > 1 {
                kept.push(format!("-{n}"));
            }
            PathBuf::from(kept)
        })
        .find(|kept| fs::symlink_metadata(kept).is_err())
        .unwrap_or_else(|| path.to_path_buf())
}

impl Target {
    fn write(&self, folder: &Path, snapshot: Snapshot) -> io::Result<Outcome> {
        let Snapshot {
            time,
            at,
            rows,
            waits,
        } = snapshot;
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
        if self.format != ExportFormat::Csv {
            let missing = |row: &Row| row.value.is_none() || row.column.labels().is_none();
            if waits && rows.iter().any(missing) {
                return Ok(Outcome::Waiting);
            }
            if holds_csv(&path) {
                fs::rename(&path, free_name(&path, time))?;
            }
        }
        if self.layout == Layout::Windows && self.format == ExportFormat::Csv {
            return windows::append(&path, time, at, &rows, |empty| {
                waits && (empty || !self.chosen)
            });
        }
        let quoted = |field: &str| {
            if field.contains([',', '"', '\n']) {
                format!("\"{}\"", field.replace('"', "\"\""))
            } else {
                field.to_string()
            }
        };
        let text = match self.format {
            ExportFormat::Json | ExportFormat::Xml if self.layout == Layout::Windows => {
                windows::whole(&self.name, self.format, at, &rows)
            }
            ExportFormat::Json => {
                let values: Vec<serde_json::Value> = rows
                    .iter()
                    .map(|Row { id, name, value, unit, .. }| {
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
                for Row {
                    id,
                    name,
                    value,
                    unit,
                    ..
                } in &rows
                {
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
                use std::io::BufRead as _;
                let mut first = String::new();
                match fs::File::open(&path) {
                    Ok(file) => {
                        io::BufReader::new(file).read_line(&mut first)?;
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                let first = first.trim_end_matches(['\r', '\n']);
                let old = fields(&heading_cells(first, ','), &rows);
                if waits
                    && (first.is_empty() || !self.chosen)
                    && old.is_none()
                    && rows.iter().any(|row| row.column.labels().is_none())
                {
                    return Ok(Outcome::Waiting);
                }
                if old.is_none() && !first.is_empty() {
                    fs::rename(&path, free_name(&path, time))?;
                }
                let mut file = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)?;
                let values = if let Some(values) = old {
                    values
                } else {
                    let mut heading = String::from("time");
                    for name in logfile::unique_columns(rows.iter().map(Row::heading)) {
                        heading.push(',');
                        heading.push_str(&quoted(&name));
                    }
                    writeln!(file, "{heading}")?;
                    rows.iter()
                        .map(|row| row.value.filter(|_| row.column.labels().is_some()))
                        .collect()
                };
                let mut row = time.to_string();
                for value in values {
                    row.push(',');
                    if let Some(value) = value {
                        row.push_str(&value.to_string());
                    }
                }
                writeln!(file, "{row}")?;
                file.sync_data()?;
                return Ok(Outcome::Written);
            }
        };
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_data()?;
        drop(file);
        fs::rename(&temporary, path)?;
        Ok(Outcome::Written)
    }
}
