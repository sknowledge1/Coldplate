use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use coldplate_i18n::{tr, trf};

use crate::access::{self, Access};
use crate::ask::{Answers, Form, Question, Reply, Topic, about_outputs, questions};
use crate::collect::{Finished, Plan, Run};
use crate::copy;
use crate::folder::{self, Publish, holds, keep, public, save};
use crate::record::{Package, Recording};
use crate::{Options, Report};

#[cfg(target_os = "linux")]
mod testing;

const TICK: Duration = Duration::from_millis(50);

type Done<T> = Result<T, Box<dyn Error>>;

pub(crate) struct Talk<I, O> {
    pub input: I,
    pub output: O,
    pub ended: bool,
}

impl<I: BufRead, O: Write> Talk<I, O> {
    fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.output, "{text}")
    }

    fn hear(&mut self, prompt: &str) -> io::Result<String> {
        if self.ended {
            return Ok(String::new());
        }
        write!(self.output, "{prompt} ")?;
        self.output.flush()?;
        let mut line = String::new();
        if self.input.read_line(&mut line)? == 0 {
            self.ended = true;
            writeln!(self.output)?;
        }
        Ok(line.trim().to_owned())
    }

    fn agree(&mut self, question: &str, usual: bool) -> io::Result<bool> {
        let first = |word: String| {
            word.chars()
                .next()
                .unwrap_or('?')
                .to_lowercase()
                .to_string()
        };
        let (yes, no) = (first(tr("Yes")), first(tr("No")));
        let shown = if usual {
            format!("[{}/{no}]", yes.to_uppercase())
        } else {
            format!("[{yes}/{}]", no.to_uppercase())
        };
        loop {
            let said = self.hear(&format!("{question} {shown}"))?.to_lowercase();
            if self.ended {
                return Ok(false);
            }
            match said.chars().next().map(|c| c.to_string()) {
                None => return Ok(usual),
                Some(c) if c == yes || c == "y" => return Ok(true),
                Some(c) if c == no || c == "n" => return Ok(false),
                Some(_) => {}
            }
        }
    }

    fn choose(&mut self, prompt: &str, choices: usize) -> io::Result<usize> {
        loop {
            let said = self.hear(prompt)?;
            if said.is_empty() {
                return Ok(0);
            }
            match said.parse::<usize>() {
                Ok(n) if n < choices => return Ok(n),
                _ => self.say(&trf(
                    "Type a number from 1 to {0}, or press Enter if you are not sure.",
                    &[&(choices - 1)],
                ))?,
            }
        }
    }

    fn list(&mut self, title: &str, lines: &[String]) -> io::Result<()> {
        self.say("")?;
        self.say(title)?;
        for line in lines {
            self.say(&format!("  - {line}"))?;
        }
        Ok(())
    }

    fn ask(&mut self, question: &Question, listed: bool) -> io::Result<Reply> {
        let mut text = question.text.clone();
        if !question.help.is_empty() {
            text.push_str(&format!(" ({})", question.help));
        }
        let choices = match &question.form {
            Form::Text => {
                self.say(&format!("  {text}"))?;
                return self.hear("  >").map(Reply::Text);
            }
            Form::Choice(choices) => choices,
        };
        if matches!(question.topic, Topic::Output(_)) {
            if !listed {
                self.choices(choices, ", ")?;
            }
            return self
                .choose(&format!("  {text}:"), choices.len())
                .map(Reply::Choice);
        }
        self.say(&format!("  {text}"))?;
        self.choices(choices, "\n  ")?;
        self.choose("  >", choices.len()).map(Reply::Choice)
    }

    fn choices(&mut self, choices: &[String], between: &str) -> io::Result<()> {
        let mut all: Vec<_> = choices
            .iter()
            .enumerate()
            .skip(1)
            .map(|(n, choice)| format!("{n} = {choice}"))
            .collect();
        // i18n: the Enter key
        all.push(format!("{} = {}", tr("Enter"), choices[0]));
        self.say(&format!("  {}", all.join(between)))
    }

    fn ask_all(&mut self, asked: &[Question]) -> io::Result<Answers> {
        let mut answers = Answers::default();
        answers.expect(asked);
        let (optional, needed): (Vec<_>, Vec<_>) = asked.iter().partition(|q| q.optional());
        let mut last: Option<&Question> = None;
        for line in about_outputs(asked) {
            self.say(&line)?;
        }
        for question in needed.into_iter().chain(optional) {
            if question.optional() && last.is_none_or(|last| !last.optional()) {
                self.say("")?;
                let more = tr(
                    "Answer some more questions about displays, lights, sensors and cables? \
                     Leave a line empty to skip it.",
                );
                if !self.agree(&more, true)? {
                    break;
                }
            }
            let output = matches!(question.topic, Topic::Output(_));
            let listed = last.is_some_and(|last| {
                last.device == question.device && output == matches!(last.topic, Topic::Output(_))
            });
            if !listed {
                self.say("")?;
                self.say(&if output {
                    // i18n: {0} is a device model
                    trf("What hangs on each output of the {0}?", &[&question.device])
                } else {
                    question.device.clone()
                })?;
            }
            let reply = self.ask(question, listed)?;
            answers.give(question, &reply);
            last = Some(question);
        }
        Ok(answers)
    }

    fn wait(
        &mut self,
        run: &mut Run,
        mut done: impl FnMut(&Run) -> bool,
    ) -> io::Result<Option<Finished>> {
        let mut shown = None;
        loop {
            if let Some(finished) = run.poll() {
                if shown.is_some() {
                    self.say("")?;
                }
                return Ok(Some(finished));
            }
            if done(run) {
                return Ok(None);
            }
            let percent = (run.fraction() * 100.) as u32;
            if run.found() == Some(0) || shown == Some(percent) {
                std::thread::sleep(TICK);
                continue;
            }
            shown = Some(percent);
            // i18n: {0} is a number from 0 to 100
            write!(self.output, "\r{}", trf("Reading: {0} %", &[&percent]))?;
            self.output.flush()?;
            std::thread::sleep(TICK);
        }
    }

    fn pack(
        &mut self,
        copies: &[Recording],
        mut answers: Answers,
        demo: bool,
    ) -> Done<Option<Package>> {
        let mut options = Publish {
            example: demo,
            ..Publish::today()
        };
        loop {
            let package = match public(copies, &answers, &options) {
                Ok(package) => package,
                Err(problem) if options.unexplained => {
                    self.say(&problem)?;
                    options.unexplained = false;
                    continue;
                }
                Err(problem) => {
                    self.say(&problem)?;
                    if !answers.typed()
                        || !self.agree(&tr("Leave out everything you typed?"), true)?
                    {
                        return Ok(None);
                    }
                    answers.forget_typed();
                    continue;
                }
            };
            self.list(&tr("Your copy holds:"), &holds(&package))?;
            self.list(&tr("Replaced or left out:"), &package.changes)?;
            self.say("")?;
            if options.unexplained || !folder::blanks(&package) {
                return Ok(Some(package));
            }
            let more = tr(
                "Also include bytes nobody can explain yet? They could hold something private \
                 that we cannot recognise.",
            );
            if !self.agree(&more, false)? {
                return Ok(Some(package));
            }
            options.unexplained = true;
        }
    }

    fn store(&mut self, package: &Package, copies: &[Recording], demo: bool) -> Done<()> {
        if !self.agree(&tr("Save the copy in a folder on this computer?"), true)? {
            self.say(&tr("The copy was not saved. Nothing was sent."))?;
            return Ok(());
        }
        loop {
            let here = std::env::current_dir().unwrap_or_default();
            // i18n: {0} is a folder; Enter is the key
            let said = self.hear(&trf("Folder (Enter for {0}):", &[&here.display()]))?;
            let parent = if said.is_empty() {
                here
            } else if let Some(rest) = said.strip_prefix("~/") {
                std::env::home_dir().unwrap_or_default().join(rest)
            } else {
                PathBuf::from(said)
            };
            match save(package, &parent) {
                Ok(folder) => {
                    self.say(&trf(
                        "Saved in {0}. Nothing was sent.",
                        &[&folder.display()],
                    ))?;
                    break;
                }
                Err(error) => {
                    self.say(&trf("Could not save the copy: {0}", &[&error]))?;
                    if self.ended {
                        return Ok(());
                    }
                }
            }
        }
        if !demo && let Ok(private) = keep(copies) {
            self.say(&trf(
                "The full recording with your serial numbers and names stays in {0}. Do not share it.",
                &[&private.display()],
            ))?;
        }
        Ok(())
    }

    fn access(&mut self) -> io::Result<()> {
        match access::check() {
            Access::Open => {}
            Access::Elsewhere(help) => self.say(&help)?,
            Access::Missing => {
                let question = tr(
                    "Linux does not let this program read your devices yet. Install Coldplate’s \
                     USB rule now? The system asks for the administrator password once.",
                );
                if self.agree(&question, true)?
                    && let Err(problem) = access::install(true)
                {
                    self.say(&problem)?;
                }
            }
        }
        Ok(())
    }

    pub fn run(
        &mut self,
        options: Options,
        mut report: Report,
        mut printed: impl Write,
    ) -> Done<()> {
        if !options.demo {
            #[cfg(target_os = "linux")]
            self.earlier()?;
            self.access()?;
        }
        let copy = self.agree(
            &trf(
                "Also make a copy of your devices? It takes {0} minutes and changes nothing.",
                &[&(copy::SECONDS / 60)],
            ),
            true,
        )?;
        let mut run = Run::start(Plan {
            demo: options.demo,
            seconds: options.seconds.unwrap_or(10),
            copy,
            retry: None,
        });
        self.say(&tr("Leave your settings as they are. Nothing is sent."))?;
        let mut finished = self.wait(&mut run, |run| copy && run.seen().is_some())?;
        let asked = run.seen().map(|seen| questions(&seen)).unwrap_or_default();
        if !asked.is_empty() {
            self.say("")?;
        }
        let answers = if copy {
            self.ask_all(&asked)?
        } else {
            Answers::default()
        };
        if finished.is_none() {
            finished = self.wait(&mut run, |_| false)?;
        }
        #[cfg_attr(
            not(target_os = "linux"),
            expect(unused_mut, reason = "only Linux runs tests")
        )]
        let mut finished = finished.ok_or("The reading stopped.")?;
        report.elapsed_ms = run.elapsed();
        #[cfg(not(target_os = "linux"))]
        if !finished.copies.is_empty() {
            self.say(&tr("Tests of how your devices react need Linux."))?;
        }
        #[cfg(target_os = "linux")]
        if !finished.copies.is_empty()
            && !self.tests(&mut finished.copies, &answers, options.demo)?
        {
            return Ok(());
        }
        report.devices = finished.devices;
        crate::print(&mut report, &mut printed)?;
        if finished.copies.is_empty() {
            return Ok(());
        }
        if let Some(package) = self.pack(&finished.copies, answers, options.demo)? {
            self.store(&package, &finished.copies, options.demo)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(said: &str, options: Options) -> (String, String) {
        let mut talk = Talk {
            input: said.as_bytes(),
            output: Vec::new(),
            ended: false,
        };
        let mut printed = Vec::new();
        let report = Report::new(options.demo);
        talk.run(options, report, &mut printed).unwrap();
        (
            String::from_utf8(talk.output).unwrap(),
            String::from_utf8(printed).unwrap(),
        )
    }

    #[test]
    fn declining_the_copy_prints_only_the_report() {
        let (said, printed) = talk("n\n", Options::new(true));
        assert!(printed.contains("EXAMPLE ONLY"));
        assert!(!said.contains("output"), "{said}");
    }

    fn demo_folder(name: &str, answers: &str) -> (String, serde_json::Value) {
        let parent = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        let said = format!("{answers}n\ny\n{}\n", parent.display());
        let (said, printed) = talk(&said, Options::new(true));
        assert!(printed.contains("EXAMPLE ONLY"));
        let folder = std::fs::read_dir(&parent)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let setup =
            std::fs::read_to_string(folder.join("setups/quadro-1034+octo-1021.json")).unwrap();
        std::fs::remove_dir_all(&parent).unwrap();
        (said, serde_json::from_str(&setup).unwrap())
    }

    #[test]
    fn a_demo_run_asks_shows_and_saves_a_made_up_copy() {
        let tests = if cfg!(target_os = "linux") {
            "\n\n"
        } else {
            ""
        };
        let alarms = if cfg!(target_os = "linux") { "2\n" } else { "" };
        let answers = format!("y\n1\n2\n3\n9\n4\n{}{alarms}n\n{tests}", "\n".repeat(8));
        let (said, setup) = demo_folder("talk", &answers);
        assert!(said.contains("Type a number from 1 to 4"), "{said}");
        let about = "If a pump shares an output with fans, choose Pump and fans.";
        assert_eq!(said.matches(about).count(), 1, "{said}");
        assert!(said.find(about) < said.find("Output 1"), "{said}");
        assert_eq!(
            setup["devices"][0]["outputs"],
            serde_json::json!(["fan", "pump", "shared", "empty"])
        );
        assert_eq!(setup["devices"][1]["outputs"][7], "unsure");
        assert!(!said.contains("The tests are done."), "{said}");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_demo_run_tests_only_what_was_agreed_and_the_pump_last() {
        let outputs = "1\n1\n1\n1\n1\n1\n1\n1\n1\n1\n1\n2\n";
        let (said, _) = demo_folder("tested", &format!("y\n{outputs}2\nn\n\ny\ny\ny\n"));
        let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("{text}\n{said}"));
        assert!(!said.contains("QUADRO · What each output drives"), "{said}");
        assert!(at("OCTO · What each output drives") < at("The tests are done."));
        assert!(at("The tests are done.") < at("OCTO · The pump stops for ten seconds"));
        assert_eq!(
            said.matches("Every setting is back as it was before.")
                .count(),
            2
        );
    }

    #[test]
    fn a_closed_input_saves_nothing() {
        let (said, printed) = talk("", Options::new(true));
        assert!(printed.contains("EXAMPLE ONLY"));
        assert!(!said.contains("Saved"), "{said}");
    }
}
