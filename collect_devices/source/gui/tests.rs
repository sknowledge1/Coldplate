use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use coldplate_i18n::tr;
use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};

use super::{
    Collector, EarlierRun, Session, TestDevice, TestLines, TestPump, TestsState, TestsView, lines,
};
use crate::record::Recording;
use crate::signals::Signals;
use crate::testing::{self, Earlier, News, Running, Tests};
use crate::trial::exec::Progress;

#[derive(Default)]
pub(super) struct Testing {
    tests: Tests,
    running: Option<Running>,
    now: Option<(Progress, Instant)>,
    closing: bool,
    earlier: Vec<Earlier>,
    settling: Option<(usize, mpsc::Receiver<Earlier>)>,
}

fn told(all: Vec<(String, Vec<String>)>) -> ModelRc<TestLines> {
    let all = all.into_iter().map(|(heading, text)| TestLines {
        heading: heading.into(),
        lines: lines(&text),
    });
    ModelRc::new(VecModel::from_iter(all))
}

fn run(one: &Earlier) -> EarlierRun {
    let settled = !one.settled.is_empty();
    EarlierRun {
        text: if settled {
            one.settled.clone()
        } else {
            one.text()
        }
        .into(),
        newer: lines(&one.newer),
        problem: one.problem.clone().into(),
        settled,
    }
}

fn view(ui: &Collector, view: TestsView) {
    ui.global::<TestsState>().set_view(view);
    ui.set_step(-1);
}

impl Testing {
    fn busy(&self) -> bool {
        self.running.is_some() || self.settling.is_some()
    }

    fn list_earlier(&mut self, ui: &Collector) {
        self.earlier = testing::earlier();
        let runs = ModelRc::new(VecModel::from_iter(self.earlier.iter().map(run)));
        ui.global::<TestsState>().set_earlier(runs);
    }

    fn settle(&mut self, ui: &Collector, index: usize, back: bool) {
        let (Some(mut one), false) = (self.earlier.get(index).cloned(), self.busy()) else {
            return;
        };
        let (tell, done) = mpsc::channel();
        std::thread::spawn(move || {
            one.settle(back);
            let _ = tell.send(one);
        });
        self.settling = Some((index, done));
        ui.global::<TestsState>().set_settling(true);
    }

    fn settled(&mut self, ui: &Collector) {
        let Some((index, one)) = self
            .settling
            .as_ref()
            .and_then(|(index, done)| Some((*index, done.try_recv().ok()?)))
        else {
            return;
        };
        self.settling = None;
        let state = ui.global::<TestsState>();
        state.set_settling(false);
        state.get_earlier().set_row_data(index, run(&one));
        self.earlier[index] = one;
        if self.closing {
            let _ = ui.hide();
        }
    }

    fn agree(&mut self, ui: &Collector, index: usize, agreed: bool) {
        let state = ui.global::<TestsState>();
        let devices = state.get_devices();
        let (Some(offer), Some(mut row)) =
            (self.tests.offers.get_mut(index), devices.row_data(index))
        else {
            return;
        };
        offer.agreed = agreed;
        row.agreed = agreed;
        devices.set_row_data(index, row);
        state.set_time(self.tests.time().unwrap_or_default().into());
    }

    fn agree_pump(&mut self, ui: &Collector, index: usize, n: usize, agreed: bool) {
        let row = ui.global::<TestsState>().get_devices().row_data(index);
        let offer = self.tests.offers.get_mut(index);
        let (Some(pump), Some(pumps)) = (
            offer.and_then(|offer| offer.pumps.get_mut(n)),
            row.map(|row| row.pumps),
        ) else {
            return;
        };
        pump.agreed = agreed;
        if let Some(mut row) = pumps.row_data(n) {
            row.agreed = agreed;
            pumps.set_row_data(n, row);
        }
    }

    fn start(&mut self, ui: &Collector) {
        if self.busy() {
            return;
        }
        let state = ui.global::<TestsState>();
        let anyway = state.get_anyway();
        self.running = Some(if state.get_view() == TestsView::Pump {
            self.tests.start_pumps()
        } else {
            self.tests.start(anyway)
        });
        self.now = None;
        state.set_anyway(false);
        state.set_device("".into());
        state.set_test("".into());
        state.set_left("".into());
        ui.set_message("".into());
        view(ui, TestsView::Running);
    }

    fn follow(&mut self, ui: &Collector) -> Option<News> {
        let running = self.running.as_ref()?;
        let state = ui.global::<TestsState>();
        let mut end = None;
        while end.is_none() {
            match running.news() {
                Some(News::Now(progress)) => {
                    state.set_device(progress.device.as_str().into());
                    state.set_test(testing::title(progress.test).into());
                    if let Some(warning) = &progress.warning {
                        state.set_warning(warning.into());
                        ui.window().set_minimized(false);
                    }
                    let due = Instant::now() + Duration::from_secs(progress.left);
                    self.now = Some((progress, due));
                }
                Some(news) => end = Some(news),
                None => break,
            }
        }
        state.set_stopping(running.stopping());
        if let Some((_, due)) = &self.now {
            let left = due.saturating_duration_since(Instant::now());
            state.set_left(testing::time_left(left.as_secs()).into());
        }
        end
    }
}

fn tested(copy: &Recording) -> String {
    if copy.reactions.is_empty() {
        String::new()
    } else if copy.tests_complete {
        tr("This device was tested already. Only a complete new run replaces the results.")
    } else {
        tr(
            "This device was tested already, but the run ended early. A new run replaces the results.",
        )
    }
}

impl Session {
    pub(super) fn offer_tests(&mut self, ui: &Collector) -> bool {
        if self.copies.is_empty() {
            return false;
        }
        let state = ui.global::<TestsState>();
        let (tests, refused) = match Tests::offer(&self.copies, &self.answers(), ui.get_demo()) {
            Ok(tests) => (tests, String::new()),
            Err(why) => (Tests::default(), why),
        };
        let devices = tests.offers.iter().zip(&self.copies).map(|(offer, copy)| {
            let pumps = offer.pumps.iter().map(|pump| TestPump {
                text: pump.text.as_str().into(),
                agreed: false,
            });
            TestDevice {
                name: offer.name.as_str().into(),
                time: offer.time.as_str().into(),
                tested: tested(copy).into(),
                changes: lines(&offer.changes),
                left_out: lines(&offer.left_out),
                pumps: ModelRc::new(VecModel::from_iter(pumps)),
                agreed: false,
            }
        });
        state.set_devices(ModelRc::new(VecModel::from_iter(devices)));
        state.set_refused(refused.into());
        state.set_possible(tests.offers.iter().any(|offer| !offer.changes.is_empty()));
        state.set_time("".into());
        state.set_anyway(false);
        state.set_offered(true);
        self.testing.tests = tests;
        view(ui, TestsView::Offer);
        true
    }

    fn check(&mut self, ui: &Collector) {
        ui.set_message("".into());
        self.refresh(ui);
        ui.set_step(1);
    }

    pub(super) fn poll_tests(&mut self, ui: &Collector) {
        self.testing.settled(ui);
        let Some(end) = self.testing.follow(ui) else {
            return;
        };
        let state = ui.global::<TestsState>();
        let over = self.testing.running.take();
        let before = if self.testing.tests.pump_tests().is_empty() {
            TestsView::Offer
        } else {
            TestsView::Pump
        };
        let why = match end {
            News::Ended(ended) => match self.testing.tests.ended(&mut self.copies, ended) {
                Ok(()) => {
                    state.set_results(told(self.testing.tests.told()));
                    let pumps = self.testing.tests.pump_tests();
                    let back = self.testing.tests.back() && state.get_warning().is_empty();
                    self.sharing.read_again(ui);
                    ui.set_message("".into());
                    let safe = self.refresh(ui);
                    if !safe && !ui.get_problem().is_empty() {
                        ui.set_message(ui.get_problem());
                    }
                    self.testing.closing |= Signals::asked();
                    if self.testing.closing && back && safe {
                        let _ = ui.hide();
                    } else if pumps.is_empty() {
                        ui.set_step(1);
                    } else {
                        let pumps = pumps.into_iter().map(|(name, text)| (name, vec![text]));
                        state.set_pump_tests(told(pumps.collect()));
                        view(ui, TestsView::Pump);
                    }
                    self.testing.closing = false;
                    return;
                }
                Err(why) => why,
            },
            News::Sleeps(why) => {
                state.set_anyway(true);
                why
            }
            News::Failed(why) => why,
            News::Now(_) => return,
        };
        drop(over);
        if self.testing.closing || Signals::asked() {
            let _ = ui.hide();
        }
        view(ui, before);
        ui.set_message(why.into());
    }
}

pub(super) fn wire(ui: &Collector, session: &Rc<RefCell<Session>>) {
    let state = ui.global::<TestsState>();
    state.set_exist(true);
    state.set_about(lines(&testing::about()));
    state.set_about_pump(testing::about_pump().into());
    state.set_watch(testing::watch_pump().into());
    state.set_stop_text(testing::stopping().into());
    state.set_changed_since(testing::changed_since().into());
    if !ui.get_demo() {
        session.borrow_mut().testing.list_earlier(ui);
    }
    let on = |act: fn(&mut Session, &Collector)| {
        let (weak, shared) = (ui.as_weak(), session.clone());
        move || {
            if let Some(ui) = weak.upgrade() {
                act(&mut shared.borrow_mut(), &ui);
            }
        }
    };
    state.on_open(on(|s, ui| {
        s.offer_tests(ui);
    }));
    state.on_start(on(|s, ui| s.testing.start(ui)));
    state.on_skip(on(Session::check));
    state.on_stop(on(|s, _| {
        s.testing.running.iter().for_each(Running::stop);
    }));
    let (weak, shared) = (ui.as_weak(), session.clone());
    state.on_agree(move |index, agreed| {
        if let Some(ui) = weak.upgrade() {
            let testing = &mut shared.borrow_mut().testing;
            testing.agree(&ui, index as usize, agreed);
        }
    });
    let (weak, shared) = (ui.as_weak(), session.clone());
    state.on_agree_pump(move |index, n, agreed| {
        if let Some(ui) = weak.upgrade() {
            let testing = &mut shared.borrow_mut().testing;
            testing.agree_pump(&ui, index as usize, n as usize, agreed);
        }
    });
    let (weak, shared) = (ui.as_weak(), session.clone());
    state.on_settle(move |index, back| {
        if let Some(ui) = weak.upgrade() {
            let testing = &mut shared.borrow_mut().testing;
            testing.settle(&ui, index as usize, back);
        }
    });
    let (weak, shared) = (ui.as_weak(), session.clone());
    state.on_later(move |index| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let testing = &mut shared.borrow_mut().testing;
        let one = testing.earlier.remove(index as usize);
        std::thread::spawn(move || one.leave());
        let rows = ui.global::<TestsState>().get_earlier();
        if let Some(rows) = rows.as_any().downcast_ref::<VecModel<EarlierRun>>() {
            rows.remove(index as usize);
        }
    });
    let shared = session.clone();
    ui.window().on_close_requested(move || {
        let testing = &mut shared.borrow_mut().testing;
        if !testing.busy() {
            return CloseRequestResponse::HideWindow;
        }
        testing.closing = true;
        testing.running.iter().for_each(Running::stop);
        CloseRequestResponse::KeepWindowShown
    });
}

#[cfg(test)]
mod saved {
    use std::path::PathBuf;

    use super::super::SendState;
    use super::super::send::{open, tests::offscreen};
    use super::*;
    use crate::ask::{Form, Reply, questions};
    use crate::record::Package;
    use crate::send::{self, tests::save_in};
    use crate::testing::tests::started;
    use crate::{Report, demo};

    fn prepared(name: &str) -> (PathBuf, Collector, Session) {
        let parent = save_in(name);
        offscreen();
        let ui = Collector::new().unwrap();
        let mut session = Session::new(Report::new(true));
        session.copies = demo::recordings();
        session.include = vec![true; 2];
        session.existing = Some(vec![]);
        session.asked = questions(&session.copies);
        session.replies = session
            .asked
            .iter()
            .map(|question| match question.form {
                Form::Choice(_) => Reply::Choice(0),
                Form::Text => Reply::Text(String::new()),
            })
            .collect();
        (parent, ui, session)
    }

    fn test(ui: &Collector, session: &mut Session, end: impl FnMut() -> bool) {
        let (tests, running) = started(&session.copies);
        session.testing.tests = tests;
        session.testing.running = Some(running);
        view(ui, TestsView::Running);
        follow(ui, session, end);
    }

    fn follow(ui: &Collector, session: &mut Session, mut end: impl FnMut() -> bool) {
        for _ in 0..2000 {
            session.poll(ui);
            if end() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the tests do not end");
    }

    fn saved() -> Vec<Package> {
        let waiting = send::waiting().into_iter();
        waiting.map(|saved| saved.package).collect()
    }

    fn holds(copy: &[Package], start: &str) -> bool {
        assert_eq!(copy.len(), 1);
        let mut paths = copy[0].files.iter().map(|file| &file.0);
        paths.any(|path| path.starts_with(start))
    }

    #[test]
    fn a_tested_run_is_saved_before_the_window_can_close() {
        let (parent, ui, mut session) = prepared("tested-window");
        session.refresh(&ui);
        let state = ui.global::<SendState>();
        assert!(saved().is_empty() && !state.get_stored());
        test(&ui, &mut session, || ui.get_step() == 1);
        assert!(state.get_stored());
        assert!(holds(&saved(), "fixtures/octo-1021/reactions.jsonl"));
        assert!(holds(&saved(), "fixtures/quadro-1034/"));

        session.include[0] = false;
        session.refresh(&ui);
        assert!(!holds(&saved(), "fixtures/quadro-1034/"));
        session.include[0] = true;
        session.preview(&ui, false);
        let last = saved();
        assert!(holds(&last, "fixtures/quadro-1034/"));

        let light = session.asked.iter().position(|one| one.optional());
        session.replies[light.unwrap()] = Reply::Text("all blue".into());
        ui.set_step(3);
        session.pack(&ui);
        let taken = send::branch(session.package.as_ref().unwrap()).replace('/', "-");
        std::fs::write(parent.join(taken), "").unwrap();
        open(&ui, &mut session);
        assert!(ui.get_message().starts_with("Could not save the copy: "));
        assert_eq!(saved()[0].files, last[0].files);
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_second_run_that_is_stopped_leaves_the_saved_copy_as_it_is() {
        let (parent, ui, mut session) = prepared("stopped-window");
        test(&ui, &mut session, || ui.get_step() == 1);
        let whole = saved();
        assert!(holds(&whole, "fixtures/octo-1021/reactions.jsonl"));
        let state = ui.global::<TestsState>();
        test(&ui, &mut session, || {
            state.get_test() == testing::title("expiry")
        });
        session.testing.running.iter().for_each(Running::stop);
        follow(&ui, &mut session, || ui.get_step() == 1);
        assert!(saved()[0].files == whole[0].files);
        let told = state.get_results().row_data(1).unwrap();
        let kept = "The results of the earlier run are kept.";
        assert_eq!(told.lines.row_data(0).unwrap(), kept);
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_closed_window_keeps_the_results_whatever_github_is_doing() {
        let (parent, ui, mut session) = prepared("closed-window");
        let there = ["device.json", "feature-03.bin"];
        let there = there.map(|name| format!("fixtures/octo-1021/{name}"));
        session.existing = Some(there.into());
        let (_tell, files) = mpsc::channel();
        session.same.waits(2, "octo-1021", files);
        ui.show().unwrap();
        session.testing.closing = true;
        test(&ui, &mut session, || !ui.window().is_visible());
        assert!(holds(&saved(), "fixtures/octo-1021-2/reactions.jsonl"));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_number_nobody_could_check_yet_is_the_date() {
        let (parent, ui, mut session) = prepared("unchecked-window");
        session.existing = None;
        let (tell, found) = mpsc::channel();
        session.found = Some(found);
        test(&ui, &mut session, || ui.get_step() == 1);
        let day = crate::folder::by_date(&crate::folder::today());
        assert!(holds(&saved(), &format!("fixtures/octo-1021-{day}/")));
        assert!(!holds(&saved(), "fixtures/octo-1021/"));
        tell.send(vec!["fixtures/octo-1021/device.json".into()])
            .unwrap();
        session.poll(&ui);
        assert!(holds(&saved(), "fixtures/octo-1021-2/"));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_refused_copy_keeps_the_window_open_and_says_where_the_recording_is() {
        let (parent, ui, mut session) = prepared("refused-window");
        session.copies[1].software = "of kim@example.com".into();
        ui.show().unwrap();
        session.testing.closing = true;
        test(&ui, &mut session, || ui.get_step() == 1);
        assert!(ui.window().is_visible() && !session.testing.closing);
        let state = ui.global::<SendState>();
        let told = |text: &str| {
            let (problem, kept) = text.split_once('\n').unwrap();
            assert!(problem.ends_with(
                "so no copy was made. Leave out this device or the bytes nobody can explain."
            ));
            assert_eq!(state.get_kept(), kept);
            let start = "The full recording with your serial numbers and names stays in ";
            let (folder, _) = kept.strip_prefix(start).unwrap().split_once(". ").unwrap();
            assert!(
                PathBuf::from(folder)
                    .join("2-f011/reactions.jsonl")
                    .is_file()
            );
        };
        told(&ui.get_message());
        assert!(!state.get_stored() && state.get_on_this_computer());
        session.preview(&ui, false);
        assert_eq!((ui.get_step(), ui.get_message().as_str()), (2, ""));
        told(&ui.get_problem());
        session.include[1] = false;
        session.refresh(&ui);
        assert!(holds(&saved(), "fixtures/quadro-1034/"));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_copy_that_cannot_be_saved_keeps_the_window_open() {
        let (parent, ui, mut session) = prepared("unsaved-window");
        std::fs::write(&parent, "").unwrap();
        ui.show().unwrap();
        session.testing.closing = true;
        test(&ui, &mut session, || ui.get_step() == 1);
        assert!(ui.window().is_visible());
        let message = ui.get_message();
        let (copy, full) = message.split_once('\n').unwrap();
        assert!(copy.starts_with("Could not save the copy: "), "{copy}");
        assert!(full.starts_with("Could not save the full recording: "));
        assert!(!ui.global::<SendState>().get_on_this_computer());
        std::fs::remove_file(parent).unwrap();
    }

    #[test]
    fn a_private_word_is_told_on_the_page_of_the_questions() {
        let (_, ui, mut session) = prepared("private-word");
        ui.set_demo(true);
        let light = session.asked.iter().position(|one| one.optional());
        let say = |session: &mut Session, text: &str, skip| {
            session.replies[light.unwrap()] = Reply::Text(text.into());
            ui.set_step(0);
            ui.set_asking(true);
            session.answered(&ui, skip);
            (ui.get_asking(), ui.get_step(), ui.get_message().to_string())
        };
        let problem = "One of your answers holds “kim@example.com”. Take it out, then try again.";
        let private = "mail kim@example.com";
        assert_eq!(say(&mut session, private, false), (true, 0, problem.into()));
        assert_eq!(
            say(&mut session, "all blue", false),
            (false, -1, String::new())
        );
        assert_eq!(say(&mut session, private, true), (false, -1, String::new()));
    }
}

#[cfg(test)]
mod window {
    use std::cell::Cell;

    use slint::platform::{PointerEventButton, WindowEvent};
    use slint::{LogicalPosition, LogicalSize};

    use super::super::send::tests::offscreen;
    use super::super::{Ask, SameAsk, SameState};
    use super::*;
    use crate::ask::{Reply, Topic, questions};
    use crate::record::{Answer, Step, Write};
    use crate::{Report, demo};

    fn collector() -> Collector {
        offscreen();
        let ui = Collector::new().unwrap();
        ui.set_demo(true);
        ui
    }

    #[test]
    fn the_yes_to_a_pump_test_stays_in_the_list_the_page_shows() {
        let ui = collector();
        let mut session = Session::new(Report::new(true));
        session.copies = demo::recordings();
        session.asked = questions(&session.copies);
        let replies = session.asked.iter().map(|question| match question.topic {
            Topic::Output(7) => Reply::Choice(2),
            _ => Reply::Choice(1),
        });
        session.replies = replies.collect();
        session.offer_tests(&ui);
        let session = Rc::new(RefCell::new(session));
        wire(&ui, &session);
        let state = ui.global::<TestsState>();
        let shown = || state.get_devices().row_data(1).unwrap();
        state.invoke_agree(1, true);
        for agreed in [true, false, true] {
            state.invoke_agree_pump(1, 0, agreed);
            assert_eq!(shown().pumps.row_data(0).unwrap().agreed, agreed);
            let offers = &session.borrow().testing.tests.offers;
            assert_eq!(offers[1].pumps[0].agreed, agreed);
        }
        assert!(shown().agreed);
    }

    #[test]
    fn trying_again_keeps_the_pages_that_were_read() {
        let ui = collector();
        let mut session = Session::new(Report::new(true));
        session.copies = demo::recordings();
        session.include = vec![true; session.copies.len()];
        let page = |name: &str| Some(vec![serde_json::json!({ "page": name })]);
        let end = |session: &mut Session, copies, done| {
            let (tell, news) = mpsc::channel();
            tell.send(super::super::pages::News::Done(copies, done))
                .unwrap();
            session.reading = Some(super::super::pages::Reading {
                stop: std::sync::Arc::default(),
                news,
                thread: None,
            });
            session.pages(&ui);
        };
        let has = |copies: &[Recording]| copies.iter().map(|c| c.pages.clone()).collect::<Vec<_>>();

        let mut copies = session.to_read();
        copies[0].pages = page("first");
        end(&mut session, copies, Err("OCTO does not answer.".into()));
        assert_eq!(has(&session.copies), [page("first"), None]);
        assert_eq!(ui.get_pages_read(), "QUADRO");
        assert!(ui.get_pages_left());
        assert_eq!(
            ui.get_message(),
            "OCTO does not answer.\nPages still missing: OCTO."
        );

        let mut copies = session.to_read();
        assert_eq!(has(&copies), [page("first"), None]);
        copies[1].pages = page("second");
        end(&mut session, copies, Ok(()));
        assert_eq!(has(&session.copies), [page("first"), page("second")]);
        assert!(!ui.get_pages_left());
        assert_eq!(ui.get_message(), "");

        let copies = session.to_read();
        assert_eq!(has(&copies), [None, None]);
        end(&mut session, copies, Err("Stopped.".into()));
        assert_eq!(has(&session.copies), [page("first"), page("second")]);
        assert_eq!(ui.get_message(), "Stopped.");
    }

    #[test]
    fn the_tests_page_says_which_device_was_tested_already() {
        let ui = collector();
        let mut session = Session::new(Report::new(true));
        session.copies = demo::recordings();
        session.asked = questions(&session.copies);
        session.replies = vec![Reply::Choice(1); session.asked.len()];
        let step = Step {
            test: "drives",
            at: 0,
            write: Write::Feature(Vec::new()),
            answer: Answer::Ok,
            took: 0,
            read: None,
            status: Vec::new(),
        };
        let mut said = |steps: usize, complete: bool| {
            session.copies[1].reactions = vec![step.clone(); steps];
            session.copies[1].tests_complete = complete;
            session.offer_tests(&ui);
            let devices = ui.global::<TestsState>().get_devices();
            [0, 1].map(|n| devices.row_data(n).unwrap().tested.to_string())
        };
        assert_eq!(said(0, false), [""; 2]);
        let [other, early] = said(1, false);
        assert_eq!(other, "");
        assert!(early.contains("ended early"), "{early}");
        let [_, whole] = said(1, true);
        assert!(whole.contains("Only a complete new run"), "{whole}");
    }

    #[test]
    fn the_questions_page_says_what_counts_as_a_pump() {
        let ui = collector();
        let mut session = Session::new(Report::new(true));
        let mut copies = demo::recordings();
        session.ask(&ui, &copies);
        let about: Vec<_> = ui.get_about_outputs().iter().collect();
        assert_eq!(
            about,
            [
                "If a pump shares an output with fans, choose Pump and fans.",
                "An output left at Not sure is treated like a pump.",
            ]
        );
        copies.truncate(1);
        copies[0].product = 0xf012;
        session.ask(&ui, &copies);
        assert!(ui.get_asking());
        assert_eq!(ui.get_about_outputs().row_count(), 0);
    }

    fn show(ui: &Collector) {
        ui.window().set_size(LogicalSize::new(670., 630.));
        ui.show().unwrap();
    }

    fn click(ui: &Collector, x: f32, y: f32) {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        for event in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            ui.window().dispatch_event(event);
        }
    }

    fn turn_the_wheel(ui: &Collector, answers: &Cell<Option<i32>>) {
        show(ui);
        let pick = |y, n: u8| {
            click(ui, 540., y);
            click(ui, 540., y + 34. * f32::from(n));
            answers.take()
        };
        let y = (100..600)
            .step_by(12)
            .map(|y| y as f32)
            .find(|&y| pick(y, 1) == Some(1))
            .expect("a list opens");
        for delta_y in [-60., 60., -60.] {
            ui.window().dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(540., y),
                delta_x: 0.,
                delta_y,
            });
            assert_eq!(answers.take(), None);
        }
        assert_eq!(pick(y, 2), Some(2));
        assert_eq!(pick(y, 0), Some(0));
    }

    #[test]
    fn the_mouse_wheel_never_changes_an_answer() {
        let ui = collector();
        let asks = ["one", "two"].map(|text| Ask {
            text: text.into(),
            choices: ["Not sure", "Fan", "Pump", "Pump and fans", "Nothing"].map(<_>::from)[..]
                .into(),
            ..Ask::default()
        });
        ui.set_asks(asks[..].into());
        ui.set_asking(true);
        let answers = Rc::new(Cell::new(None));
        let given = answers.clone();
        ui.on_answer(move |_, chosen, _| given.set(Some(chosen)));
        turn_the_wheel(&ui, &answers);
    }

    #[test]
    fn the_mouse_wheel_never_changes_the_folder_of_a_device() {
        let ui = collector();
        let state = ui.global::<SameState>();
        let folders = ["Not sure", "No", "octo-1021", "octo-1021-2"].map(<_>::from);
        let ask = SameAsk {
            device: "OCTO".into(),
            choices: folders[..].into(),
            chosen: 0,
        };
        state.set_asks([ask][..].into());
        ui.set_copied(true);
        ui.set_step(2);
        let answers = Rc::new(Cell::new(None));
        let given = answers.clone();
        state.on_answer(move |_, chosen| given.set(Some(chosen)));
        turn_the_wheel(&ui, &answers);
    }

    #[test]
    fn the_pump_page_has_no_button_that_throws_the_tests_away() {
        let ui = collector();
        show(&ui);
        let state = ui.global::<TestsState>();
        let (gone, skipped) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
        let (discard, skip) = (gone.clone(), skipped.clone());
        ui.on_cancel(move || discard.set(true));
        state.on_skip(move || skip.set(true));
        for (page, discards) in [(TestsView::Offer, true), (TestsView::Pump, false)] {
            view(&ui, page);
            for x in (30..650).step_by(20) {
                click(&ui, x as f32, 590.);
            }
            assert_eq!((gone.take(), skipped.take()), (discards, true));
        }
    }
}
