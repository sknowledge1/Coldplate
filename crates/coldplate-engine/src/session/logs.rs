use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Event, LogSet, LogState};

use super::{Outcome, Session, in_quotes};
use crate::datalog::LogFiles;
use crate::events::EventLog;
use crate::logwrite::{Contents, Job, Key, Report, Writer};
use crate::storage::{self, Queue};
use crate::threads;

#[derive(Default)]
struct Entry {
    generation: u64,
    contents: Contents,
    last: Option<u64>,
    missed: usize,
    recover_after: u64,
}

enum Tag {
    Row(Key, u64, u64, Arc<[String]>),
    Prune(Key),
    Change(u64),
    Inspect,
    Read,
    Flush(Instant),
}

#[derive(Default)]
pub(super) struct Logs {
    queue: Option<Queue<Job, Tag, Report>>,
    entries: HashMap<String, Entry>,
    changing: HashSet<u64>,
    next: u64,
    flush_pending: usize,
    timed_out: bool,
}

impl Logs {
    pub(super) fn busy(&self) -> bool {
        self.queue.as_ref().is_some_and(|queue| queue.len() != 0)
    }

    #[cfg(test)]
    pub(super) fn stall(&mut self, release: Receiver<()>) {
        self.queue = Some(
            Queue::start("test-log", move |_| {
                assert!(!matches!(
                    release.recv_timeout(std::time::Duration::from_secs(15)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ));
                Report {
                    changed: Vec::new(),
                    result: Ok(()),
                    finished: Instant::now(),
                }
            })
            .unwrap(),
        );
    }

    fn key(&self, id: &str) -> Result<Key, String> {
        let entry = self
            .entries
            .get(id)
            .ok_or_else(|| tr("There is no such data log."))?;
        Ok(Key {
            id: id.to_owned(),
            generation: entry.generation,
        })
    }

    fn entry(&mut self, key: &Key) -> Option<&mut Entry> {
        self.entries
            .get_mut(&key.id)
            .filter(|entry| entry.generation == key.generation)
    }

    fn queue(&mut self) -> Result<&mut Queue<Job, Tag, Report>, String> {
        self.queue.as_mut().ok_or_else(storage::stopped)
    }

    fn push(&mut self, job: Job, tag: Tag) -> Result<(), String> {
        let mut bytes = job.bytes() + size_of::<Tag>();
        if let Tag::Row(key, ..) | Tag::Prune(key) = &tag {
            bytes += key.id.capacity();
        }
        self.queue()?.push(job, tag, bytes)
    }

    pub(super) fn read(&mut self, id: &str) -> Result<Receiver<LogFiles>, String> {
        let key = self.key(id)?;
        let (send, wait) = mpsc::sync_channel(1);
        let job = Job::Read(key, send);
        let bytes = job.bytes() + size_of::<Tag>();
        self.queue()?.barrier(job, Tag::Read, bytes)?;
        Ok(wait)
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub(super) fn record(
        &mut self,
        time: u64,
        log: &LogSet,
        read: impl Fn(&String) -> Option<f64>,
        prune: bool,
        events: &EventLog,
    ) {
        let Ok(key) = self.key(&log.id) else { return };
        let due = self.entries[&log.id]
            .last
            .is_none_or(|last| time < last || time - last >= u64::from(log.interval));
        if due && log.active && !log.values.is_empty() && log.interval != 0 {
            self.next += 1;
            let columns: Arc<[String]> = log.values.clone().into();
            let job = Job::Row {
                key: key.clone(),
                time,
                columns: Arc::clone(&columns),
                values: log.values.iter().map(read).collect(),
            };
            let tag = Tag::Row(key.clone(), self.next, time, columns);
            if let Err(problem) = self.push(job, tag) {
                self.missed(&key, self.next, &problem, events);
            }
            if let Some(entry) = self.entry(&key) {
                entry.last = Some(time);
            }
        }
        if prune
            && log.keep_seconds != 0
            && let Err(error) = self.push(
                Job::Prune(key.clone(), time, log.keep_seconds),
                Tag::Prune(key),
            )
        {
            prune_failed(&log.id, &error, events);
        }
    }

    fn missed(&mut self, key: &Key, sequence: u64, problem: &str, events: &EventLog) {
        if let Some(entry) = self.entry(key) {
            if entry.missed == 0 {
                // i18n: {0} is a data log ID, {1} the error
                events.note(&trf(
                    "Log {0} missed a row: {1}",
                    &[&in_quotes(&key.id), &problem],
                ));
            }
            entry.missed += 1;
            entry.recover_after = entry.recover_after.max(sequence);
        }
    }

    pub(super) fn flush(&mut self, events: &EventLog) {
        if let Some(queue) = &mut self.queue {
            match queue.flush(Job::Flush, Tag::Flush(Instant::now() + storage::SLEEP)) {
                Ok(()) => self.flush_pending += 1,
                Err(message) => events.note(&message),
            }
        }
    }

    pub(super) fn stop(&mut self, deadline: Instant, events: &EventLog) {
        if let Some(queue) = &mut self.queue {
            if let Err(error) = queue.flush(Job::Flush, Tag::Flush(deadline)) {
                events.note(&error);
            }
            queue.close();
            if !queue.join(deadline) {
                self.timed_out = true;
            }
        }
    }
}

fn prune_failed(id: &str, error: &str, events: &EventLog) {
    // i18n: {0} is a log ID, {1} what went wrong
    events.note(&trf(
        "Cannot remove old readings from {0}: {1}",
        &[&in_quotes(id), &error],
    ));
}

impl Session {
    pub fn changing_log(&self, client: u64) -> bool {
        self.logs.changing.contains(&client)
    }

    pub(super) fn logs_event(&self) -> Event {
        Event::Logs {
            csv: true,
            logs: self
                .config
                .logs
                .iter()
                .map(|log| {
                    let (since, logged) = self
                        .logs
                        .entries
                        .get(&log.id)
                        .map(|entry| entry.contents.clone())
                        .unwrap_or_default();
                    LogState {
                        log: log.clone(),
                        since,
                        logged,
                    }
                })
                .collect(),
        }
    }

    pub(super) fn configure_logs(
        &mut self,
        client: Option<u64>,
        logs: Vec<LogSet>,
    ) -> Result<(), String> {
        if self.logs.queue.is_none() {
            let mut writer = Writer::new(self.folders.logs.clone());
            self.logs.queue = Some(
                Queue::start("coldplate-log-write", move |job| writer.run(job))
                    .map_err(|error| threads::problem(&error))?,
            );
        }
        let keys: Vec<Key> = logs
            .iter()
            .map(|log| {
                self.logs.key(&log.id).unwrap_or_else(|_| {
                    self.logs.next += 1;
                    Key {
                        id: log.id.clone(),
                        generation: self.logs.next,
                    }
                })
            })
            .collect();
        let job = Job::Configure(keys.clone());
        self.logs.queue()?.check(job.bytes() + size_of::<Tag>())?;
        if client.is_some() {
            let mut changed = self.config.clone();
            changed.logs = logs;
            self.commit(changed)?;
        }
        self.logs
            .entries
            .retain(|id, _| keys.iter().any(|key| key.id == *id));
        for key in keys {
            self.logs.entries.entry(key.id).or_insert_with(|| Entry {
                generation: key.generation,
                ..Entry::default()
            });
        }
        self.prune_at = 0;
        self.logs
            .push(job, client.map_or(Tag::Inspect, Tag::Change))?;
        if let Some(client) = client {
            self.logs.changing.insert(client);
        }
        Ok(())
    }

    pub(super) fn erase(
        &mut self,
        client: u64,
        id: String,
        range: Option<(String, u64, u64)>,
    ) -> Outcome {
        let key = match self.logs.key(&id) {
            Ok(key) => key,
            Err(error) => return Outcome::failed(error),
        };
        let (job, reset) = if let Some((value, from, to)) = range {
            if to < from {
                return Outcome::failed(tr("That is not a stretch of the log."));
            }
            let reset = self.logs.entries[&id]
                .last
                .is_some_and(|t| (from..=to).contains(&t));
            (Job::Delete(key.clone(), value, from, to), reset)
        } else {
            (Job::Clear(key.clone()), true)
        };
        if let Err(error) = self.logs.push(job, Tag::Change(client)) {
            return Outcome::failed(error);
        }
        if reset && let Some(entry) = self.logs.entry(&key) {
            entry.last = None;
        }
        self.logs.changing.insert(client);
        Outcome::default()
    }

    pub fn storage_updates(&mut self) -> Vec<(u64, Outcome)> {
        let mut updates = Vec::new();
        let mut exported = self.exports_done();
        if self.automatic.completed(&self.events) {
            exported.push(self.exports_event());
        }
        if !exported.is_empty() {
            updates.push((
                0,
                Outcome {
                    broadcast: exported,
                    reply: Vec::new(),
                },
            ));
        }
        let mut changed = false;
        while let Some((tag, report)) = self.logs.queue.as_mut().and_then(Queue::take) {
            let result = report.and_then(|report| {
                for (key, contents) in report.changed {
                    if let Some(entry) = self.logs.entry(&key)
                        && entry.contents != contents
                    {
                        entry.contents = contents;
                        changed = true;
                    }
                }
                report.result.map(|_| report.finished)
            });
            match tag {
                Tag::Change(client) => {
                    self.logs.changing.remove(&client);
                    let mut outcome = match result {
                        Ok(_) => Outcome::done(Vec::new()),
                        Err(problem) => {
                            self.note(&problem);
                            Outcome::failed(problem)
                        }
                    };
                    outcome.broadcast.push(self.logs_event());
                    updates.push((client, outcome));
                    changed = false;
                }
                Tag::Row(key, sequence, time, columns) => match result {
                    Err(error) => self.logs.missed(&key, sequence, &error, &self.events),
                    Ok(_) => {
                        if let Some(entry) = self.logs.entry(&key) {
                            if entry.missed > 0 && sequence > entry.recover_after {
                                // i18n: {0} is a data log ID, {1} how many rows were lost
                                self.events.note(&trf(
                                    "Log {0} writes again. Rows missed: {1}.",
                                    &[&in_quotes(&key.id), &entry.missed],
                                ));
                                entry.missed = 0;
                            }
                            if entry.contents.0.is_none_or(|since| since > time) {
                                entry.contents.0 = Some(time);
                                changed = true;
                            }
                            for column in columns.iter() {
                                if !entry.contents.1.contains(column) {
                                    entry.contents.1.push(column.clone());
                                    changed = true;
                                }
                            }
                        }
                    }
                },
                Tag::Prune(key) => {
                    if let Err(error) = result {
                        prune_failed(&key.id, &error, &self.events);
                    }
                }
                Tag::Flush(deadline) => {
                    self.logs.flush_pending = self.logs.flush_pending.saturating_sub(1);
                    match result {
                        Ok(at) if at > deadline => {
                            self.note(&tr("The log flush finished after its deadline."))
                        }
                        Ok(_) => {}
                        Err(error) => {
                            self.note(&trf("Could not flush the data logs: {0}", &[&error]))
                        }
                    }
                }
                Tag::Inspect | Tag::Read => {
                    if let Err(problem) = result {
                        self.note(&problem);
                    }
                }
            }
        }
        if self.logs.timed_out
            && let Some(queue) = &mut self.logs.queue
        {
            let message = storage::late(queue.len());
            if queue.len() > 0 {
                self.events.note(&message);
            }
            for tag in queue.unconfirmed() {
                if let Tag::Change(client) = tag {
                    self.logs.changing.remove(&client);
                    let mut outcome = Outcome::failed(&message);
                    outcome.broadcast.push(self.logs_event());
                    updates.push((client, outcome));
                }
            }
        }
        if changed {
            updates.push((
                0,
                Outcome {
                    broadcast: vec![self.logs_event()],
                    reply: Vec::new(),
                },
            ));
        }
        updates
    }

    pub fn resume_storage(&mut self) {
        self.automatic.resume(&self.events);
        if self.logs.flush_pending > 0
            && let Some(queue) = &self.logs.queue
        {
            self.note(&storage::late(queue.len()));
        }
    }
}
