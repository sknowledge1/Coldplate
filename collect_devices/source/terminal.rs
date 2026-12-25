use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use coldplate_i18n::{tr, trf};

use crate::access::{self, Access};
use crate::ask::{Answers, Form, Question, Reply, Topic, about_outputs, questions};
use crate::collect::{Finished, Plan, Run};
use crate::copy;
use crate::folder::{
    Publish, as_typed, holds, nothing_new, pages_wanted, private, public, typed, without_pages,
};
use crate::mask::Words;
use crate::record::{Package, Recording};
use crate::send::{self, Saved, Sending};
use crate::{Options, Report};

mod same;
#[cfg(target_os = "linux")]
mod testing;

const TICK: Duration = Duration::from_millis(50);

type Done<T> = Result<T, Box<dyn Error>>;

pub(crate) struct Talk<I, O> {
    input: I,
    output: O,
    ended: bool,
    saved: Option<Saved>,
    kept: Option<PathBuf>,
}

impl<I: BufRead, O: Write> Talk<I, O> {
    pub fn new(input: I, output: O) -> Self {
        Self {
            input,
            output,
            ended: false,
            saved: None,
            kept: None,
        }
    }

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
        if lines.is_empty() {
            return Ok(());
        }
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
                loop {
                    let said = self.hear("  >")?;
                    let typed = [said.as_str()].into_iter();
                    let Some(problem) = private(typed, &Words::of_this_computer()) else {
                        return Ok(Reply::Text(said));
                    };
                    self.say(&problem)?;
                }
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
                self.say(&tr(
                    "If you send the copy, your answers become public as you type them.",
                ))?;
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
                    trf(
                        "What is connected to each output of the {0}?",
                        &[&question.device],
                    )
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
        answers: &Answers,
        mut options: Publish,
    ) -> Done<Option<Package>> {
        self.same(copies, &mut options)?;
        loop {
            let package = match public(copies, answers, &options) {
                Ok(package) => package,
                Err(problem) if options.unexplained => {
                    self.say(&problem)?;
                    options.unexplained = false;
                    continue;
                }
                Err(problem) => {
                    let kept = (!options.example).then(|| send::keep(&mut self.kept, copies));
                    self.say(&problem)?;
                    if let Some(kept) = kept {
                        self.say(&kept)?;
                    }
                    return Ok(None);
                }
            };
            self.contents(&package)?;
            self.list(&tr("Replaced or left out:"), &package.changes)?;
            self.say("")?;
            if options.unexplained || !package.blanks {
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

    fn contents(&mut self, package: &Package) -> io::Result<()> {
        self.list(&tr("Your copy holds:"), &holds(package))?;
        self.list(&as_typed(), &typed(package))
    }

    fn share(&mut self, mut saved: Saved, demo: bool) -> io::Result<()> {
        self.say("")?;
        self.say(&send::rights())?;
        let ways = [
            tr("Save only"),
            tr("Sign in with GitHub and send the files"),
            tr("Upload the files in your browser without the sign-in"),
        ];
        let open = |address: &str| !demo && send::open(address);
        loop {
            self.say("")?;
            self.choices(&ways, "\n  ")?;
            let way = self.choose("  >", ways.len())?;
            if self.ended {
                return Ok(());
            }
            let (input, output) = (&mut self.input, &mut self.output);
            let sent = match way {
                1 => {
                    let sending = Sending::start(&saved.package, Some(&saved.folder), demo);
                    send::terminal(&sending, input, output, &open)?
                }
                2 => send::by_hand_in_terminal(&mut saved, demo, input, output, &open)?,
                _ => {
                    send::save_as(&saved.package, input, output)?;
                    return self.say(&tr("Nothing was sent."));
                }
            };
            if sent.is_some() {
                return Ok(());
            }
        }
    }

    fn save(&mut self, package: &Package) -> io::Result<Saved> {
        let new = send::save(package)?;
        if let Some(old) = self.saved.replace(new.clone()) {
            old.give_way_to(&new);
        }
        Ok(new)
    }

    fn store(&mut self, package: &Package, copies: &[Recording], demo: bool) -> io::Result<()> {
        let unsaved = Saved::unsaved(package);
        if package.files.is_empty() {
            self.say(&nothing_new())?;
            if let Some(old) = self.saved.take() {
                if let Some(stays) = old.tests_stay() {
                    return self.say(&stays);
                }
                old.give_way_to(&unsaved);
            }
            return Ok(());
        }
        if demo {
            return self.share(unsaved, demo);
        }
        let saved = match self.save(package) {
            Ok(saved) => {
                self.say(&trf(
                    "Saved in {0}. Nothing was sent.",
                    &[&saved.folder.display()],
                ))?;
                self.say(&tr(
                    "You can send it now, or later when you start the collector again.",
                ))?;
                saved
            }
            Err(error) => {
                self.say(&send::not_saved(&error))?;
                unsaved
            }
        };
        let kept = send::keep(&mut self.kept, copies);
        self.say(&kept)?;
        self.share(saved, demo)
    }

    fn waiting(&mut self) -> io::Result<bool> {
        let mut saved = send::waiting();
        if saved.is_empty() {
            return Ok(false);
        }
        self.say(&tr("You have not sent these copies yet:"))?;
        let mut choices = vec![tr("Go on without sending")];
        choices.extend(saved.iter().map(Saved::label));
        self.choices(&choices, "\n  ")?;
        let chosen = self.choose("  >", choices.len())?;
        if chosen > 0 {
            let saved = saved.swap_remove(chosen - 1);
            self.contents(&saved.package)?;
            self.share(saved, false)?;
        }
        Ok(chosen > 0)
    }

    fn access(&mut self) -> io::Result<()> {
        match access::check() {
            Access::Open => {}
            Access::Elsewhere(help) => self.say(&help)?,
            Access::Missing => {
                let question = tr(
                    "Linux does not let this program read your devices yet. Install Coldplate’s \
                     udev rule now? The system asks for the administrator password once.",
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
            if self.waiting()? {
                return Ok(());
            }
            self.access()?;
        }
        if report.backup.is_none() {
            self.say(&tr(
                "For a copy, the collector asks GitHub which recordings exist already and sends nothing about your devices.",
            ))?;
        }
        let copy = report.backup.is_none()
            && self.agree(
                &trf(
                    "Make a copy of your devices? Reading them takes {0} minutes and changes nothing.",
                    &[&(copy::SECONDS / 60)],
                ),
                true,
            )?;
        let existing = copy.then(|| send::existing(options.demo));
        let mut run = Run::start(Plan {
            demo: options.demo,
            seconds: options.seconds.unwrap_or(10),
            copy,
            retry: None,
        });
        self.say(&tr(
            "Leave your settings as they are. Nothing is sent without your yes.",
        ))?;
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
        let publish = Publish {
            example: options.demo,
            existing: existing.and_then(|found| found.try_recv().ok()),
            ..Publish::today()
        };
        #[cfg(not(target_os = "linux"))]
        if !finished.copies.is_empty() {
            self.say(&tr("Tests of how your devices react need Linux."))?;
        }
        #[cfg(target_os = "linux")]
        if !finished.copies.is_empty() && !self.tests(&mut finished.copies, &answers, &publish)? {
            return Ok(());
        }
        report.devices = finished.devices;
        if let Some(wanted) = pages_wanted(&without_pages(&finished.copies, &publish)) {
            self.say("")?;
            self.say(&wanted)?;
        }
        if finished.copies.iter().any(copy::playable)
            && let Some(package) = self.pack(&finished.copies, &answers, publish)?
        {
            return Ok(self.store(&package, &finished.copies, options.demo)?);
        }
        crate::print(&mut report, &mut printed)
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::demo;
    #[cfg(target_os = "linux")]
    use crate::send::tests::save_in;
    use crate::send::tests::{
        server::{Pretend, opened},
        tested,
    };

    const ALARMS: &str = if cfg!(target_os = "linux") { "2\n" } else { "" };
    const NO_TESTS: &str = if cfg!(target_os = "linux") {
        "\n\n"
    } else {
        ""
    };

    fn talk(said: &str, options: Options) -> (String, String) {
        let mut talk = Talk::new(said.as_bytes(), Vec::new());
        let mut printed = Vec::new();
        let report = Report::new(options.demo);
        talk.run(options, report, &mut printed).unwrap();
        (
            String::from_utf8(talk.output).unwrap(),
            String::from_utf8(printed).unwrap(),
        )
    }

    fn picked(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()))
    }

    fn copy_in(parent: &Path) -> PathBuf {
        let mut found = std::fs::read_dir(parent).unwrap();
        found.next().unwrap().unwrap().path()
    }

    #[test]
    fn declining_the_copy_prints_only_the_report() {
        let (said, printed) = talk("n\n", Options::new(true));
        assert!(printed.contains("example only"));
        assert!(!said.contains("output"), "{said}");
    }

    fn demo_folder(name: &str, answers: &str) -> (String, serde_json::Value) {
        let parent = picked(name);
        let said = format!("{answers}\nn\n\n{}\n", parent.display());
        let (said, printed) = talk(&said, Options::new(true));
        assert!(printed.is_empty(), "{printed}");
        assert!(said.trim_end().ends_with("Nothing was sent."), "{said}");
        let setup = copy_in(&parent).join("setups/quadro-1034+octo-1021-2.json");
        let setup = std::fs::read_to_string(setup).unwrap();
        std::fs::remove_dir_all(&parent).unwrap();
        (said, serde_json::from_str(&setup).unwrap())
    }

    #[test]
    fn a_demo_run_asks_shows_and_saves_a_made_up_copy() {
        let answers = format!("y\n1\n2\n3\n9\n4\n{}{ALARMS}n\n{NO_TESTS}", "\n".repeat(8));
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
        let (wanted, copy) = ("yet of: QUADRO, OCTO.", "Your copy holds:");
        assert!(said.contains(wanted), "{said}");
        assert!(said.find(wanted) < said.find(copy), "{said}");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_demo_run_tests_only_what_was_agreed_and_the_pump_last() {
        let outputs = "1\n1\n1\n1\n1\n1\n1\n1\n1\n1\n1\n2\n";
        let (said, _) = demo_folder("tested", &format!("y\n{outputs}2\nn\n\ny\ny\ny\n"));
        let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("{text}\n{said}"));
        assert!(!said.contains("QUADRO: What each output drives"), "{said}");
        assert!(at("OCTO: What each output drives") < at("The tests are done."));
        assert!(at("The tests are done.") < at("OCTO: The pump stops for ten seconds"));
        assert_eq!(
            said.matches("Every setting is back as it was before.")
                .count(),
            2
        );
    }

    #[test]
    fn a_demo_run_can_be_sent_both_ways() {
        let start = format!("y\n{}{ALARMS}n\n{NO_TESTS}\nn\n", "\n".repeat(12));
        let (said, _) = talk(&format!("{start}1\nyes\n"), Options::new(true));
        assert!(said.contains("DEMO-1234"), "{said}");
        assert!(said.contains("Your pull request: https://example.com/pull/1"));

        let parent = picked("by-hand");
        let answers = format!("{start}2\n\n\nme\n{}\n\n\n", parent.display());
        let (said, _) = talk(&answers, Options::new(true));
        assert!(said.contains("Your pull request: https://example.com/pull/1"));
        assert!(copy_in(&parent).join("fixtures/octo-1021-2").is_dir());
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn typed_answers_are_public_and_shown_before_the_yes() {
        let text = "all blue in Kim’s flat";
        let answers = format!("y\n{text}\n{}{NO_TESTS}\nn\n1\nyes\n", "\n".repeat(11));
        let start = format!("y\n{}{ALARMS}", "\n".repeat(12));
        let (said, _) = talk(&format!("{start}{answers}"), Options::new(true));
        let at = |text: &str| said.find(text).unwrap_or_else(|| panic!("{text}\n{said}"));
        let told = at("If you send the copy, your answers become public as you type them.");
        assert!(told < at("Which colours do its lights show"), "{said}");
        let heading = "Your answers become public as you typed them:";
        let shown = format!("QUADRO: {text}");
        let check = said.find(&format!("{heading}\n  - {shown}\n")).unwrap();
        assert!(at("Your answers to the questions") < check);
        let last = said.rfind(&format!("{heading}\n  {shown}\n")).unwrap();
        assert!(check < last && last < at("Send them now?"), "{said}");
    }

    #[test]
    fn a_copy_from_the_terminal_becomes_a_pull_request() {
        let github = Pretend::new();
        github.world().paths.push("fixtures/octo-1021");
        let mut talk = Talk::new("n\n1\nno\n1\nyes\n".as_bytes(), Vec::new());
        let options = Publish {
            existing: send::existing(false).recv().ok(),
            ..Publish::today()
        };
        let copies = demo::recordings();
        let package = talk
            .pack(&copies, &Answers::default(), options)
            .unwrap()
            .unwrap();
        talk.share(Saved::unsaved(&package), false).unwrap();
        assert_eq!(opened(), ["https://github.com/login/device"; 2]);
        let said = String::from_utf8(talk.output).unwrap();
        assert!(said.contains("public copy of the project"), "{said}");
        assert!(said.contains("Nothing was sent."), "{said}");
        assert!(said.contains("Your pull request: https://github.com/sknowledge1"));
        let world = github.world();
        assert_eq!(world.pulls.len(), 1);
        let sent = world.trees.values().next().unwrap();
        assert_eq!(sent, &package.files);
        assert!(
            sent.iter()
                .any(|(path, _)| path == "fixtures/octo-1021-2/device.json")
        );
    }

    #[test]
    fn a_device_sent_before_adds_only_what_is_new() {
        let github = Pretend::new();
        github.world().paths.extend([
            "fixtures/octo-1021",
            "fixtures/octo-1021/device.json",
            "fixtures/octo-1021/feature-03.bin",
            "setups/quadro-1034+octo-1021.json",
        ]);
        github.world().files = demo::published().files;
        let options = Publish {
            existing: send::existing(false).recv().ok(),
            ..Publish::today()
        };
        let mut copies = tested();
        let run = |copies: &[Recording], said: &str| {
            let mut talk = Talk::new(said.as_bytes(), Vec::new());
            let package = talk.pack(copies, &Answers::default(), options.clone());
            let package = package.unwrap().unwrap();
            if package.files.is_empty() {
                talk.store(&package, copies, false).unwrap();
            }
            (package, String::from_utf8(talk.output).unwrap())
        };
        let (package, said) = run(&copies, "2\nn\n");
        assert!(said.contains("1 = No\n  2 = octo-1021\n  Enter = Not sure"));
        let octo = package.files.iter().map(|(path, _)| path.as_str());
        let octo: Vec<_> = octo
            .filter(|path| !path.contains("/quadro-1034/"))
            .collect();
        assert_eq!(
            octo,
            [
                "fixtures/octo-1021/reactions.jsonl",
                "setups/quadro-1034+octo-1021-2.json"
            ]
        );
        assert!(said.contains("OCTO: test results"), "{said}");
        assert_eq!(
            package.title,
            "Devices: recordings of QUADRO 1034, additions to OCTO 1021"
        );

        let (package, _) = run(&copies[1..], "2\nn\n");
        let title = "Devices: additions to the recording of OCTO 1021";
        assert_eq!(package.title, title);
        assert!(Saved::unsaved(&package).label().starts_with("OCTO 1021, "));

        copies[1].reactions.clear();
        let (package, _) = run(&copies, "2\nn\n");
        assert_eq!(package.title, "Devices: recordings of QUADRO 1034");
        assert_eq!(package.branch, "devices/quadro-1034");
        assert!(!package.body.contains("- `fixtures/octo"));
        let (_, setup) = package.files.last().unwrap();
        assert!(String::from_utf8_lossy(setup).contains("\"folder\": \"octo-1021\""));

        let (package, said) = run(&copies[1..], "2\n");
        assert!(package.files.is_empty());
        let has = "OCTO: nothing to add. The folder already has a recording of this device.";
        assert!(said.contains(has), "{said}");
        assert!(said.ends_with("There is nothing new to send.\n"), "{said}");

        let (package, _) = run(&copies[1..], "1\nn\n");
        assert!(package.title.ends_with("OCTO 1021") && package.files.len() > 9);
        let paths = |start| package.files.iter().filter(move |f| f.0.starts_with(start));
        assert_eq!(paths("fixtures/octo-1021/").count(), 0);

        copies[0] = copies[1].clone();
        copies[0].place = 1;
        let (_, said) = run(&copies, "2\nn\n");
        assert_eq!(said.matches("Is one of them from this device?").count(), 1);
    }

    #[cfg(target_os = "linux")]
    fn round(output: impl Write, copies: &mut [Recording], existing: &[&str]) -> io::Result<bool> {
        let (mut tests, running) = crate::testing::tests::started(copies);
        let running = std::cell::RefCell::new(Some(running));
        let start = |_: &crate::testing::Tests, _| running.take().unwrap();
        let options = Publish::checked(existing);
        Talk::new("".as_bytes(), output).round(
            &mut tests,
            copies,
            &Answers::default(),
            &options,
            start,
        )
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_tested_run_is_saved_before_the_next_question() {
        let parent = save_in("tested-run");
        let mut copies = demo::recordings();
        let mut output = Vec::new();
        assert!(
            round(
                &mut output,
                &mut copies,
                &["fixtures/octo-1021/device.json"]
            )
            .unwrap()
        );
        assert!(String::from_utf8_lossy(&output).contains("This copy is saved."));
        let saved = || {
            let mut waiting = send::waiting();
            assert_eq!(waiting.len(), 1);
            waiting.remove(0)
        };
        let early = saved();
        let path = "fixtures/octo-1021-2/reactions.jsonl";
        assert!(early.package.files.iter().any(|file| file.0 == path));

        let mut talk = Talk::new("".as_bytes(), Vec::new());
        talk.saved = Some(early);
        let options = Publish::checked(&[]);
        let last = public(&copies, &Answers::default(), &options).unwrap();
        talk.save(&last).unwrap();
        assert_eq!(saved().package.files, last.files);

        talk.input = "2\n".as_bytes();
        talk.output.clear();
        let there = ["octo-1021/device.json", "octo-1021/reactions.jsonl"];
        let there = there.map(|file| format!("fixtures/{file}"));
        let options = Publish::checked(&there.each_ref().map(String::as_str));
        let _github = Pretend::new();
        let nothing = talk.pack(&copies[1..], &Answers::default(), options);
        let nothing = nothing.unwrap().unwrap();
        assert!(nothing.files.is_empty());
        talk.store(&nothing, &copies, false).unwrap();
        let said = String::from_utf8(talk.output).unwrap();
        let has = "OCTO: nothing to add. The folder already has test results.";
        assert!(said.contains(has), "{said}");
        assert_eq!(saved().package.files, last.files);
        let folder = saved().folder;
        let stays = "The copy with your test results stays in";
        assert!(said.ends_with(&format!("{stays} {}.\n", folder.display())));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[cfg(target_os = "linux")]
    struct Closing(usize);

    #[cfg(target_os = "linux")]
    impl Write for Closing {
        fn write(&mut self, text: &[u8]) -> io::Result<usize> {
            self.0 = self.0.checked_sub(1).ok_or(io::ErrorKind::BrokenPipe)?;
            Ok(text.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_terminal_closed_during_the_tests_loses_no_result() {
        let parent = save_in("closed-terminal");
        let mut copies = demo::recordings();
        assert!(round(Closing(3), &mut copies, &[]).is_err());
        assert!(!copies[1].reactions.is_empty());
        let saved = send::waiting().remove(0).package;
        let path = "fixtures/octo-1021/reactions.jsonl";
        assert!(saved.files.iter().any(|file| file.0 == path));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_refused_copy_leaves_the_full_recording_and_says_where() {
        let parent = save_in("refused");
        let mut copies = demo::recordings();
        copies[1].software = "of kim@example.com".into();
        let told = |said: Vec<u8>| {
            let said = String::from_utf8(said).unwrap();
            let refused = "OCTO: device.json still holds “kim@example.com”, so no copy was made.";
            assert!(said.contains(refused), "{said}");
            let start = "The full recording with your serial numbers and names stays in ";
            let (_, folder) = said.split_once(start).unwrap_or_else(|| panic!("{said}"));
            let folder = folder.split_once(". Do not share it.").unwrap().0;
            let read = std::fs::read(format!("{folder}/2-f011/feature-03.bin")).unwrap();
            assert_eq!(read, copies[1].files["feature-03.bin"]);
            PathBuf::from(folder)
        };
        let mut talk = Talk::new("".as_bytes(), Vec::new());
        for _ in 0..2 {
            let package = talk.pack(&copies, &Answers::default(), Publish::today());
            assert!(package.unwrap().is_none());
        }
        let folder = told(talk.output);
        assert_eq!(
            std::fs::read_dir(folder.parent().unwrap()).unwrap().count(),
            1
        );

        let mut output = Vec::new();
        let mut run = copies.clone();
        assert!(round(&mut output, &mut run, &[]).unwrap());
        assert!(told(output).join("2-f011/reactions.jsonl").is_file());
        assert!(send::waiting().is_empty());
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_private_word_is_told_at_its_question() {
        let answers = "\n".repeat(12);
        let typed = "mail kim@example.com\nall blue\n";
        let said = format!("y\n{answers}{ALARMS}y\n{typed}{}", "\n".repeat(11));
        let (said, _) = talk(&said, Options::new(true));
        let problem = "One of your answers holds “kim@example.com”. Take it out, then try again.";
        assert_eq!(said.matches(problem).count(), 1, "{said}");
        let next = said.find("Which sensors are connected").unwrap();
        assert!(said.find(problem).unwrap() < next, "{said}");
        assert!(said.contains("  - QUADRO: all blue\n"), "{said}");
    }

    #[test]
    fn a_closed_input_saves_nothing() {
        let (said, printed) = talk("", Options::new(true));
        assert!(printed.contains("example only"));
        assert!(!said.contains("Saved"), "{said}");
    }
}
