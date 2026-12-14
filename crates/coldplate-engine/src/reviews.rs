use std::collections::BTreeMap;
use std::thread::JoinHandle;

use coldplate_device::hidraw::Found;
use coldplate_ipc::Event;

pub(crate) struct Review<T> {
    pub found: Found,
    pub snapshot: T,
}

struct Job<T, E> {
    client: Option<u64>,
    query: u32,
    writing: bool,
    worker: JoinHandle<Result<Review<T>, E>>,
}

pub(crate) struct Requests<T, E = String> {
    jobs: BTreeMap<String, Job<T, E>>,
    pub reviews: BTreeMap<(u64, String), (u32, Review<T>)>,
}

impl<T, E> Default for Requests<T, E> {
    fn default() -> Self {
        Self {
            jobs: BTreeMap::new(),
            reviews: BTreeMap::new(),
        }
    }
}

impl<T: Clone + Send + 'static, E: Send + 'static> Requests<T, E> {
    pub fn busy(&self, serial: &str) -> bool {
        self.jobs.contains_key(serial)
    }

    pub fn writing(&self, serial: &str) -> bool {
        self.jobs.get(serial).is_some_and(|job| job.writing)
    }

    pub fn start(
        &mut self,
        client: u64,
        serial: String,
        query: u32,
        writing: bool,
        work: impl FnOnce() -> Result<Review<T>, E> + Send + 'static,
    ) -> Result<(), String> {
        let worker = crate::threads::spawn("device settings", work)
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
        for (serial, job) in self.jobs.extract_if(.., |_, job| job.worker.is_finished()) {
            let Some(client) = job.client else { continue };
            let query = job.query;
            let result = job
                .worker
                .join()
                .unwrap_or_else(|_| {
                    Err(if job.writing {
                        unconfirmed()
                    } else {
                        changed()
                    })
                })
                .map(|review| {
                    if !keep_review(&review.snapshot) {
                        return review.snapshot;
                    }
                    let answer = review.snapshot.clone();
                    self.reviews
                        .insert((client, serial.clone()), (query, review));
                    answer
                });
            answers.push((client, event(serial, query, result)));
        }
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

    pub fn finish(&mut self) {
        for job in std::mem::take(&mut self.jobs)
            .into_values()
            .filter(|j| j.writing)
        {
            let _ = job.worker.join();
        }
    }
}
