use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc::Receiver;

use slint::{ComponentHandle, Model};

use super::{Collector, SameAsk, SameState, Session, lines};
use crate::folder::{Known, Publish, known, needed};
use crate::send::{self, Contents};

#[derive(Default)]
pub(super) struct Same {
    asked: Option<Vec<Known>>,
    replies: BTreeMap<u8, Option<String>>,
    published: BTreeMap<String, Vec<u8>>,
    getting: Option<(u8, Receiver<Contents>)>,
}

impl Session {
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
        if same.getting.is_none() {
            same.getting = self.copies.iter().find_map(|copy| {
                let folder = options.same_unit.get(&copy.place)?;
                let mut paths = needed(copy, folder, &self.existing);
                paths.retain(|path| !same.published.contains_key(path));
                let wanted = !paths.is_empty();
                wanted.then(|| (copy.place, send::contents(paths, ui.get_demo())))
            });
        }
        let waits = same.getting.is_some();
        state.set_waits(waits);
        let asked = known(&self.copies, options);
        if same.asked.as_ref() == Some(&asked) {
            return waits;
        }
        let rows: Vec<SameAsk> = asked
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
        same.asked = Some(asked);
        state.set_text(Known::text().into());
        state.set_help(Known::help().into());
        state.set_asks(rows.as_slice().into());
        waits
    }

    fn answer_same(&mut self, ui: &Collector, index: usize, chosen: usize) {
        ui.set_message("".into());
        let same = &mut self.same;
        let Some(asked) = same.asked.as_ref().and_then(|asked| asked.get(index)) else {
            return;
        };
        let rows = ui.global::<SameState>().get_asks();
        if let Some(mut row) = rows.row_data(index) {
            row.chosen = chosen as i32;
            rows.set_row_data(index, row);
        }
        if chosen == 0 {
            same.replies.remove(&asked.place);
        } else {
            let folder = asked.folder(chosen).cloned();
            same.replies.insert(asked.place, folder);
        }
        self.pack(ui);
    }

    pub(super) fn poll_same(&mut self, ui: &Collector) {
        let same = &mut self.same;
        let Some((place, files)) = &same.getting else {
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
                same.asked = None;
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
    use super::super::send::tests::offscreen;
    use super::*;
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
        session.existing = existing.iter().map(|&path| path.into()).collect();
        let session = Rc::new(RefCell::new(session));
        wire(&ui, &session);
        session.borrow_mut().pack(&ui);
        (ui, session)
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
        assert!(shown(&ui.get_holds()).contains("octo-1021-2: "));

        state.invoke_answer(0, 2);
        assert_eq!(state.get_asks().row_data(0).unwrap().chosen, 2);
        assert!(!shown(&ui.get_holds()).contains("octo"));
        assert!(shown(&ui.get_changes()).contains("octo-1021: nothing to add."));
        assert_eq!(ui.get_problem(), "");

        session.borrow_mut().include[0] = false;
        session.borrow_mut().pack(&ui);
        assert_eq!(shown(&ui.get_holds()), "");
        assert_eq!(ui.get_problem(), "There is nothing new to send.");

        state.invoke_answer(0, 1);
        assert!(shown(&ui.get_holds()).starts_with("octo-1021-2: "));
        assert_eq!(ui.get_problem(), "");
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
        let (ui, _session) = checked(copies, &there);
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
        assert!(shown(&ui.get_holds()).starts_with("octo-1021-3: "));
        state.invoke_answer(0, 2);
        assert_eq!((row(0).2, row(1).2), (2, 2));
    }

    #[test]
    fn tests_wait_for_the_folder_they_are_added_to() {
        let github = Pretend::new();
        let copies = crate::send::tests::tested();
        let there = [
            "fixtures/octo-1021/device.json",
            "fixtures/octo-1021/feature-03.bin",
        ];
        let (ui, session) = checked(copies, &there);
        let state = ui.global::<SameState>();
        let wait = || {
            assert!(state.get_waits());
            assert_eq!(shown(&ui.get_holds()), "");
            assert_eq!(ui.get_message(), "Asking GitHub…");
            for _ in 0..1000 {
                session.borrow_mut().poll(&ui);
                if !state.get_waits() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("GitHub does not answer");
        };
        state.invoke_answer(0, 2);
        wait();
        assert!(ui.get_message().contains("status 404"));
        assert_eq!(state.get_asks().row_data(0).unwrap().chosen, 0);
        assert!(shown(&ui.get_holds()).contains("octo-1021-2: "));

        github.world().files = demo::published().files;
        let tests = std::mem::take(&mut session.borrow_mut().copies[1].reactions);
        state.invoke_answer(0, 2);
        assert!(!state.get_waits() && !shown(&ui.get_holds()).contains("octo"));
        session.borrow_mut().copies[1].reactions = tests;
        session.borrow_mut().pack(&ui);
        wait();
        assert_eq!(ui.get_message(), "");
        assert_eq!(state.get_asks().row_data(0).unwrap().chosen, 2);
        assert!(shown(&ui.get_holds()).contains("octo-1021: what it did in 1 test\n"));
    }
}
