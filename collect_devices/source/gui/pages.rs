use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::JoinHandle;

use coldplate_i18n::trf;

use super::{Collector, Session};
use crate::record::Recording;
use crate::{demo, platform};

pub(super) enum News {
    Page(String),
    Done(Vec<Recording>, Result<(), String>),
}

pub(super) struct Reading {
    pub stop: Arc<AtomicBool>,
    pub news: mpsc::Receiver<News>,
    pub thread: Option<JoinHandle<()>>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

impl Session {
    pub(super) fn kept_copies(&self) -> impl Iterator<Item = &Recording> {
        let kept = |copy: &&Recording| self.include[usize::from(copy.place) - 1];
        self.copies.iter().filter(kept)
    }

    pub(super) fn to_read(&self) -> Vec<Recording> {
        let mut copies: Vec<Recording> = self.kept_copies().cloned().collect();
        if copies.iter().all(|copy| copy.pages.is_some()) {
            for copy in &mut copies {
                copy.pages = None;
            }
        }
        copies
    }

    pub(super) fn read_pages(&mut self, ui: &Collector) {
        self.sharing.read_again(ui);
        let demo = ui.get_demo();
        let Some(read) = platform::PAGES.map(|read| if demo { demo::pages } else { read }) else {
            return;
        };
        let mut copies = self.to_read();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (tell, news) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let page = |text| {
                let _ = tell.send(News::Page(text));
            };
            let done = read(&mut copies, &stopped, &mut { page });
            let _ = tell.send(News::Done(copies, done));
        });
        self.reading = Some(Reading {
            stop,
            news,
            thread: Some(thread),
        });
    }

    pub(super) fn pages(&mut self, ui: &Collector) {
        while let Some(news) = self.reading.as_ref().and_then(|r| r.news.try_recv().ok()) {
            let (copies, done) = match news {
                News::Page(text) => {
                    ui.set_activity(text.into());
                    continue;
                }
                News::Done(copies, done) => (copies, done),
            };
            let without = self.names(copies.iter().filter(|copy| copy.pages.is_none()));
            for copy in copies {
                let old = self.copies.iter_mut().find(|c| c.place == copy.place);
                if let Some(old) = old.filter(|old| copy.pages.is_some() || old.pages.is_none()) {
                    *old = copy;
                }
            }
            let left = self.names(self.kept_copies().filter(|copy| copy.pages.is_none()));
            let message = match done {
                Ok(()) if without.is_empty() => String::new(),
                Ok(()) => trf("The Windows software shows no pages of {0}.", &[&without]),
                Err(problem) if left.is_empty() => problem,
                // i18n: {0} lists devices
                Err(problem) => problem + "\n" + &trf("Pages still missing: {0}.", &[&left]),
            };
            self.reading = None;
            ui.set_reading_pages(false);
            ui.set_busy(false);
            ui.set_message(message.into());
            self.refresh(ui);
        }
    }
}
