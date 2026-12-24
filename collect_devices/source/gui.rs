use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::JoinHandle;
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

use coldplate_i18n::{tr, trf};
use coldplate_proto::octo::FlowSensorType;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::access::{self, Access};
use crate::ask::{self, Answers, Form, Question, Reply, Said, about_outputs, questions};
use crate::collect::{Plan, Run};
use crate::copy::playable;
use crate::folder::{Publish, holds, nothing_new, private, public, typed};
use crate::mask::Words;
use crate::record::{Package, Recording};
use crate::{Device, ISSUE, Options, Report, backup, demo, platform};

mod same;
mod send;
#[cfg(target_os = "linux")]
mod tests;

slint::include_modules!();

enum News {
    Page(String),
    Done(Vec<Recording>, Result<(), String>),
}

struct Reading {
    stop: Arc<AtomicBool>,
    news: mpsc::Receiver<News>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

struct Session {
    report: Report,
    include: Vec<bool>,
    run: Option<(Run, Option<usize>)>,
    flow: Option<usize>,
    allowing: Option<mpsc::Receiver<Result<(), String>>>,
    asked: Vec<Question>,
    replies: Vec<Reply>,
    skipped: bool,
    copies: Vec<Recording>,
    package: Option<Package>,
    reading: Option<Reading>,
    found: Option<mpsc::Receiver<Vec<String>>>,
    existing: Option<Vec<String>>,
    same: same::Same,
    sharing: send::Sharing,
    #[cfg(target_os = "linux")]
    testing: tests::Testing,
}

fn place(index: usize) -> u8 {
    index as u8 + 1
}

fn lines(lines: &[String]) -> ModelRc<SharedString> {
    let lines: Vec<SharedString> = lines.iter().map(SharedString::from).collect();
    lines.as_slice().into()
}

const SENSORS: [&str; 5] = [
    "high_flow_2",
    "high_flow_lt",
    "high_flow",
    "digmesa_56",
    "digmesa_33",
];

fn detail(d: &Device) -> String {
    match d.result {
        "readings_and_settings" => tr("Readings and selected settings included."),
        "readings" => tr("Readings included."),
        "access_denied" if cfg!(target_os = "linux") => tr(
            "No access to readings. Open the collector again. Its first page helps you allow access.",
        ),
        "access_denied" => tr("Windows denied access. You can still include the basic details."),
        "settings_skipped" | "settings_unrecognised" | "settings_unavailable" => {
            tr("Readings included. We couldn’t check the settings.")
        }
        "inventory_only" | "requires_request" | "unknown_firmware" | "ambiguous"
        | "unexpected_layout" => {
            tr("We don’t recognise this layout. The basic details still help.")
        }
        _ => tr("We couldn’t finish reading this device. You can keep the partial report."),
    }
}

impl Session {
    fn new(report: Report) -> Self {
        Self {
            report,
            include: vec![],
            run: None,
            flow: None,
            allowing: None,
            asked: vec![],
            replies: vec![],
            skipped: false,
            copies: vec![],
            package: None,
            reading: None,
            found: None,
            existing: None,
            same: same::Same::default(),
            sharing: send::Sharing::default(),
            #[cfg(target_os = "linux")]
            testing: tests::Testing::default(),
        }
    }

    fn begin(&mut self, ui: &Collector, retry: Option<usize>) {
        let key = retry.map(|i| (self.report.devices[i].key.clone(), place(i)));
        let copy = if retry.is_some() {
            !self.copies.is_empty()
        } else {
            ui.get_copy()
        };
        if retry.is_none() {
            self.asked.clear();
            self.replies.clear();
            self.copies.clear();
            self.skipped = false;
            self.same = same::Same::default();
            ui.set_asks(ModelRc::default());
            ui.set_asking(false);
        }
        ui.set_copied(copy);
        self.sharing.read_again(ui);
        if copy && retry.is_none() {
            self.found = Some(crate::send::existing(ui.get_demo()));
        }
        self.report.event_ms = None;
        let seconds = if ui.get_longer() {
            120
        } else {
            ui.get_seconds() as u64
        };
        let plan = Plan {
            demo: ui.get_demo(),
            seconds,
            copy,
            retry: key,
        };
        self.run = Some((Run::start(plan), retry));
    }

    fn ask(&mut self, ui: &Collector, seen: &[Recording]) {
        self.asked = questions(seen);
        ui.set_about_outputs(lines(&about_outputs(&self.asked)));
        self.replies = self
            .asked
            .iter()
            .map(|question| match question.form {
                Form::Choice(_) => Reply::Choice(0),
                Form::Text => Reply::Text(String::new()),
            })
            .collect();
        let mut heading = String::new();
        let mut optional = false;
        let asks: Vec<Ask> = self
            .asked
            .iter()
            .map(|question| {
                let choices: Vec<SharedString> = match &question.form {
                    Form::Choice(choices) => choices.iter().map(SharedString::from).collect(),
                    Form::Text => Vec::new(),
                };
                let first_optional = question.optional() && !optional;
                optional = question.optional();
                let new = heading != question.device || first_optional;
                heading.clone_from(&question.device);
                Ask {
                    heading: if new {
                        heading.as_str().into()
                    } else {
                        "".into()
                    },
                    text: question.text.as_str().into(),
                    help: question.help.as_str().into(),
                    choices: choices.as_slice().into(),
                    chosen: 0,
                    typed: "".into(),
                    optional,
                    first_optional,
                }
            })
            .collect();
        ui.set_asking(!asks.is_empty());
        ui.set_asks(ModelRc::new(VecModel::from(asks)));
    }

    fn answers(&self) -> Answers {
        let mut answers = Answers::default();
        answers.expect(&self.asked);
        for (question, reply) in self.asked.iter().zip(&self.replies) {
            if !(self.skipped && question.optional()) {
                answers.give(question, reply);
            }
        }
        answers
    }

    fn answered(&mut self, ui: &Collector, skip: bool) {
        self.skipped = skip;
        let answers = self.answers();
        let typed = answers.devices.values().flat_map(ask::Device::typed);
        let problem = private(typed, &Words::of_this_computer());
        let stays = problem.is_some();
        ui.set_message(problem.unwrap_or_default().into());
        if stays {
            return;
        }
        ui.set_asking(false);
        if !ui.get_busy() {
            self.refresh(ui);
            self.after_questions(ui);
        }
    }

    fn pack(&mut self, ui: &Collector) -> bool {
        self.package = None;
        let state = ui.global::<SendState>();
        ui.set_holds(ModelRc::default());
        state.set_typed(ModelRc::default());
        ui.set_changes(ModelRc::default());
        ui.set_problem("".into());
        let left_out = self.include.iter().enumerate().filter(|(_, keep)| !**keep);
        let mut options = Publish {
            existing: self.existing.clone(),
            unexplained: ui.get_unexplained(),
            example: ui.get_demo(),
            leave_out: left_out.map(|(i, _)| place(i)).collect(),
            ..Publish::today()
        };
        let waits = self.ask_same(ui, &mut options);
        if waits {
            options.same_unit.clear();
        }
        let answers = self.answers();
        let keep = self.tested() && ui.get_step() < 3;
        let make = |options: &Publish| {
            let mut package = public(&self.copies, &answers, options)?;
            if let Some(page) = &self.report.wanted {
                package.body.push_str(&format!("\nPage wanted: {page}\n"));
            }
            Ok::<_, String>(package)
        };
        let mut safe = true;
        match make(&options) {
            Ok(package) if waits => {
                if keep {
                    safe = self.sharing.store(ui, &package, &self.copies);
                }
            }
            Ok(package) => {
                ui.set_holds(lines(&holds(&package)));
                state.set_typed(lines(&typed(&package)));
                ui.set_changes(lines(&package.changes));
                if package.files.is_empty() {
                    ui.set_problem(nothing_new().into());
                    let nothing = crate::send::Saved::unsaved(&package);
                    self.sharing.replace(&nothing);
                    state.set_stored(false);
                } else if keep {
                    safe = self.sharing.store(ui, &package, &self.copies);
                }
                ui.set_blanks(options.unexplained || package.blanks);
                self.package = Some(package);
            }
            Err(mut problem) => {
                state.set_stored(false);
                if keep {
                    options.unexplained = false;
                    let without = make(&options);
                    safe =
                        without.is_ok_and(|package| self.sharing.store(ui, &package, &self.copies));
                }
                if !ui.get_demo() {
                    problem.push('\n');
                    problem.push_str(&self.sharing.keep(ui, &self.copies));
                }
                ui.set_problem(problem.into());
            }
        }
        if waits {
            ui.set_message(send::ask_github().into());
        }
        safe
    }

    fn tested(&self) -> bool {
        self.copies.iter().any(|copy| !copy.reactions.is_empty())
    }

    fn said(&self, output: &mut Report, answers: &Answers) {
        let kept: Vec<usize> = (0..self.include.len())
            .filter(|&i| self.include[i])
            .collect();
        for (device, &i) in output.devices.iter_mut().zip(&kept) {
            let Some(answer) = answers.devices.get(&place(i)) else {
                continue;
            };
            if let Some(sensor) = answer.flow.and_then(|n| SENSORS.get(n)) {
                device.owner.insert("source", "owner_answer");
                device.owner.insert("sensor", sensor);
            }
            if let Some(n) = answer.coolant {
                let coolant = if n < 2 { "dp_ultra" } else { "water" };
                let fittings = ["over_7_mm", "up_to_7_mm"][n % 2];
                device.owner.insert("source", "owner_answer");
                device.owner.insert("coolant", coolant);
                device.owner.insert("fittings", fittings);
            }
        }
        output.owner_aquabus = answers.aquabus.iter().find_map(|(&(from, to), said)| {
            let id = |wanted: u8| {
                let n = kept.iter().position(|&i| place(i) == wanted)?;
                Some(output.devices.get(n)?.id)
            };
            (*said == Said::Yes).then_some(())?;
            Some([id(from)?, id(to)?])
        });
    }

    fn name(&self, index: usize) -> String {
        if let Some(copy) = self.copies.iter().find(|copy| copy.place == place(index)) {
            return ask::label(&self.copies, copy);
        }
        let model = self.report.devices[index].model;
        let same = self.report.devices.iter().filter(|d| d.model == model);
        let shown = if model == "Unknown model" {
            tr("Unknown model")
        } else {
            model.to_owned()
        };
        ask::numbered(&shown, same.count(), place(index))
    }

    fn label(&self, index: usize) -> String {
        let name = self.name(index);
        match self.report.devices[index].firmware {
            // i18n: {0} is a device, {1} a version number
            Some(version) => trf("{0}, firmware {1}", &[&name, &version]),
            None => name,
        }
    }

    fn pair(&self) -> Option<[usize; 2]> {
        if !self.copies.is_empty() {
            return None;
        }
        let unique = |pid| {
            let mut matches = self
                .report
                .devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.product_id == pid);
            let (i, _) = matches.next()?;
            (matches.next().is_none() && self.include[i]).then_some(i)
        };
        Some([unique(0xf00d)?, unique(0xf001)?])
    }

    fn copied(&self) -> bool {
        self.copies
            .iter()
            .any(|copy| self.include[usize::from(copy.place) - 1] && playable(copy))
    }

    fn refresh(&mut self, ui: &Collector) -> bool {
        if !ui.get_asking() {
            ui.set_copied(self.copied());
        }
        ui.set_pair(self.pair().is_some());
        if !ui.get_pair() {
            ui.set_connected(false);
        }
        let mut entries = Vec::new();
        let flow = self
            .report
            .devices
            .iter()
            .enumerate()
            .filter(|(i, d)| {
                self.copies.is_empty()
                    && self.include[*i]
                    && d.settings.contains_key("pulses_per_litre")
            })
            .min_by_key(|(_, d)| d.product_id != 0xf00d)
            .map(|(i, _)| i);
        for (index, d) in self.report.devices.iter().enumerate() {
            entries.push(Entry {
                name: self.label(index).into(),
                detail: detail(d).into(),
                include: self.include[index],
                retry: matches!(
                    d.result,
                    "access_denied"
                        | "timeout"
                        | "disconnected"
                        | "no_status"
                        | "settings_unavailable"
                ),
            });
        }
        if self.flow != flow {
            ui.set_sensor(0);
            ui.set_coolant(0);
            self.flow = flow;
        }
        ui.set_subject(flow.map_or_else(SharedString::new, |i| self.label(i).into()));
        ui.set_entries(entries.as_slice().into());
        let read = self.copies.iter().filter(|copy| copy.pages.is_some());
        ui.set_pages_read(self.names(read).into());
        ui.set_selected(self.include.contains(&true) || self.report.backup.is_some());
        ui.set_backup(self.report.backup.is_some());
        !self.tested() || !self.copied() || ui.get_asking() || self.pack(ui)
    }

    fn preview(&mut self, ui: &Collector, skip: bool) {
        if self.copied() {
            ui.set_message("".into());
            self.pack(ui);
            ui.set_step(2);
            ui.set_expanded(false);
            return;
        }
        let mut output = Report::new(self.report.example);
        output.elapsed_ms = self.report.elapsed_ms;
        output.event_ms = self.report.event_ms;
        output.wanted.clone_from(&self.report.wanted);
        output.backup.clone_from(&self.report.backup);
        let mut summary = Vec::new();
        if let Some(page) = &output.wanted {
            summary.push(trf("Page you ask for: {0}", &[page]));
        }
        for (i, d) in self.report.devices.iter().enumerate() {
            if !self.include[i] {
                continue;
            }
            let mut d = d.clone();
            d.identify(output.devices.len());
            if !skip
                && self.flow == Some(i)
                && let 1..=5 = ui.get_sensor()
            {
                let sensor = SENSORS[ui.get_sensor() as usize - 1];
                d.owner.insert("source", "windows_selection");
                d.owner.insert("sensor", sensor);
                let c = ui.get_coolant();
                if ui.get_sensor() <= 3 && (1..=4).contains(&c) {
                    d.owner
                        .insert("coolant", if c <= 2 { "dp_ultra" } else { "water" });
                    d.owner.insert(
                        "fittings",
                        if c % 2 == 1 {
                            "over_7_mm"
                        } else {
                            "up_to_7_mm"
                        },
                    );
                } else if ui.get_sensor() > 3 && (1..=2).contains(&c) {
                    d.owner
                        .insert("coolant", if c == 1 { "dp_ultra" } else { "water" });
                }
            }
            summary.push(format!("{}\n{}", self.label(i), detail(&d)));
            output.devices.push(d);
        }
        if !skip
            && ui.get_connected()
            && let Some(pair) = self.pair()
        {
            output.owner_aquabus = Some(pair.map(|i| {
                let index = self.include[..i].iter().filter(|&&keep| keep).count();
                output.devices[index].id
            }));
            summary.push(tr("QUADRO connected to aquaero by aquabus."));
        }
        if !self.copies.is_empty() {
            self.said(&mut output, &self.answers());
            if output.owner_aquabus.is_some() {
                summary.push(tr("Your answer about aquabus is included."));
            }
        }
        if output.backup.is_some() {
            summary.push(tr("Backup structure included."));
        }
        match output.render() {
            Ok(text) => {
                ui.set_report(text.into());
                ui.set_summary(summary.join("\n\n").into());
                ui.set_step(2);
                ui.set_expanded(false);
                ui.set_message("".into());
            }
            Err(_) => ui.set_message(
                tr("This report is too long for one comment. Select fewer devices.").into(),
            ),
        }
    }

    fn read_pages(&mut self, ui: &Collector) {
        self.sharing.read_again(ui);
        let demo = ui.get_demo();
        let Some(read) = platform::PAGES.map(|read| if demo { demo::pages } else { read }) else {
            return;
        };
        let kept = |copy: &&Recording| self.include[usize::from(copy.place) - 1];
        let mut copies: Vec<Recording> = self.copies.iter().filter(kept).cloned().collect();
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

    fn names<'a>(&self, copies: impl Iterator<Item = &'a Recording>) -> String {
        let names: Vec<_> = copies.map(|copy| ask::label(&self.copies, copy)).collect();
        names.join(", ")
    }

    fn pages(&mut self, ui: &Collector) {
        while let Some(news) = self.reading.as_ref().and_then(|r| r.news.try_recv().ok()) {
            let (copies, done) = match news {
                News::Page(text) => {
                    ui.set_activity(text.into());
                    continue;
                }
                News::Done(copies, done) => (copies, done),
            };
            let without = copies.iter().filter(|copy| copy.pages.is_none());
            let without = self.names(without);
            let message = match done {
                Ok(()) if without.is_empty() => String::new(),
                Ok(()) => trf("The Windows software shows no pages of {0}.", &[&without]),
                Err(problem) => problem,
            };
            for copy in copies {
                if let Some(old) = self.copies.iter_mut().find(|c| c.place == copy.place) {
                    *old = copy;
                }
            }
            self.reading = None;
            ui.set_reading_pages(false);
            ui.set_busy(false);
            ui.set_message(message.into());
            self.refresh(ui);
        }
    }

    fn after_questions(&mut self, ui: &Collector) {
        #[cfg(target_os = "linux")]
        if self.offer_tests(ui) {
            return;
        }
        ui.set_step(1);
    }

    fn poll(&mut self, ui: &Collector) {
        self.pages(ui);
        self.poll_same(ui);
        #[cfg(target_os = "linux")]
        self.poll_tests(ui);
        self.sharing.poll(ui);
        if let Some(outcome) = self.allowing.as_ref().and_then(|wait| wait.try_recv().ok()) {
            self.allowing = None;
            ui.set_allowing(false);
            match outcome {
                Ok(()) => {
                    ui.set_access_missing(false);
                    self.begin(ui, None);
                }
                Err(problem) => {
                    ui.set_busy(false);
                    ui.set_message(problem.into());
                }
            }
        }
        let Some((run, retry)) = &mut self.run else {
            return;
        };
        let (fraction, names) = run.progress();
        ui.set_activity(names.into());
        ui.set_progress(fraction);
        let finished = run.poll();
        if retry.is_none()
            && ui.get_copied()
            && self.asked.is_empty()
            && let Some(seen) = run.seen()
        {
            self.ask(ui, &seen);
        }
        let Some((run, retry)) = &mut self.run else {
            return;
        };
        let Some(finished) = finished else {
            return;
        };
        let mut devices = finished.devices;
        let elapsed = run.elapsed();
        let again = retry.is_some();
        if let Some(i) = *retry {
            if let Some(mut d) = devices.pop() {
                d.id = self.report.devices[i].id;
                self.report.devices[i] = d;
                self.report.elapsed_ms = self.report.elapsed_ms.max(elapsed);
                self.flow = None;
                ui.set_connected(false);
                self.report.event_ms = None;
                for copy in finished.copies {
                    if let Some(old) = self.copies.iter_mut().find(|c| c.place == copy.place) {
                        let reactions = std::mem::take(&mut old.reactions);
                        *old = Recording { reactions, ..copy };
                    }
                }
            } else {
                ui.set_message(
                    tr("We couldn’t find that device again. Your original results are still here.")
                        .into(),
                );
            }
        } else {
            self.report.devices = devices;
            self.report.elapsed_ms = elapsed;
            self.include = vec![true; self.report.devices.len()];
            self.copies = finished.copies;
        }
        self.run = None;
        ui.set_busy(false);
        if self.report.devices.is_empty() && self.report.backup.is_none() {
            ui.set_message(
                tr("We couldn’t see a device. Check the USB connection or tell us which controller it connects to.")
                    .into(),
            );
            return;
        }
        self.refresh(ui);
        if !again && !ui.get_asking() {
            self.after_questions(ui);
        }
    }
}

pub fn window(
    options: Options,
    snapshot: Option<PathBuf>,
    page: Option<String>,
    design: Option<String>,
) -> Result<(), slint::PlatformError> {
    crate::restore_instead();
    let ui = Collector::new()?;
    slint::set_xdg_app_id("io.github.sknowledge1.Coldplate")?;
    let _ = slint::select_bundled_translation(coldplate_i18n::language());
    if let Some(design) = design {
        ui.invoke_scheme(design == "dark");
    }
    ui.set_demo(options.demo);
    ui.set_link(ISSUE.into());
    ui.set_seconds(options.seconds.unwrap_or(10) as i32);
    ui.set_can_copy(platform::COPIES);
    ui.set_copy(platform::COPIES && options.wanted.is_none() && options.backup.is_none());
    ui.set_can_read_pages(platform::PAGES.is_some());
    if !options.demo {
        match access::check() {
            Access::Open => {}
            Access::Missing => ui.set_access_missing(true),
            Access::Elsewhere(help) => ui.set_access_help(help.into()),
        }
    }
    let mut sensors: Vec<SharedString> = vec![tr("I’m Not Sure").into()];
    sensors.extend(FlowSensorType::ALL.map(|s| SharedString::from(s.name())));
    ui.set_sensors(sensors.as_slice().into());
    let mut report = Report::new(options.demo);
    ui.set_wanted(options.wanted.as_deref().unwrap_or_default().into());
    report.wanted = options.wanted;
    if let Some(path) = options.backup {
        report.backup = backup::read(&path).ok();
        if report.backup.is_none() {
            ui.set_message(tr("Could not read this backup. You can continue without it.").into());
        }
        ui.set_backup(report.backup.is_some());
        ui.set_more(true);
    }
    let state = Rc::new(RefCell::new(Session::new(report)));
    #[cfg(target_os = "linux")]
    tests::wire(&ui, &state);
    send::wire(&ui, &state);
    same::wire(&ui, &state);
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let shared = state.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(80),
        move || {
            if let Some(ui) = weak.upgrade() {
                shared.borrow_mut().poll(&ui);
            }
        },
    );
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_begin(move |index| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut session = shared.borrow_mut();
        if session.run.is_some() || session.allowing.is_some() {
            return;
        }
        ui.set_message("".into());
        ui.set_activity("".into());
        ui.set_progress(0.);
        ui.set_busy(true);
        ui.set_marked(false);
        let retry = usize::try_from(index).ok();
        if ui.get_access_missing() {
            ui.set_access_missing(access::check() == Access::Missing);
        }
        if ui.get_access_missing() && index == -1 {
            ui.set_allowing(true);
            let (tell, wait) = mpsc::channel();
            session.allowing = Some(wait);
            std::thread::spawn(move || {
                let _ = tell.send(access::install(false));
            });
            return;
        }
        session.begin(&ui, retry);
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_mark(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        s.report.event_ms = s.run.as_ref().map(|(run, _)| run.elapsed());
        ui.set_marked(true);
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_cancel(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        if let Some(reading) = &s.reading {
            reading.stop.store(true, Ordering::Relaxed);
        } else if s.run.take().is_some() || s.allowing.take().is_some() {
            ui.set_busy(false);
            ui.set_allowing(false);
            ui.set_asking(false);
            ui.set_message(tr("Reading cancelled.").into());
        } else {
            let _ = ui.hide();
        }
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_pick_backup(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        ui.set_message("".into());
        let outline = if ui.get_backup() {
            None
        } else {
            let Some(path) = rfd::FileDialog::new().pick_file() else {
                return;
            };
            let data = backup::read(&path).ok();
            if data.is_none() {
                ui.set_message(
                    tr("Could not read this backup. You can continue without it.").into(),
                );
            }
            data
        };
        let mut s = shared.borrow_mut();
        s.report.backup = outline;
        s.refresh(&ui);
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_include(move |index, include| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        let index = index as usize;
        s.include[index] = include;
        let remove_backup = !include
            && s.report
                .backup
                .as_ref()
                .is_some_and(|b| b.product_id == s.report.devices[index].product_id);
        if remove_backup {
            s.report.backup = None;
        }
        s.report.event_ms = None;
        ui.set_report("".into());
        ui.set_summary("".into());
        ui.set_message(if remove_backup {
            tr("We also removed the backup for this model.").into()
        } else {
            "".into()
        });
        s.refresh(&ui);
    });
    let shared = state.clone();
    let weak = ui.as_weak();
    ui.on_answer(move |index, chosen, typed| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut s = shared.borrow_mut();
        let index = index as usize;
        let Some(reply) = s.replies.get_mut(index) else {
            return;
        };
        *reply = match reply {
            Reply::Choice(_) => Reply::Choice(chosen.max(0) as usize),
            Reply::Text(_) => Reply::Text(typed.as_str().into()),
        };
        let asks = ui.get_asks();
        if let Some(mut ask) = asks.row_data(index) {
            ask.chosen = chosen;
            ask.typed = typed;
            asks.set_row_data(index, ask);
        }
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_answered(move |skip| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        shared.borrow_mut().answered(&ui, skip);
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_repack(move || {
        if let Some(ui) = weak.upgrade() {
            shared.borrow_mut().pack(&ui);
        }
    });
    let weak = ui.as_weak();
    let shared = state.clone();
    ui.on_read_pages(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut session = shared.borrow_mut();
        if session.reading.is_some() || session.run.is_some() {
            return;
        }
        ui.set_message("".into());
        ui.set_activity("".into());
        ui.set_reading_pages(true);
        ui.set_busy(true);
        session.read_pages(&ui);
    });
    let weak = ui.as_weak();
    ui.on_preview(move |skip| {
        if let Some(ui) = weak.upgrade() {
            state.borrow_mut().preview(&ui, skip);
        }
    });
    let weak = ui.as_weak();
    ui.on_save(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("coldplate-report.txt")
            .save_file()
        else {
            return;
        };
        let saved = std::fs::write(path, ui.get_report().as_bytes()).is_ok();
        ui.set_message(
            if saved {
                tr("Report saved on this computer.")
            } else {
                tr("Could not save the report. Choose another folder.")
            }
            .into(),
        );
    });
    let weak = ui.as_weak();
    ui.on_share(move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if ui.get_demo() {
            return;
        }
        ui.set_message(
            if webbrowser::open(ISSUE).is_err() {
                tr("Report copied. Open the link above in your browser.")
            } else {
                tr("Report copied. Paste it into the comment box, then choose Comment.")
            }
            .into(),
        );
    });
    let weak = ui.as_weak();
    ui.on_describe(move || {
        if let Some(ui) = weak.upgrade()
            && !ui.get_demo()
            && webbrowser::open(ISSUE).is_err()
        {
            ui.set_message(ISSUE.into());
        }
    });
    if let Some(path) = snapshot {
        if !options.demo {
            return Err(slint::PlatformError::Other(tr(
                "Snapshots require demo mode.",
            )));
        }
        if matches!(
            page.as_deref(),
            Some("questions" | "tests" | "check" | "report")
        ) {
            ui.invoke_begin(-1);
        }
        let weak = ui.as_weak();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(350),
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if ui.get_busy() {
                    return;
                }
                if ui.get_asking() && page.as_deref() != Some("questions") {
                    ui.invoke_answered(false);
                    return;
                }
                if ui.get_step() < 0 && page.as_deref() != Some("tests") {
                    ui.global::<TestsState>().invoke_skip();
                    return;
                }
                if page.as_deref() == Some("report") {
                    match ui.get_step() {
                        1 => return ui.invoke_preview(false),
                        2 if ui.get_copied() => {
                            return ui.global::<SendState>().invoke_open();
                        }
                        _ => {}
                    }
                }
                let image = ui.window().take_snapshot().expect("a demo window");
                let mut encoder = png::Encoder::new(
                    std::io::BufWriter::new(std::fs::File::create(&path).expect("snapshot path")),
                    image.width(),
                    image.height(),
                );
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(image.as_bytes())
                    .unwrap();
                let _ = slint::quit_event_loop();
            },
        );
        return ui.run();
    }
    ui.run()
}
