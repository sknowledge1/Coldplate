use std::collections::HashMap;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};

use crate::datalog::{DataLog, LogFiles};

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Key {
    pub id: String,
    pub generation: u64,
}

pub type Contents = (Option<u64>, Vec<String>);

pub enum Job {
    Configure(Vec<Key>),
    Row {
        key: Key,
        time: u64,
        columns: Arc<[String]>,
        values: Vec<Option<f64>>,
    },
    Prune(Key, u64, u64),
    Delete(Key, String, u64, u64),
    Clear(Key),
    Read(Key, SyncSender<LogFiles>),
    Flush,
}

impl Job {
    pub fn bytes(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Configure(keys) => {
                    keys.capacity() * size_of::<Key>()
                        + keys.iter().map(|k| k.id.capacity()).sum::<usize>()
                }
                Self::Row {
                    key,
                    columns,
                    values,
                    ..
                } => {
                    key.id.capacity()
                        + columns.len() * size_of::<String>()
                        + columns.iter().map(String::capacity).sum::<usize>()
                        + values.capacity() * size_of::<Option<f64>>()
                }
                Self::Delete(key, value, ..) => key.id.capacity() + value.capacity(),
                Self::Prune(key, ..) | Self::Read(key, _) | Self::Clear(key) => key.id.capacity(),
                Self::Flush => 0,
            }
    }
}

pub struct Report {
    pub changed: Vec<(Key, Contents)>,
    pub result: Result<(), String>,
    pub finished: Instant,
}

pub struct Writer {
    dir: PathBuf,
    logs: HashMap<Key, DataLog>,
}

impl Writer {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            logs: HashMap::new(),
        }
    }

    pub fn run(&mut self, job: Job) -> Report {
        let mut changed = Vec::new();
        let result = self.apply(job, &mut changed);
        Report {
            changed,
            result,
            finished: Instant::now(),
        }
    }

    fn log(&mut self, key: &Key) -> Result<&mut DataLog, String> {
        self.logs
            .get_mut(key)
            .ok_or_else(|| tr("There is no such data log."))
    }

    fn apply(&mut self, job: Job, changed: &mut Vec<(Key, Contents)>) -> Result<(), String> {
        match job {
            Job::Configure(keys) => {
                let mut deleted = 0;
                let mut failures = Vec::new();
                self.logs.retain(|key, log| {
                    if keys.contains(key) {
                        return true;
                    }
                    log.retire();
                    if let Err(error) = log.clear_count(&mut deleted) {
                        failures.push(format!("{}: {error}", key.id));
                        return true;
                    }
                    false
                });
                for key in keys {
                    if self.logs.keys().any(|old| old.id == key.id && *old != key) {
                        continue;
                    }
                    if !self.logs.contains_key(&key) {
                        let log = DataLog::new(self.dir.join(&key.id));
                        changed.push((key.clone(), log.contents()));
                        self.logs.insert(key, log);
                    }
                }
                if !failures.is_empty() {
                    // i18n: {0} is a file count, {1} lists log IDs and file errors
                    return Err(trf(
                        "The log list was saved. Files removed: {0}. Could not finish deleting: {1}",
                        &[&deleted, &failures.join(", ")],
                    ));
                }
            }
            Job::Row {
                key,
                time,
                columns,
                values,
            } => {
                let log = self.log(&key)?;
                log.append(time, &columns, &values)
                    .map_err(|error| error.to_string())?;
            }
            Job::Prune(key, time, keep) => {
                let log = self.log(&key)?;
                let result = log.prune(time, keep);
                if !matches!(result, Ok(0)) {
                    changed.push((key, log.contents()));
                }
                result.map_err(|error| error.to_string())?;
            }
            Job::Delete(key, value, from, to) => {
                let log = self.log(&key)?;
                let mut deleted = 0;
                let result = log.delete_count(&value, from, to, &mut deleted);
                changed.push((key, log.contents()));
                result.map_err(|error| {
                    // i18n: {0} is a reading count, {1} what went wrong
                    trf(
                        "Could not finish deleting readings. Readings removed: {0}. {1}",
                        &[&deleted, &error],
                    )
                })?;
            }
            Job::Clear(key) => {
                let log = self.log(&key)?;
                let mut deleted = 0;
                let result = log.clear_count(&mut deleted);
                changed.push((key, log.contents()));
                result.map_err(|error| {
                    // i18n: {0} is a file count, {1} what went wrong
                    trf(
                        "Could not finish clearing the log. Files removed: {0}. {1}",
                        &[&deleted, &error],
                    )
                })?;
            }
            Job::Read(key, files) => {
                let _ = files.try_send(self.log(&key)?.files_to_read());
            }
            Job::Flush => {
                let mut errors = Vec::new();
                for (key, log) in &self.logs {
                    if let Err(error) = log.flush() {
                        errors.push(format!("{}: {error}", key.id));
                    }
                }
                if !errors.is_empty() {
                    return Err(errors.join(", "));
                }
            }
        }
        Ok(())
    }
}
