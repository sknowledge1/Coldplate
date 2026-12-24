use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::task::Poll;
use std::thread;

use coldplate_i18n::{tr, trf};
use slint::ComponentHandle;

use super::{Collector, SendState, SendView, Session, lines};
use crate::folder;
use crate::record::{Package, Recording};
use crate::send::{self, Fork, Page, Problem, Saved, Sending, Stage};

enum Answer {
    Fork(Saved, Result<Fork, Problem>),
    Request(Fork, Result<Option<String>, Problem>),
}

#[derive(Default)]
pub(super) struct Sharing {
    kept: Option<PathBuf>,
    waiting: Vec<Saved>,
    saved: Option<Saved>,
    from_start: bool,
    place: Option<PathBuf>,
    sending: Option<Sending>,
    fork: Option<Fork>,
    asked: Option<Receiver<Answer>>,
}

fn show(ui: &Collector, view: SendView, message: &str) {
    ui.global::<SendState>().set_view(view);
    ui.set_step(if matches!(view, SendView::Sent | SendView::Saved) {
        4
    } else {
        3
    });
    ui.set_message(message.into());
}

fn list_files(ui: &Collector, files: &[String], typed: &[String]) {
    let state = ui.global::<SendState>();
    state.set_files(lines(files));
    state.set_typed(lines(typed));
}

fn list_package(ui: &Collector, package: &Package) {
    list_files(ui, &folder::paths(package), &folder::typed(package));
}

fn steps(ui: &Collector, pages: [Page; 2]) {
    let (texts, addresses): (Vec<_>, Vec<_>) = pages
        .into_iter()
        .map(|page| (page.text, page.address))
        .unzip();
    let state = ui.global::<SendState>();
    state.set_steps(lines(&texts));
    state.set_pages(lines(&addresses));
}

fn work(ui: &Collector, text: String) {
    ui.global::<SendState>().set_text(text.into());
    show(ui, SendView::Working, "");
}

pub(super) fn ask_github() -> String {
    tr("Asking GitHub…")
}

impl Sharing {
    pub fn list(&mut self, ui: &Collector) {
        self.waiting = if ui.get_demo() {
            Vec::new()
        } else {
            send::waiting()
        };
        let labels: Vec<_> = self.waiting.iter().map(Saved::label).collect();
        ui.global::<SendState>().set_waiting(lines(&labels));
    }

    pub fn replace(&mut self, new: &Saved) {
        if let Some(old) = self.saved.take().filter(|_| !self.from_start) {
            old.give_way_to(new);
        }
        self.from_start = false;
    }

    pub fn store(&mut self, ui: &Collector, package: &Package, copies: &[Recording]) -> bool {
        if ui.get_demo() {
            return true;
        }
        let saved = send::save(package);
        let stored = saved.is_ok();
        ui.global::<SendState>().set_stored(stored);
        match saved {
            Ok(saved) => {
                self.replace(&saved);
                self.saved = Some(saved);
            }
            Err(error) => {
                let kept = self.keep(ui, copies);
                ui.set_message(format!("{}\n{kept}", send::not_saved(&error)).into());
            }
        }
        stored
    }

    pub fn nothing_new(&mut self, ui: &Collector, package: &Package) -> String {
        let state = ui.global::<SendState>();
        state.set_stored(false);
        let mut text = folder::nothing_new();
        let own = self.saved.as_ref().filter(|_| !self.from_start);
        if let Some(stays) = own.and_then(Saved::tests_stay) {
            text.push_str(&format!("\n{stays}"));
            state.set_kept(stays.into());
        } else {
            self.replace(&Saved::unsaved(package));
        }
        text
    }

    pub fn keep(&mut self, ui: &Collector, copies: &[Recording]) -> String {
        let text = send::keep(&mut self.kept, copies);
        if self.kept.is_some() {
            ui.global::<SendState>().set_kept(text.as_str().into());
        }
        text
    }

    pub fn read_again(&mut self, ui: &Collector) {
        self.kept = None;
        ui.global::<SendState>().set_kept("".into());
    }

    fn offer(&mut self, ui: &Collector, saved: Saved, message: &str) {
        let state = ui.global::<SendState>();
        state.set_rights(send::rights().into());
        state.set_again(false);
        state.set_can_send(true);
        state.set_can_upload(true);
        state.set_on_disk(saved.upload().is_dir());
        if ui.get_demo() {
            state.set_name("demo-account".into());
        }
        list_package(ui, &saved.package);
        self.saved = Some(saved);
        show(ui, SendView::Offer, message);
    }

    fn sent(&mut self, ui: &Collector, address: &str, earlier: bool) {
        let state = ui.global::<SendState>();
        state.set_text(send::finished(earlier).into());
        state.set_address(address.into());
        self.sending = None;
        show(ui, SendView::Sent, "");
    }

    fn stage(&mut self, ui: &Collector, stage: Stage) {
        let state = ui.global::<SendState>();
        match stage {
            Stage::Code {
                code,
                address,
                minutes,
            } => {
                state.set_text(send::enter_code(&address, minutes).into());
                state.set_code(code.into());
                state.set_address(address.into());
                state.set_access(send::remove_access().into());
                state.set_access_page(send::access().into());
                show(ui, SendView::Code, "");
            }
            Stage::Check {
                account,
                destination,
                files,
                typed,
            } => {
                state.set_text(send::who_and_where(&account, &destination).into());
                list_files(ui, &files, &typed);
                show(ui, SendView::Confirm, "");
            }
            Stage::Working(doing) => work(ui, doing.text()),
            Stage::Done { address, earlier } => self.sent(ui, &address, earlier),
            Stage::Failed(problem) => {
                state.set_again(problem.again());
                state.set_can_send(problem.again());
                show(ui, SendView::Offer, &problem.text());
            }
        }
    }

    fn answer(&mut self, ui: &Collector, answer: Answer) {
        let state = ui.global::<SendState>();
        state.set_looking(false);
        match answer {
            Answer::Fork(saved, found) => {
                list_package(ui, &saved.package);
                match found {
                    Ok(fork) => {
                        steps(ui, fork.pages(&saved.package));
                        self.fork = Some(fork);
                        self.place = None;
                        state.set_place("".into());
                        show(ui, SendView::Upload, "");
                    }
                    Err(problem) if problem.again() => ui.set_message(problem.text().into()),
                    Err(problem) => {
                        state.set_can_upload(false);
                        show(ui, SendView::Offer, &problem.text());
                    }
                }
                self.saved = Some(saved);
            }
            Answer::Request(fork, found) => {
                self.fork = Some(fork);
                match (found, &self.saved) {
                    (Ok(Some(address)), Some(saved)) => {
                        let _ = send::remember(&saved.folder, &address);
                        self.sent(ui, &address, false);
                    }
                    (Err(problem), _) => ui.set_message(problem.text().into()),
                    _ => ui.set_message(tr("We found no pull request yet.").into()),
                }
            }
        }
    }

    pub fn poll(&mut self, ui: &Collector) {
        if let Some(Ok(answer)) = self.asked.as_ref().map(Receiver::try_recv) {
            self.asked = None;
            self.answer(ui, answer);
        }
        while let Some(Poll::Ready(stage)) = self.sending.as_ref().map(Sending::poll) {
            if let Some(stage) = stage {
                self.stage(ui, stage);
                continue;
            }
            self.sending = None;
            if ui.global::<SendState>().get_view() != SendView::Offer {
                show(ui, SendView::Offer, &Problem::Stopped.text());
            }
        }
    }

    fn sign_in(&mut self, ui: &Collector) {
        match (&self.sending, &self.saved) {
            (Some(sending), _) => sending.again(),
            (None, Some(saved)) => {
                let folder = Some(saved.folder.as_path());
                self.sending = Some(Sending::start(&saved.package, folder, ui.get_demo()));
            }
            (None, None) => return,
        }
        work(ui, ask_github());
    }

    fn by_hand(&mut self, ui: &Collector) {
        self.sending = None;
        ui.global::<SendState>().set_again(false);
        let Some(saved) = &self.saved else {
            return;
        };
        match send::by_hand(&saved.package) {
            Ok(pages) => {
                steps(ui, pages);
                show(ui, SendView::Fork, "");
            }
            Err(problem) => ui.set_message(problem.text().into()),
        }
    }

    fn next(&mut self, ui: &Collector) {
        let state = ui.global::<SendState>();
        if self.asked.is_some() {
            return;
        }
        let demo = ui.get_demo();
        let (tell, asked) = mpsc::channel();
        if state.get_view() == SendView::Fork {
            let Some(mut saved) = self.saved.take() else {
                return;
            };
            let name = state.get_name();
            thread::spawn(move || {
                let found = send::find_fork(&name, &mut saved, demo);
                let _ = tell.send(Answer::Fork(saved, found));
            });
        } else {
            let (Some(fork), Some(saved)) = (self.fork.take(), &self.saved) else {
                return;
            };
            let package = saved.package.clone();
            thread::spawn(move || {
                let found = fork.sent(&package, demo);
                let _ = tell.send(Answer::Request(fork, found));
            });
        }
        self.asked = Some(asked);
        state.set_looking(true);
        ui.set_message(ask_github().into());
    }

    fn back(&mut self, ui: &Collector) {
        let state = ui.global::<SendState>();
        match state.get_view() {
            SendView::Upload => self.by_hand(ui),
            SendView::Fork | SendView::Saved => show(ui, SendView::Offer, ""),
            _ => {
                self.sending = None;
                ui.set_message("".into());
                ui.set_step(if self.from_start { 0 } else { 2 });
                self.list(ui);
            }
        }
    }

    fn put(&mut self, ui: &Collector, parent: &Path) {
        let Some(saved) = &self.saved else {
            return;
        };
        let state = ui.global::<SendState>();
        match folder::save(&saved.package, parent) {
            Ok(folder) if state.get_view() == SendView::Upload => {
                // i18n: {0} is the path of a folder
                let text = trf("The files are in {0}.", &[&folder.display()]);
                state.set_place(text.into());
                if !ui.get_demo() {
                    send::show(&folder);
                }
                self.place = Some(folder);
                ui.set_message("".into());
            }
            Ok(folder) => {
                let text = trf("Saved in {0}. Nothing was sent.", &[&folder.display()]);
                state.set_text(text.into());
                self.place = Some(folder);
                show(ui, SendView::Saved, "");
            }
            Err(error) => {
                ui.set_message(send::not_saved(&error).into());
            }
        }
    }
}

pub(super) fn open(ui: &Collector, session: &mut Session) {
    let Some(package) = &session.package else {
        return;
    };
    let sharing = &mut session.sharing;
    let mut message = String::new();
    let mut saved = Saved::unsaved(package);
    if !ui.get_demo() {
        match send::save(package) {
            Ok(new) => {
                sharing.replace(&new);
                saved = new;
            }
            Err(error) => message = send::not_saved(&error),
        }
        let kept = sharing.keep(ui, &session.copies);
        if sharing.kept.is_none() {
            message = kept;
        }
    }
    sharing.from_start = false;
    sharing.offer(ui, saved, &message);
}

fn resume(ui: &Collector, sharing: &mut Sharing, index: usize) {
    if index < sharing.waiting.len() {
        let saved = sharing.waiting.swap_remove(index);
        sharing.from_start = true;
        sharing.offer(ui, saved, "");
    }
}

fn no_program(ui: &Collector) -> bool {
    if ui.get_demo() {
        ui.set_message(tr("The demo opens no other program.").into());
    }
    ui.get_demo()
}

pub(super) fn wire(ui: &Collector, session: &Rc<RefCell<Session>>) {
    session.borrow_mut().sharing.list(ui);
    let with = |act: fn(&Collector, &mut Session)| {
        let (weak, session) = (ui.as_weak(), session.clone());
        move || {
            if let Some(ui) = weak.upgrade() {
                act(&ui, &mut session.borrow_mut());
            }
        }
    };
    let state = ui.global::<SendState>();
    state.on_open(with(open));
    state.on_sign_in(with(|ui, session| session.sharing.sign_in(ui)));
    state.on_agree(with(|ui, session| {
        if let Some(sending) = &session.sharing.sending {
            sending.agree();
            work(ui, ask_github());
        }
    }));
    state.on_stop(with(|ui, session| {
        if let Some(sending) = &session.sharing.sending {
            sending.cancel();
            work(ui, tr("Stopping…"));
        }
    }));
    state.on_by_hand(with(|ui, session| session.sharing.by_hand(ui)));
    state.on_next(with(|ui, session| session.sharing.next(ui)));
    state.on_back(with(|ui, session| session.sharing.back(ui)));
    state.on_close(with(|ui, _| {
        let _ = ui.hide();
    }));
    state.on_show_files(with(|ui, session| {
        let sharing = &session.sharing;
        let offered = ui.global::<SendState>().get_view() == SendView::Offer;
        let folder = match &sharing.saved {
            Some(saved) if offered => Some(saved.upload()),
            _ => sharing.place.clone(),
        };
        if let Some(folder) = folder
            && !no_program(ui)
        {
            send::show(&folder);
        }
    }));
    let (weak, shared) = (ui.as_weak(), session.clone());
    state.on_resume(move |index| {
        if let Some(ui) = weak.upgrade() {
            resume(&ui, &mut shared.borrow_mut().sharing, index as usize);
        }
    });
    let (weak, shared) = (ui.as_weak(), session.clone());
    state.on_pick_folder(move || {
        if let Some(ui) = weak.upgrade()
            && let Some(parent) = rfd::FileDialog::new().pick_folder()
        {
            shared.borrow_mut().sharing.put(&ui, &parent);
        }
    });
    let weak = ui.as_weak();
    state.on_visit(move |address| {
        if let Some(ui) = weak.upgrade()
            && !no_program(&ui)
            && !send::open(&address)
        {
            // i18n: {0} is a web address
            let text = trf("Open this page in your browser: {0}", &[&address]);
            ui.set_message(text.into());
        }
    });
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::json;
    use slint::Model;
    use slint::platform::software_renderer::MinimalSoftwareWindow;
    use slint::platform::{Platform, WindowAdapter, set_platform};

    use super::super::SameState;
    use super::*;
    use crate::ask::{Answers, Form, Reply, questions};
    use crate::folder::{Publish, public};
    use crate::send::tests::server::Pretend;
    use crate::{Report, demo};

    struct Offscreen;

    impl Platform for Offscreen {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(MinimalSoftwareWindow::new(<_>::default()))
        }
    }

    pub(in crate::gui) fn offscreen() {
        set_platform(Box::new(Offscreen)).unwrap();
    }

    #[test]
    fn a_saved_copy_goes_when_nothing_is_left_to_send() {
        offscreen();
        let ui = Collector::new().unwrap();
        let mut session = Session::new(Report::new(true));
        session.copies = demo::recordings().split_off(1);
        session.include = vec![false, true];
        session.existing = Some(vec!["fixtures/octo-1021/device.json".into()]);
        let package = public(&session.copies, &Answers::default(), &Publish::checked(&[])).unwrap();
        let saved = crate::send::tests::saved("nothing-new", &package);
        session.sharing.offer(&ui, saved.clone(), "");
        let session = Rc::new(RefCell::new(session));
        super::super::same::wire(&ui, &session);
        session.borrow_mut().pack(&ui);
        assert!(saved.folder.is_dir());
        ui.global::<SameState>().invoke_answer(0, 2);
        assert_eq!(ui.get_problem(), "There is nothing new to send.");
        assert!(!saved.folder.exists());
        std::fs::remove_dir(saved.folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_saved_copy_with_test_results_stays_when_nothing_is_left_to_send() {
        offscreen();
        let ui = Collector::new().unwrap();
        let mut session = Session::new(Report::new(true));
        session.copies = crate::send::tests::tested().split_off(1);
        session.include = vec![false, true];
        let there = ["device.json", "reactions.jsonl"];
        let there = there.map(|file| format!("fixtures/octo-1021/{file}"));
        session.existing = Some(there.into());
        let package = public(&session.copies, &Answers::default(), &Publish::checked(&[])).unwrap();
        let saved = crate::send::tests::saved("tests-stay", &package);
        session.sharing.saved = Some(saved.clone());
        let session = Rc::new(RefCell::new(session));
        super::super::same::wire(&ui, &session);
        session.borrow_mut().pack(&ui);
        ui.global::<SameState>().invoke_answer(0, 2);
        assert!(saved.folder.is_dir());
        let stays = format!(
            "There is nothing new to send.\nThe copy with your test results stays in {}.",
            saved.folder.display()
        );
        assert_eq!(ui.get_problem(), stays.as_str());
        let state = ui.global::<SendState>();
        assert!(!state.get_stored() && state.get_on_this_computer());
        std::fs::remove_dir_all(saved.folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_window_leads_to_a_pull_request() {
        offscreen();
        let ui = Collector::new().unwrap();
        ui.set_demo(true);
        let session = Rc::new(RefCell::new(Session::new(Report::new(true))));
        wire(&ui, &session);
        ui.set_demo(false);
        let state = ui.global::<SendState>();
        let until = |view: SendView| {
            for _ in 0..1000 {
                session.borrow_mut().poll(&ui);
                if state.get_view() == view {
                    return;
                }
                thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("{:?} instead of {view:?}", state.get_view());
        };

        let github = Pretend::new();
        let copies = demo::recordings();
        let asked = questions(&copies);
        let light = asked.iter().find(|question| question.form == Form::Text);
        let mut answers = Answers::default();
        answers.give(light.unwrap(), &Reply::Text("blue in Kim’s flat".into()));
        let package = public(&copies, &answers, &Publish::checked(&[])).unwrap();
        let typed = || state.get_typed().iter().collect::<Vec<_>>();
        let saved = Saved::unsaved(&package);
        session.borrow_mut().sharing.offer(&ui, saved, "");
        assert_eq!(typed(), ["QUADRO: blue in Kim’s flat"]);
        state.set_typed(<_>::default());
        assert_eq!((ui.get_step(), state.get_access().as_str()), (3, ""));
        assert!(github.world().seen.is_empty());

        state.invoke_sign_in();
        until(SendView::Code);
        assert_eq!(state.get_code(), "WDJB-MJHT");
        until(SendView::Confirm);
        assert!(state.get_text().starts_with("Account: helper."));
        assert_eq!(state.get_files().row_count(), package.files.len());
        assert_eq!(typed(), ["QUADRO: blue in Kim’s flat"]);
        state.invoke_stop();
        until(SendView::Offer);
        assert!(ui.get_message().starts_with("Stopped."));
        assert!(
            state
                .get_access()
                .contains(state.get_access_page().as_str())
        );
        assert!(state.get_access_page().contains("/settings/connections/"));
        assert!(github.world().written().is_empty());

        for _ in 0..3 {
            github.fail("/git/trees", 500, "", json!({}));
        }
        state.invoke_sign_in();
        until(SendView::Confirm);
        state.invoke_agree();
        until(SendView::Offer);
        assert!(
            ui.get_message()
                .starts_with("GitHub has a problem right now")
        );
        assert!(state.get_again());
        assert!(github.world().pulls.is_empty());

        state.invoke_sign_in();
        until(SendView::Sent);
        assert_eq!(ui.get_step(), 4);
        assert!(state.get_address().ends_with("/virtual_devices/pull/20"));
        assert!(state.get_access().contains("/settings/connections/"));
        let world = github.world();
        assert_eq!(world.pulls.len(), 1);
        assert_eq!(world.trees.values().next().unwrap(), &package.files);
    }
}
