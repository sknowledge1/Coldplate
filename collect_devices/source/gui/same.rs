use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::mpsc::Receiver;

use slint::{ComponentHandle, Model};

use super::{Collector, SameAsk, SameState, Session, lines, place};
use crate::folder::{Known, Publish, known, needed, pages_wanted, without_pages};
use crate::send::{self, Contents};

#[derive(Default)]
pub(super) struct Same {
    asked: Vec<Known>,
    replies: BTreeMap<u8, Option<String>>,
    published: BTreeMap<String, Vec<u8>>,
    getting: Option<(u8, String, Receiver<Contents>)>,
}

#[cfg(all(test, target_os = "linux"))]
impl Same {
    pub fn waits(&mut self, place: u8, folder: &str, files: Receiver<Contents>) {
        self.replies.insert(place, Some(folder.into()));
        self.getting = Some((place, folder.into(), files));
    }
}

impl Session {
    pub(super) fn left_out(&self) -> BTreeSet<u8> {
        let left_out = self.include.iter().enumerate().filter(|(_, keep)| !**keep);
        left_out.map(|(i, _)| place(i)).collect()
    }

    pub(super) fn ask_for_pages(&self, ui: &Collector) {
        let options = Publish {
            existing: self.existing.clone(),
            leave_out: self.left_out(),
            ..Publish::default()
        };
        let wanted = pages_wanted(&without_pages(&self.copies, &options));
        ui.set_pages_wanted(wanted.unwrap_or_default().into());
    }

    pub(super) fn ask_same(&mut self, ui: &Collector, options: &mut Publish) -> bool {
        let state = ui.global::<SameState>();
        let same = &mut self.same;
        let left_out = &options.leave_out;
        same.replies.retain(|place, _| !left_out.contains(place));
        let replies = same.replies.iter();
        options.same_unit = replies
            .filter_map(|(place, reply)| Some((*place, reply.clone()?)))
            .collect();
        options.published.clone_from(&same.published);
        let given = &options.same_unit;
        same.getting
            .take_if(|(place, folder, _)| given.get(place) != Some(folder));
        if same.getting.is_none() {
            same.getting = self.copies.iter().find_map(|copy| {
                let folder = given.get(&copy.place)?;
                let mut paths = needed(copy, folder, options);
                paths.retain(|path| !same.published.contains_key(path));
                let wanted = !paths.is_empty();
                let files = || send::contents(paths, ui.get_demo());
                wanted.then(|| (copy.place, folder.clone(), files()))
            });
        }
        same.asked = known(&self.copies, options);
        let rows: Vec<SameAsk> = same
            .asked
            .iter()
            .map(|one| {
                let chosen = same.replies.get(&one.place).map_or(0, |reply| {
                    let folder = one.folders.iter().position(|f| Some(f) == reply.as_ref());
                    folder.map_or(1, |n| n + 2)
                });
                SameAsk {
                    device: one.device.as_str().into(),
                    choices: lines(&one.choices()),
                    chosen: chosen as i32,
                }
            })
            .collect();
        state.set_text(Known::text().into());
        state.set_help(Known::help().into());
        let shown = state.get_asks();
        if shown.row_count() == rows.len() {
            for (index, row) in rows.into_iter().enumerate() {
                shown.set_row_data(index, row);
            }
        } else {
            state.set_asks(rows.as_slice().into());
        }
        same.getting.is_some()
    }

    fn answer_same(&mut self, ui: &Collector, index: usize, chosen: usize) {
        ui.set_message("".into());
        let same = &mut self.same;
        let Some(asked) = same.asked.get(index) else {
            return;
        };
        if chosen == 0 {
            same.replies.remove(&asked.place);
        } else {
            let folder = asked.folder(chosen).cloned();
            same.replies.insert(asked.place, folder);
        }
        self.pack(ui);
    }

    pub(super) fn poll_same(&mut self, ui: &Collector) {
        if let Some(Ok(existing)) = self.found.as_ref().map(Receiver::try_recv) {
            self.existing = Some(existing);
            self.ask_for_pages(ui);
            if self.package.is_some() {
                self.pack(ui);
            }
        }
        let same = &mut self.same;
        let Some((place, _, files)) = &same.getting else {
            return;
        };
        let Ok(files) = files.try_recv() else {
            return;
        };
        let mut message = String::new();
        match files {
            Ok(files) => same.published.extend(files),
            Err(problem) => {
                same.replies.remove(place);
                message = problem.text();
            }
        }
        same.getting = None;
        ui.set_message(message.into());
        self.pack(ui);
    }
}

pub(super) fn wire(ui: &Collector, session: &Rc<RefCell<Session>>) {
    let (weak, session) = (ui.as_weak(), session.clone());
    ui.global::<SameState>().on_answer(move |index, chosen| {
        if let Some(ui) = weak.upgrade() {
            let mut session = session.borrow_mut();
            session.answer_same(&ui, index as usize, chosen.max(0) as usize);
        }
    });
}

#[cfg(test)]
mod tests {
    use slint::platform::{Key, WindowEvent, update_timers_and_animations};

    use super::super::send::tests::offscreen;
    use super::*;
    use crate::ask::Reply;
    use crate::record::Recording;
    use crate::send::tests::server::Pretend;
    use crate::{Report, demo};

    fn shown(rows: &slint::ModelRc<slint::SharedString>) -> String {
        rows.iter().map(|row| format!("{row}\n")).collect()
    }

    fn checked(copies: Vec<Recording>, existing: &[&str]) -> (Collector, Rc<RefCell<Session>>) {
        offscreen();
        let ui = Collector::new().unwrap();
        let mut session = Session::new(Report::new(true));
        session.include = vec![true; copies.len()];
        session.copies = copies;
        session.existing = Some(existing.iter().map(|&path| path.into()).collect());
        let session = Rc::new(RefCell::new(session));
        wire(&ui, &session);
        session.borrow_mut().pack(&ui);
        (ui, session)
    }

    fn makes(session: &RefCell<Session>, folder: &str) -> bool {
        let device = format!("fixtures/{folder}/device.json");
        let session = session.borrow();
        let package = session.package.as_ref().unwrap();
        package.files.iter().any(|(path, _)| *path == device)
    }

    fn waits(session: &RefCell<Session>) -> bool {
        session.borrow().same.getting.is_some()
    }

    fn wait(ui: &Collector, session: &RefCell<Session>) {
        assert!(waits(session));
        assert_eq!(shown(&ui.get_holds()), "");
        assert_eq!(ui.get_message(), "Asking GitHub…");
        for _ in 0..1000 {
            session.borrow_mut().poll(ui);
            if !waits(session) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("GitHub does not answer");
    }

    #[test]
    fn the_check_page_follows_the_answer_at_once() {
        let there = [
            "fixtures/octo-1021/device.json",
            "fixtures/octo-1021/reactions.jsonl",
        ];
        let (ui, session) = checked(demo::recordings(), &there);
        let state = ui.global::<SameState>();
        let ask = state.get_asks().row_data(0).unwrap();
        assert_eq!((state.get_asks().row_count(), ask.chosen), (1, 0));
        assert_eq!(ask.device, "OCTO");
        assert_eq!(shown(&ask.choices), "Not sure\nNo\nocto-1021\n");
        assert!(makes(&session, "octo-1021-2"));

        state.invoke_answer(0, 2);
        assert_eq!(state.get_asks().row_data(0).unwrap().chosen, 2);
        assert!(!shown(&ui.get_holds()).contains("OCTO"));
        assert!(shown(&ui.get_changes()).contains("OCTO: nothing to add. The folder"));
        assert_eq!(ui.get_problem(), "");

        session.borrow_mut().include[0] = false;
        session.borrow_mut().pack(&ui);
        assert_eq!(shown(&ui.get_holds()), "");
        assert_eq!(ui.get_problem(), "There is nothing new to send.");

        state.invoke_answer(0, 1);
        assert!(makes(&session, "octo-1021-2") && shown(&ui.get_holds()).starts_with("OCTO: "));
        assert_eq!(ui.get_problem(), "");
    }

    #[test]
    fn the_check_page_shows_the_typed_answers_themselves() {
        let copies = demo::recordings();
        let (ui, session) = checked(copies.clone(), &[]);
        let typed = || shown(&ui.global::<super::super::SendState>().get_typed());
        assert_eq!(typed(), "");
        let mut change = session.borrow_mut();
        change.asked = crate::ask::questions(&copies);
        let light = change.asked.iter().position(|q| q.help.contains("pulsing"));
        change.replies = vec![Reply::Choice(0); change.asked.len()];
        change.replies[light.unwrap()] = Reply::Text("blue in Kim’s flat".into());
        change.pack(&ui);
        assert_eq!(typed(), "QUADRO: blue in Kim’s flat\n");
        change.skipped = true;
        change.pack(&ui);
        assert_eq!(typed(), "");
    }

    #[test]
    fn a_folder_one_device_has_is_no_longer_offered_to_its_twin() {
        let mut copies = demo::recordings();
        copies[0] = copies[1].clone();
        copies[0].place = 1;
        let there = [
            "fixtures/octo-1021/device.json",
            "fixtures/octo-1021-2/device.json",
        ];
        let (ui, session) = checked(copies, &there);
        let state = ui.global::<SameState>();
        assert_eq!(state.get_asks().row_count(), 2);
        state.invoke_answer(1, 3);
        let row = |n| {
            let ask = state.get_asks().row_data(n).unwrap();
            (ask.device.to_string(), shown(&ask.choices), ask.chosen)
        };
        let first = "Not sure\nNo\nocto-1021\n";
        assert_eq!(row(0), ("OCTO (device 1)".into(), first.into(), 0));
        let second = "Not sure\nNo\nocto-1021\nocto-1021-2\n";
        assert_eq!(row(1), ("OCTO (device 2)".into(), second.into(), 3));
        assert!(makes(&session, "octo-1021-3"));
        state.invoke_answer(0, 2);
        assert_eq!((row(0).2, row(1).2), (2, 2));
    }

    #[test]
    fn tests_wait_for_the_folder_they_are_added_to() {
        let github = Pretend::new();
        let parent = crate::send::tests::save_in("same-unit");
        let copies = crate::send::tests::tested();
        let there = [
            "fixtures/octo-1021/device.json",
            "fixtures/octo-1021/feature-03.bin",
        ];
        let (ui, session) = checked(copies, &there);
        let state = ui.global::<SameState>();
        let waits = || waits(&session);
        let wait = || wait(&ui, &session);
        state.invoke_answer(0, 2);
        assert!(waits());
        state.invoke_answer(0, 1);
        assert!(!waits() && makes(&session, "octo-1021-2"));
        state.invoke_answer(0, 2);
        ui.set_message("".into());
        session.borrow_mut().preview(&ui, false);
        wait();
        assert!(ui.get_message().contains("status 404"));
        assert_eq!(state.get_asks().row_data(0).unwrap().chosen, 0);
        assert!(makes(&session, "octo-1021-2"));

        github.world().files = demo::published().files;
        let tests = std::mem::take(&mut session.borrow_mut().copies[1].reactions);
        state.invoke_answer(0, 2);
        assert!(!waits() && !shown(&ui.get_holds()).contains("OCTO"));
        session.borrow_mut().copies[1].reactions = tests;
        session.borrow_mut().pack(&ui);
        wait();
        assert_eq!(ui.get_message(), "");
        assert_eq!(state.get_asks().row_data(0).unwrap().chosen, 2);
        assert!(shown(&ui.get_holds()).contains("OCTO: test results\n"));
        ui.set_unexplained(true);
        session.borrow_mut().pack(&ui);
        let changes = shown(&ui.get_changes());
        assert!(changes.contains("OCTO: neutral names such as Name1 stand in for: "));
        assert!(changes.contains("OCTO: bytes nobody can explain yet are included"));
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn a_list_that_comes_late_still_asks() {
        let (ui, session) = checked(demo::recordings(), &[]);
        let state = ui.global::<SameState>();
        assert_eq!(state.get_asks().row_count(), 0);
        session.borrow().ask_for_pages(&ui);
        assert!(ui.get_pages_wanted().contains("of: QUADRO, OCTO."));
        let (tell, found) = std::sync::mpsc::channel();
        session.borrow_mut().found = Some(found);
        let there = ["device.json", "pages.jsonl"];
        tell.send(
            there
                .map(|name| format!("fixtures/octo-1021/{name}"))
                .into(),
        )
        .unwrap();
        session.borrow_mut().poll(&ui);
        assert!(ui.get_pages_wanted().contains("of: QUADRO."));
        assert_eq!(state.get_asks().row_count(), 1);
        assert!(makes(&session, "octo-1021-2"));
    }

    #[test]
    fn the_keyboard_stays_on_the_list_after_an_answer() {
        let _github = Pretend::new();
        let mut copies = crate::send::tests::tested();
        copies[0] = copies[1].clone();
        copies[0].place = 1;
        let there = [
            "fixtures/octo-1021/device.json",
            "fixtures/octo-1021/feature-03.bin",
        ];
        let (ui, session) = checked(copies, &there);
        ui.set_copied(true);
        ui.set_step(2);
        ui.on_cancel(|| panic!("the window closes"));
        ui.window().set_size(slint::PhysicalSize::new(670, 630));
        ui.show().unwrap();
        let press = |key: Key| {
            let text = slint::SharedString::from(key);
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
            update_timers_and_animations();
        };
        let chosen = || {
            let asks = ui.global::<SameState>().get_asks();
            asks.iter().map(|ask| ask.chosen).collect::<Vec<_>>()
        };
        for key in [Key::Tab, Key::Return, Key::DownArrow, Key::DownArrow] {
            press(key);
        }
        press(Key::Return);
        press(Key::Space);
        assert_eq!(chosen(), [2, 0]);
        wait(&ui, &session);
        update_timers_and_animations();
        assert_eq!(chosen(), [0, 0]);
        press(Key::DownArrow);
        assert_eq!(chosen(), [1, 0]);
    }
}
