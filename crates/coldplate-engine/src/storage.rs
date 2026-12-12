use std::collections::VecDeque;
use std::io;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, trf};

use crate::threads;

const JOBS: usize = 256;
const BYTES: usize = 8 * 1024 * 1024;
pub const DRAIN: Duration = Duration::from_secs(5);
pub const SLEEP: Duration = Duration::from_millis(250);

pub fn busy() -> String {
    tr("Too many files are waiting to be written. Try again in a moment.")
}

pub fn stopped() -> String {
    tr("The file writer stopped. Check the files before trying again.")
}

pub fn late(count: usize) -> String {
    // i18n: {0} is how many file operations may still be unfinished
    trf(
        "Time ran out waiting for storage. Operations still unconfirmed: {0}.",
        &[&count],
    )
}

pub struct Queue<J, T, R> {
    jobs: Option<SyncSender<J>>,
    pending: VecDeque<(usize, T)>,
    bytes: usize,
    replies: Receiver<R>,
    thread: Option<JoinHandle<()>>,
}

impl<J: Send + 'static, T, R: Send + 'static> Queue<J, T, R> {
    pub fn start(name: &str, mut process: impl FnMut(J) -> R + Send + 'static) -> io::Result<Self> {
        let (jobs, work) = mpsc::sync_channel(JOBS + 2);
        let (results, replies) = mpsc::channel();
        let thread = threads::spawn(name, move || {
            for job in work {
                let _ = results.send(process(job));
            }
        })?;
        Ok(Self {
            jobs: Some(jobs),
            pending: VecDeque::new(),
            bytes: 0,
            replies,
            thread: Some(thread),
        })
    }

    pub fn check(&self, bytes: usize) -> Result<(), String> {
        if self.jobs.is_none() || self.thread.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(stopped());
        }
        if self.pending.len() >= JOBS || bytes > BYTES - self.bytes {
            return Err(busy());
        }
        Ok(())
    }

    pub fn push(&mut self, job: J, tag: T, bytes: usize) -> Result<(), String> {
        self.check(bytes)?;
        self.send(job, tag, bytes)
    }

    pub fn barrier(&mut self, job: J, tag: T, bytes: usize) -> Result<(), String> {
        if self.pending.len() > JOBS || bytes > BYTES - self.bytes {
            return Err(busy());
        }
        self.send(job, tag, bytes)
    }

    pub fn flush(&mut self, job: J, tag: T) -> Result<(), String> {
        if self.pending.len() >= JOBS + 2 {
            return Err(busy());
        }
        self.send(job, tag, 0)
    }

    fn send(&mut self, job: J, tag: T, bytes: usize) -> Result<(), String> {
        let jobs = self.jobs.as_ref().ok_or_else(stopped)?;
        jobs.try_send(job).map_err(|_| stopped())?;
        self.bytes += bytes;
        self.pending.push_back((bytes, tag));
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn tags(&self) -> impl Iterator<Item = &T> {
        self.pending.iter().map(|(_, tag)| tag)
    }

    pub fn revise_latest(
        &mut self,
        bytes: usize,
        candidate: impl Fn(&T) -> bool,
        revise: impl FnOnce(&mut T) -> bool,
    ) -> bool {
        if self.jobs.is_none() || self.thread.as_ref().is_none_or(JoinHandle::is_finished) {
            return false;
        }
        let Some((old, tag)) = self.pending.iter_mut().rfind(|(_, tag)| candidate(tag)) else {
            return false;
        };
        if bytes > BYTES - self.bytes + *old || !revise(tag) {
            return false;
        }
        self.bytes = self.bytes - *old + bytes;
        *old = bytes;
        true
    }

    pub fn take(&mut self) -> Option<(T, Result<R, String>)> {
        let result = match self.replies.try_recv() {
            Ok(answer) => Ok(answer),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(stopped()),
        };
        let (bytes, tag) = self.pending.pop_front()?;
        self.bytes -= bytes;
        Some((tag, result))
    }

    pub fn close(&mut self) {
        self.jobs = None;
    }

    pub fn join(&mut self, deadline: Instant) -> bool {
        if let Some(thread) = self.thread.take() {
            while !thread.is_finished() {
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            return thread.join().is_ok();
        }
        true
    }

    pub fn unconfirmed(&mut self) -> Vec<T> {
        self.bytes = 0;
        self.pending.drain(..).map(|(_, tag)| tag).collect()
    }
}
