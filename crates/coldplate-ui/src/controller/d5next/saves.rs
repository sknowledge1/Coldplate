use std::collections::HashMap;

use coldplate_engine::readings::Family;
use coldplate_ipc::d5next::{Snapshot, names};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Request, hex};
use coldplate_proto::d5next::{Names, Settings};
use slint::ComponentHandle;

use super::super::{Awaiting, Controller};
use super::page::Group;
use crate::{App, D5Setup, DeviceView};

struct Save<T> {
    serial: String,
    expected: Option<T>,
    alarms: bool,
}

impl<T: PartialEq> Save<T> {
    fn problem(&self, found: Result<Option<T>, &String>, unconfirmed: String) -> Option<String> {
        match found {
            Err(message) => Some(message.clone()),
            Ok(found) if self.expected.is_some() && found != self.expected => Some(unconfirmed),
            Ok(_) => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Saves {
    settings: HashMap<u32, Save<Settings>>,
    names: HashMap<u32, Save<Names>>,
}

impl Saves {
    pub(super) fn running(&self, serial: &str) -> bool {
        self.settings.values().any(|save| save.serial == serial)
            || self.names.values().any(|save| save.serial == serial)
    }

    pub(super) fn start_names(&mut self, query: u32, serial: &str, expected: Option<Names>) {
        let save = Save {
            serial: serial.to_owned(),
            expected,
            alarms: false,
        };
        self.names.insert(query, save);
    }

    pub(super) fn end(&mut self, query: u32) {
        self.settings.remove(&query);
    }

    pub(super) fn end_names(&mut self, query: u32) {
        self.names.remove(&query);
    }
}

pub(super) fn unconfirmed(alarms: bool) -> String {
    if alarms {
        tr(
            "The D5 NEXT alarm change is unconfirmed. The new settings may be active and may persist after a restart. Check cooling and read the pump again before making another change.",
        )
    } else {
        tr(
            "The D5 NEXT save is unconfirmed. Check cooling and read the pump again before making another change.",
        )
    }
}

impl Controller {
    pub(super) fn send_d5_save(&mut self, request: Request, query: u32) {
        if let Some(serial) = self.d5.serial.clone() {
            let keeps = matches!(request, Request::KeepD5NextProfile { .. });
            let save = Save {
                serial,
                expected: self.d5.draft.clone().filter(|_| !keeps),
                alarms: self.d5.view == Some(DeviceView::Alarms),
            };
            self.d5.saves.settings.insert(query, save);
        }
        self.send(request, Awaiting::D5Settings(query));
    }

    pub(super) fn lost_d5_saves(&mut self) -> Option<String> {
        let saves = std::mem::take(&mut self.d5.saves);
        if let Some(save) = saves.settings.values().next() {
            return Some(unconfirmed(save.alarms));
        }
        (!saves.names.is_empty()).then(super::names::unconfirmed)
    }

    fn on_d5_page(&self, serial: &str, query: u32) -> bool {
        self.d5.query == query && self.d5.serial.as_deref() == Some(serial)
    }

    fn on_d5_names_page(&self, serial: &str, query: u32) -> bool {
        self.d5.names.query == query
            && self.d5.serial.as_deref() == Some(serial)
            && self
                .window
                .upgrade()
                .is_some_and(|window| window.global::<App>().get_d5_names().saving)
    }

    pub(in crate::controller) fn d5_written(&mut self, serial: &str, query: u32) {
        let here = self.on_d5_page(serial, query)
            && matches!(self.d5.view, Some(DeviceView::Display | DeviceView::Rgbpx));
        let saves = &self.d5.saves.settings;
        let (Some(window), Some(snapshot), Some(settings)) = (
            self.window.upgrade().filter(|_| here),
            &mut self.d5.snapshot,
            saves.get(&query).and_then(|save| save.expected.as_ref()),
        ) else {
            return;
        };
        let app = window.global::<App>();
        let setup = app.get_d5_setup();
        if setup.written {
            return;
        }
        snapshot.settings = hex::encode(settings.as_report());
        let mut setup = D5Setup {
            written: true,
            review: false,
            session: query as i32,
            stored_lights: setup.lights.clone(),
            lights_changed: false,
            light_changes: Default::default(),
            ..setup
        };
        Group::Display.show(&mut setup, settings, settings);
        app.set_d5_setup(setup);
    }

    pub(super) fn late_d5_failure(&mut self, query: u32, message: &str) -> bool {
        let save = self.d5.saves.settings.remove(&query);
        let Some(save) = save.filter(|save| !self.on_d5_page(&save.serial, query)) else {
            return false;
        };
        self.end_late_d5_save(&save.serial, Some(message));
        true
    }

    pub(super) fn late_d5_names_failure(&mut self, query: u32, message: &str) -> bool {
        let save = self.d5.saves.names.remove(&query);
        let Some(save) = save.filter(|save| !self.on_d5_names_page(&save.serial, query)) else {
            return false;
        };
        self.end_late_d5_save(&save.serial, Some(message));
        true
    }

    pub(super) fn late_d5_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: &Result<Box<Snapshot>, String>,
    ) -> bool {
        let save = self.d5.saves.settings.get(&query);
        let Some(save) = save.filter(|s| s.serial == serial && !self.on_d5_page(serial, query))
        else {
            return false;
        };
        let current = result.as_ref().map(|snapshot| snapshot.current());
        let problem = save.problem(current, unconfirmed(save.alarms));
        self.d5.saves.end(query);
        self.end_late_d5_save(serial, problem.as_deref());
        true
    }

    pub(super) fn late_d5_names_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: &Result<Box<names::Snapshot>, String>,
    ) -> bool {
        let save = self.d5.saves.names.get(&query);
        let Some(save) =
            save.filter(|s| s.serial == serial && !self.on_d5_names_page(serial, query))
        else {
            return false;
        };
        let current = result.as_ref().map(|snapshot| snapshot.current());
        let problem = save.problem(current, super::names::unconfirmed());
        self.d5.saves.end_names(query);
        self.end_late_d5_save(serial, problem.as_deref());
        true
    }

    fn end_late_d5_save(&mut self, serial: &str, problem: Option<&str>) {
        if let Some(problem) = problem {
            self.problem(&trf(
                "{0}: {1}",
                &[&Family::D5_NEXT.source(serial).name, &problem],
            ));
        }
        let waiting = self.window.upgrade().is_some_and(|window| {
            let setup = window.global::<App>().get_d5_setup();
            setup.reading && setup.saving
        });
        if waiting && self.d5.serial.as_deref() == Some(serial) {
            self.read_d5();
        }
    }
}
