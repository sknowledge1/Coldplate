use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use slint::{CloseRequestResponse, ComponentHandle, Model, ModelRc, VecModel};

use super::{
    Collector, EarlierRun, Session, TestDevice, TestLines, TestPump, TestsState, TestsView, lines,
};
use crate::signals::Signals;
use crate::testing::{self, Earlier, News, Running, Tests};
use crate::trial::exec::Progress;
use crate::trial::keep::{Choice, Restored};

struct Settling {
    index: usize,
    choice: Option<Choice>,
    done: mpsc::Receiver<Result<Restored, String>>,
}

#[derive(Default)]
pub(super) struct Testing {
    tests: Tests,
    running: Option<Running>,
    now: Option<(Progress, Instant)>,
    closing: bool,
    earlier: Vec<Earlier>,
    settling: Option<Settling>,
}

fn told(all: Vec<(String, Vec<String>)>) -> ModelRc<TestLines> {
    let all = all.into_iter().map(|(heading, text)| TestLines {
        heading: heading.into(),
        lines: lines(&text),
    });
    ModelRc::new(VecModel::from_iter(all))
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
        let runs = self.earlier.iter().map(|one| EarlierRun {
            text: testing::ended_early(one).into(),
            ..EarlierRun::default()
        });
        let runs = ModelRc::new(VecModel::from_iter(runs));
        ui.global::<TestsState>().set_earlier(runs);
    }

    fn settle(&mut self, ui: &Collector, index: usize, back: bool) {
        let state = ui.global::<TestsState>();
        let (Some(one), Some(row), false) = (
            self.earlier.get(index).cloned(),
            state.get_earlier().row_data(index),
            self.busy(),
        ) else {
            return;
        };
        let choice = match (back, row.newer.row_count()) {
            (false, _) => Some(Choice::KeepNew),
            (true, 0) => None,
            (true, _) => Some(Choice::PutBack),
        };
        let (tell, done) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tell.send(one.settle(choice));
        });
        self.settling = Some(Settling {
            index,
            choice,
            done,
        });
        state.set_settling(true);
    }

    fn settled(&mut self, ui: &Collector) {
        let state = ui.global::<TestsState>();
        let Some(Ok(end)) = self.settling.as_ref().map(|s| s.done.try_recv()) else {
            return;
        };
        let Some(Settling { index, choice, .. }) = self.settling.take() else {
            return;
        };
        state.set_settling(false);
        let rows = state.get_earlier();
        let (Some(one), Some(mut row)) = (self.earlier.get(index), rows.row_data(index)) else {
            return;
        };
        row.problem = "".into();
        match end {
            Ok(Restored::Ask(places)) => row.newer = lines(&places),
            Ok(_) => {
                row.text = testing::settled(one, choice).into();
                row.settled = true;
            }
            Err(why) => row.problem = why.into(),
        }
        rows.set_row_data(index, row);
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
        let devices = tests.offers.iter().map(|offer| {
            let pumps = offer.pumps.iter().map(|pump| TestPump {
                text: pump.text.as_str().into(),
                agreed: false,
            });
            TestDevice {
                name: offer.name.as_str().into(),
                time: offer.time.as_str().into(),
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
    let shared = session.clone();
    state.on_agree_pump(move |index, n, agreed| {
        let offers = &mut shared.borrow_mut().testing.tests.offers;
        let pump = offers
            .get_mut(index as usize)
            .and_then(|offer| offer.pumps.get_mut(n as usize));
        if let Some(pump) = pump {
            pump.agreed = agreed;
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
