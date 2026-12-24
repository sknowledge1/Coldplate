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
        self.refresh(ui);
        ui.set_message("".into());
        ui.set_step(1);
    }

    pub(super) fn poll_tests(&mut self, ui: &Collector) {
        self.testing.settled(ui);
        let Some(end) = self.testing.follow(ui) else {
            return;
        };
        let state = ui.global::<TestsState>();
        self.testing.running = None;
        self.testing.closing |= Signals::asked();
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
                    if self.testing.closing && back {
                        let _ = ui.hide();
                    } else if pumps.is_empty() {
                        self.check(ui);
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
        if self.testing.closing {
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
mod window {
    use std::cell::Cell;

    use slint::platform::software_renderer::MinimalSoftwareWindow;
    use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent, set_platform};
    use slint::{LogicalPosition, LogicalSize, PlatformError};

    use super::super::Ask;
    use super::*;
    use crate::ask::{Reply, Topic, questions};
    use crate::record::{Answer, Step, Write};
    use crate::{Report, demo};

    struct Offscreen;

    impl Platform for Offscreen {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(MinimalSoftwareWindow::new(<_>::default()))
        }
    }

    fn collector() -> Collector {
        set_platform(Box::new(Offscreen)).unwrap();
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
        show(&ui);
        let answers = Rc::new(Cell::new(None));
        let given = answers.clone();
        ui.on_answer(move |_, chosen, _| given.set(Some(chosen)));
        let pick = |y, n: u8| {
            click(&ui, 540., y);
            click(&ui, 540., y + 34. * f32::from(n));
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
