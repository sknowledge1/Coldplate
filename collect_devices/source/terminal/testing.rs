use std::io::{self, BufRead, Write};
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf};

use super::{TICK, Talk};
use crate::ask::Answers;
use crate::record::Recording;
use crate::signals::{Signals, forget_typed};
use crate::testing::{self, Earlier, News, Running, Tests};
use crate::trial::keep::{Choice, Restored};

impl<I: BufRead, O: Write> Talk<I, O> {
    pub(super) fn earlier(&mut self) -> io::Result<()> {
        testing::earlier()
            .iter()
            .try_for_each(|one| self.settle(one))
    }

    fn settle(&mut self, one: &Earlier) -> io::Result<()> {
        let mut newer: Option<Vec<String>> = None;
        self.say("")?;
        self.say(&testing::ended_early(one))?;
        loop {
            if let Some(newer) = &newer {
                self.list(&testing::changed_since(), newer)?;
            }
            let choices = [
                tr("Decide later"),
                tr("Put the old settings back"),
                tr("Keep the present settings"),
            ];
            self.choices(&choices, "\n  ")?;
            let choice = match self.choose("  >", choices.len())? {
                0 => {
                    one.leave();
                    return Ok(());
                }
                1 => newer.as_ref().map(|_| Choice::PutBack),
                _ => Some(Choice::KeepNew),
            };
            self.say(&tr("Please wait a few seconds…"))?;
            match one.settle(choice) {
                Ok(Restored::Ask(places)) => newer = Some(places),
                Ok(_) => return self.say(&testing::settled(one, choice)),
                Err(why) => self.say(&why)?,
            }
        }
    }

    pub(super) fn tests(
        &mut self,
        copies: &mut [Recording],
        answers: &Answers,
        demo: bool,
    ) -> io::Result<bool> {
        self.say("")?;
        let mut tests = match Tests::offer(copies, answers, demo) {
            Ok(tests) => tests,
            Err(why) => {
                self.say(&why)?;
                return Ok(true);
            }
        };
        for line in testing::about() {
            self.say(&line)?;
        }
        for offer in &mut tests.offers {
            self.say("")?;
            if offer.changes.is_empty() {
                self.say(&offer.name)?;
                for line in &offer.left_out {
                    self.say(&format!("  {line}"))?;
                }
                continue;
            }
            self.say(&format!("{} · {}", offer.name, offer.time))?;
            for (title, lines) in [
                (tr("What the tests do:"), &offer.changes),
                (tr("Left out:"), &offer.left_out),
            ] {
                if !lines.is_empty() {
                    self.say(&format!("  {title}"))?;
                }
                for line in lines {
                    self.say(&format!("  - {line}"))?;
                }
            }
            // i18n: {0} is a device
            let question = trf("Run these tests on the {0}?", &[&offer.name]);
            offer.agreed = self.agree(&question, false)?;
            for pump in offer.pumps.iter_mut().filter(|_| offer.agreed) {
                self.say(&format!("  {}", pump.text))?;
                self.say(&format!("  {}", testing::about_pump()))?;
                pump.agreed = self.agree(&tr("Run this pump test at the end?"), false)?;
            }
        }
        let Some(time) = tests.time() else {
            return self
                .say(&tr("No tests. Nothing was changed."))
                .map(|()| true);
        };
        self.say("")?;
        self.say(&time)?;
        self.say(&tr(
            "Leave the computer on and idle. Ctrl+C stops the tests and puts your settings back.",
        ))?;
        if !self.round(&mut tests, copies, Tests::start)? {
            return Ok(false);
        }
        let pumps = tests.pump_tests();
        if pumps.is_empty() {
            return Ok(true);
        }
        self.say("")?;
        for (device, text) in &pumps {
            self.say(&format!("{device} · {text}"))?;
        }
        self.say(&testing::watch_pump())?;
        if self.agree(
            &tr("Are you at the computer? Start the pump test now?"),
            false,
        )? {
            return self.round(&mut tests, copies, |tests, _| tests.start_pumps());
        }
        Ok(true)
    }

    fn round(
        &mut self,
        tests: &mut Tests,
        copies: &mut [Recording],
        start: impl Fn(&Tests, bool) -> Running,
    ) -> io::Result<bool> {
        let mut anyway = false;
        loop {
            let question = match self.follow(&start(tests, anyway))? {
                News::Sleeps(why) => {
                    self.say(&why)?;
                    anyway = true;
                    tr("Start the tests now?")
                }
                News::Ended(ended) => match tests.ended(copies, ended) {
                    Ok(()) => {
                        if let Some(danger) = tests.danger() {
                            self.warn(danger)?;
                        }
                        for (title, lines) in tests.told() {
                            self.list(&title, &lines)?;
                        }
                        return Ok(!Signals::ends());
                    }
                    Err(why) => {
                        self.say(&why)?;
                        tr("Try again?")
                    }
                },
                News::Failed(why) => {
                    self.say(&why)?;
                    tr("Try again?")
                }
                News::Now(_) => continue,
            };
            if Signals::ends() || !self.agree(&question, false)? {
                return Ok(!Signals::ends());
            }
        }
    }

    fn follow(&mut self, running: &Running) -> io::Result<News> {
        let mut now = None;
        let mut shown = String::new();
        let mut warned = None;
        let mut stopping = false;
        loop {
            match running.news() {
                Some(News::Now(progress)) => {
                    if progress.warning != warned {
                        if let Some(warning) = &progress.warning {
                            self.warn(warning)?;
                        }
                        warned.clone_from(&progress.warning);
                    }
                    let due = Instant::now() + Duration::from_secs(progress.left);
                    now = Some((progress, due));
                }
                Some(end) => {
                    self.say("")?;
                    forget_typed();
                    return Ok(end);
                }
                None => std::thread::sleep(TICK),
            }
            if running.stopping() && !stopping {
                stopping = true;
                self.say("")?;
                self.say(&testing::stopping())?;
            }
            let line = now.as_ref().map(|(progress, due)| {
                let left = due.saturating_duration_since(Instant::now()).as_secs();
                format!(
                    "{} · {} · {}",
                    progress.device,
                    testing::title(progress.test),
                    testing::time_left(left)
                )
            });
            if let Some(line) = line.filter(|line| *line != shown) {
                let width = shown.chars().count();
                write!(self.output, "\r{line:width$}")?;
                self.output.flush()?;
                shown = line;
            }
        }
    }

    fn warn(&mut self, text: &str) -> io::Result<()> {
        let line = "!".repeat(72);
        self.say(&format!("\x07\n\n{line}\n\n{text}\n\n{line}\n"))
    }
}
