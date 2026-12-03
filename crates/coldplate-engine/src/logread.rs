use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use coldplate_ipc::Event;

use crate::datalog::LogFiles;
use crate::session::LOG_READ_THREAD;

const MOST_WAITING: usize = 256;

pub enum Read {
    Series {
        query: u32,
        values: Vec<String>,
        from: u64,
        to: u64,
        points: usize,
    },
    Held {
        query: u32,
        value: String,
    },
}

impl Read {
    pub fn of_nothing(&self) -> Event {
        match *self {
            Self::Series { query, .. } => Event::LogData {
                query,
                series: Vec::new(),
            },
            Self::Held { query, .. } => Event::LogValue {
                query,
                first: None,
                last: None,
                count: 0,
            },
        }
    }

    fn run(&self, files: &LogFiles, dropped: &AtomicBool) -> Option<Event> {
        match self {
            Self::Series {
                query,
                values,
                from,
                to,
                points,
            } => files
                .query(values, *from, *to, *points, dropped)
                .map(|series| Event::LogData {
                    query: *query,
                    series,
                }),
            Self::Held { query, value } => files.held(value, dropped).map(|held| Event::LogValue {
                query: *query,
                first: held.first,
                last: held.last,
                count: held.count,
            }),
        }
    }
}

struct Job {
    id: u64,
    files: LogFiles,
    read: Read,
    dropped: Arc<AtomicBool>,
}

struct Waiting {
    id: u64,
    client: u64,
    series: Option<u32>,
    dropped: Arc<AtomicBool>,
}

struct Worker {
    jobs: Sender<Job>,
    finished: Receiver<(u64, Event)>,
}

#[derive(Default)]
pub struct LogReads {
    worker: Option<Worker>,
    waiting: Vec<Waiting>,
    next: u64,
}

impl LogReads {
    pub fn full(&self) -> bool {
        self.waiting.len() >= MOST_WAITING
    }

    pub fn busy(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn drop_where(&mut self, gone: impl Fn(&Waiting) -> bool) {
        self.waiting.retain(|waiting| {
            let gone = gone(waiting);
            if gone {
                waiting.dropped.store(true, Ordering::Relaxed);
            }
            !gone
        });
    }

    pub fn left(&mut self, client: u64) {
        self.drop_where(|waiting| waiting.client == client);
    }

    pub fn ask(
        &mut self,
        client: u64,
        files: LogFiles,
        read: Read,
        replaces: Option<u32>,
    ) -> io::Result<()> {
        let series = match read {
            Read::Series { query, .. } => Some(query),
            Read::Held { .. } => None,
        };
        self.drop_where(|waiting| {
            waiting.client == client
                && match series {
                    Some(_) => replaces.is_some() && waiting.series == replaces,
                    None => waiting.series.is_none(),
                }
        });

        let worker = if let Some(worker) = &self.worker {
            worker
        } else {
            let (jobs, queue) = mpsc::channel::<Job>();
            let (answers, finished) = mpsc::channel();
            thread::Builder::new()
                .name(LOG_READ_THREAD.into())
                .spawn(move || {
                    for job in queue {
                        if let Some(event) = job.read.run(&job.files, &job.dropped)
                            && answers.send((job.id, event)).is_err()
                        {
                            break;
                        }
                    }
                })?;
            self.worker.insert(Worker { jobs, finished })
        };
        let dropped = Arc::new(AtomicBool::new(false));
        self.next += 1;
        let job = Job {
            id: self.next,
            files,
            read,
            dropped: Arc::clone(&dropped),
        };
        if worker.jobs.send(job).is_err() {
            self.worker = None;
            self.waiting.clear();
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.waiting.push(Waiting {
            id: self.next,
            client,
            series,
            dropped,
        });
        Ok(())
    }

    pub fn answers(&mut self, wait: bool) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        while let Some(worker) = &self.worker {
            let answer = if wait && !self.waiting.is_empty() {
                worker
                    .finished
                    .recv()
                    .map_err(|_| TryRecvError::Disconnected)
            } else {
                worker.finished.try_recv()
            };
            match answer {
                Ok((id, event)) => {
                    if let Some(place) = self.waiting.iter().position(|waiting| waiting.id == id) {
                        answers.push((self.waiting.swap_remove(place).client, event));
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.waiting.clear();
                }
            }
        }
        answers
    }
}
