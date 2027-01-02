use std::collections::BTreeMap;
use std::collections::btree_map::{Entry, VacantEntry};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;

use coldplate_device::hidraw::Found;
use coldplate_ipc::Event;
use coldplate_ipc::i18n::trf;

use crate::usb_readings::Report;

pub(crate) const NOBODY: u64 = u64::MAX - 1;

pub(crate) fn closed(device: &str) -> String {
    // i18n: a line of the event log; someone closed the window right after they saved a change; {0} is a device, D5 NEXT or aquaero
    trf(
        "The window was closed before a change to the {0} was written. Nothing was changed.",
        &[&device],
    )
}

pub(crate) fn failure(event: &Event) -> Option<&str> {
    match event {
        Event::QuadroSettings { report, .. } | Event::QuadroNames { report, .. } => {
            report.as_ref().err()
        }
        Event::QuadroProfiles { result, .. } => result.as_ref().err(),
        Event::Farbwerk360Settings { result, .. } => result.as_ref().err(),
        Event::HighFlowSettings { result, .. } => result.as_ref().err(),
        Event::HighFlowVolume { result, .. } => result.as_ref().err(),
        Event::D5NextSettings { result, .. } => result.as_ref().err(),
        Event::D5NextNames { result, .. } => result.as_ref().err(),
        Event::AquaeroSettings { result, .. } => result.as_ref().err(),
        Event::AquastreamXtSettings { report, .. } => report.as_ref().err(),
        Event::Aquaero4Names { note, .. } => Some(note).filter(|note| !note.is_empty()),
        _ => None,
    }
    .map(String::as_str)
}

pub(crate) struct Reviews<T, K = ()> {
    connection: Arc<()>,
    clients: BTreeMap<(u64, K), (u32, T)>,
}

impl<T, K> Default for Reviews<T, K> {
    fn default() -> Self {
        Self {
            connection: Arc::default(),
            clients: BTreeMap::new(),
        }
    }
}

impl<T, K: Ord> Reviews<T, K> {
    pub fn connection(&self) -> Weak<()> {
        Arc::downgrade(&self.connection)
    }

    pub fn remember(&mut self, client: u64, kind: K, query: u32, snapshot: T) {
        self.clients.insert((client, kind), (query, snapshot));
    }

    pub fn take(&mut self, client: u64, kind: K) -> Option<(u32, T)> {
        self.clients.remove(&(client, kind))
    }

    pub fn shown(&self, client: u64, kind: K, read: u32) -> Option<&T> {
        let (query, snapshot) = self.clients.get(&(client, kind))?;
        (*query == read).then_some(snapshot)
    }

    pub fn approved(&mut self, client: u64, kind: K, read: u32) -> Option<(u32, T)> {
        self.take(client, kind).filter(|(query, _)| *query == read)
    }

    pub fn clear(&mut self, kind: &K) {
        self.clients.retain(|(_, reviewed), _| reviewed != kind);
    }

    pub fn left(&mut self, client: u64) {
        self.clients.retain(|(id, _), _| *id != client);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operation {
    Read,
    ReadWithNames,
    Write,
}

impl Operation {
    pub fn settings(writing: bool) -> Self {
        if writing { Self::Write } else { Self::Read }
    }
}

struct Job<W> {
    clients: BTreeMap<u64, u32>,
    connection: Weak<()>,
    operation: Operation,
    written: Arc<AtomicBool>,
    worker: W,
}

pub(crate) struct Request<'a, T, W> {
    entry: VacantEntry<'a, String, Job<W>>,
    found: Found,
    reviews: &'a mut Reviews<T>,
    client: u64,
    query: u32,
    operation: Operation,
    pub written: Arc<AtomicBool>,
}

impl<T, W> Request<'_, T, W> {
    pub fn review(&mut self, read: u32) -> Option<(u32, T)> {
        self.reviews.approved(self.client, (), read)
    }

    pub fn start(
        self,
        start: impl FnOnce(Found, Weak<()>) -> Result<W, String>,
    ) -> Result<(), String> {
        let connection = self.reviews.connection();
        let worker = start(self.found, connection.clone())?;
        if self.operation == Operation::Write {
            self.reviews.clear(&());
        }
        self.entry.insert(Job {
            clients: BTreeMap::from([(self.client, self.query)]),
            connection,
            operation: self.operation,
            written: self.written,
            worker,
        });
        Ok(())
    }
}

impl<T: Send + 'static, E: Send + 'static> Request<'_, T, Thread<T, E>> {
    pub fn spawn(
        self,
        work: impl FnOnce(Found, Weak<()>) -> Result<T, E> + Send + 'static,
    ) -> Result<(), String> {
        self.start(|found, connection| {
            crate::threads::spawn("device settings", move || work(found, connection))
                .map(Some)
                .map_err(|error| crate::threads::problem(&error))
        })
    }
}

pub(crate) struct Devices<T, W> {
    jobs: BTreeMap<String, Job<W>>,
    devices: BTreeMap<String, (Found, Reviews<T>)>,
}

impl<T, W> Default for Devices<T, W> {
    fn default() -> Self {
        Self {
            jobs: BTreeMap::new(),
            devices: BTreeMap::new(),
        }
    }
}

impl<T, W> Devices<T, W> {
    pub fn look<R: Report>(&mut self, nodes: &[Found]) {
        self.retain(|found| R::select(nodes, &found.serial).ok() == Some(found));
    }

    pub fn retain(&mut self, mut connected: impl FnMut(&Found) -> bool) {
        self.devices.retain(|_, (found, _)| connected(found));
    }

    pub fn invalidate(&mut self) {
        self.devices.clear();
    }

    pub fn busy(&self, serial: &str) -> bool {
        self.jobs.contains_key(serial)
    }

    pub fn writing(&self, serial: &str) -> bool {
        self.jobs
            .get(serial)
            .is_some_and(|job| job.operation == Operation::Write)
    }

    pub fn forget(&mut self, client: u64, serial: &str) {
        if let Some((_, reviews)) = self.devices.get_mut(serial) {
            reviews.take(client, ());
        }
    }

    pub fn request(
        &mut self,
        client: u64,
        found: Found,
        query: u32,
        operation: Operation,
        busy: impl FnOnce() -> String,
    ) -> Result<Option<Request<'_, T, W>>, String> {
        let serial = found.serial.clone();
        let (seen, reviews) = self
            .devices
            .entry(serial.clone())
            .or_insert_with(|| (found.clone(), Reviews::default()));
        if *seen != found {
            *seen = found.clone();
            *reviews = Reviews::default();
        }
        let entry = match self.jobs.entry(serial) {
            Entry::Occupied(mut entry) => {
                let job = entry.get_mut();
                if operation == Operation::Write
                    || operation != job.operation
                    || !job.connection.ptr_eq(&reviews.connection())
                {
                    return Err(busy());
                }
                reviews.take(client, ());
                job.clients.insert(client, query);
                return Ok(None);
            }
            Entry::Vacant(entry) => entry,
        };
        if operation != Operation::Write {
            reviews.take(client, ());
        }
        Ok(Some(Request {
            entry,
            found,
            reviews,
            client,
            query,
            operation,
            written: Arc::default(),
        }))
    }

    pub fn poll<R, E>(
        &mut self,
        mut poll: impl FnMut(&mut W, bool) -> Option<Result<R, E>>,
        failed: impl Fn(bool) -> E,
        mut answer: impl FnMut(&str, u64, u32, &Result<R, E>) -> Option<T>,
    ) {
        self.jobs.retain(|serial, job| {
            let writing = job.operation == Operation::Write;
            let Some(mut result) = poll(&mut job.worker, writing) else {
                return true;
            };
            if writing && result.is_err() && job.connection.strong_count() != 0 {
                self.devices.remove(serial);
            }
            let mut device = self
                .devices
                .get_mut(serial)
                .filter(|(_, reviews)| job.connection.ptr_eq(&reviews.connection()));
            if device.is_none() && result.is_ok() {
                result = Err(failed(writing));
            }
            for (&client, &query) in &job.clients {
                let snapshot = answer(serial, client, query, &result);
                if let (Some((_, reviews)), Some(snapshot)) = (&mut device, snapshot) {
                    reviews.remember(client, (), query, snapshot);
                }
            }
            if writing && job.clients.is_empty() {
                answer(serial, NOBODY, 0, &result);
            }
            false
        });
    }

    pub fn left(&mut self, client: u64) {
        for (_, reviews) in self.devices.values_mut() {
            reviews.left(client);
        }
        for job in self.jobs.values_mut() {
            job.clients.remove(&client);
        }
    }

    pub fn writes(&mut self) -> impl Iterator<Item = W> {
        std::mem::take(&mut self.jobs)
            .into_values()
            .filter(|j| j.operation == Operation::Write)
            .map(|job| job.worker)
    }
}

type Thread<T, E> = Option<JoinHandle<Result<T, E>>>;

pub(crate) type Requests<T, E = String> = Devices<T, Thread<T, E>>;

impl<T: Clone + Send + 'static, E: Clone + Send + 'static> Requests<T, E> {
    pub fn answers(
        &mut self,
        answers: &mut Vec<(u64, Event)>,
        event: impl Fn(String, u32, Result<T, E>) -> Event,
        changed: fn() -> E,
        unconfirmed: fn() -> E,
    ) {
        self.answers_if(answers, event, changed, unconfirmed, |_| true);
    }

    pub fn answers_if(
        &mut self,
        answers: &mut Vec<(u64, Event)>,
        event: impl Fn(String, u32, Result<T, E>) -> Event,
        changed: fn() -> E,
        unconfirmed: fn() -> E,
        keep_review: impl Fn(&T) -> bool,
    ) {
        for (serial, job) in &self.jobs {
            if job.connection.strong_count() != 0 && job.written.swap(false, Ordering::Relaxed) {
                answers.extend(job.clients.iter().map(|(&client, &query)| {
                    let serial = serial.clone();
                    (client, Event::SettingsWritten { serial, query })
                }));
            }
        }
        let failed = |writing| if writing { unconfirmed() } else { changed() };
        self.poll(
            |worker, writing| {
                let worker = worker.take_if(|w| w.is_finished())?;
                Some(worker.join().unwrap_or_else(|_| Err(failed(writing))))
            },
            failed,
            |serial, client, query, result| {
                answers.push((client, event(serial.to_owned(), query, result.clone())));
                result.as_ref().ok().filter(|t| keep_review(t)).cloned()
            },
        );
    }

    pub fn finish(&mut self) {
        for worker in self.writes().flatten() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests;
