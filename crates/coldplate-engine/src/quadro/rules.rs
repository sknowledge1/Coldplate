use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::trf;
use coldplate_ipc::{Event, Request};

use super::{Folders, Watch};
use crate::readings::Source;
use crate::session::Session;

/// The client number of loads that a global profile asks for.
pub(super) const RULES: u64 = u64::MAX - 2;

const AGAIN: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum Step {
    Read,
    Load(u8),
}

#[derive(Default)]
pub(super) struct Rules {
    query: u32,
    running: BTreeMap<String, (u32, Step)>,
    /// When to try once more after another change was in the way.
    again: BTreeMap<String, Instant>,
    /// The QUADROs whose wait is in the event log.
    told: BTreeSet<String>,
    pub answers: Vec<Event>,
}

impl Rules {
    fn next(&mut self) -> u32 {
        self.query = self.query.wrapping_add(1);
        self.query
    }
}

fn note_load(session: &Session, serial: &str, profile: u8, report: Result<String, String>) {
    let name = Source::quadro(serial).name;
    match report {
        // i18n: a line of the event log; {0} is a device, QUADRO and its serial number, {1} the number of one of its profiles
        Ok(_) => session.note(&trf("{0} is on profile {1}.", &[&name, &profile])),
        // i18n: a line of the event log; {0} is the number of a device profile, {1} a device, QUADRO and its serial number, {2} is the error
        Err(problem) => session.warn(&trf(
            "Could not confirm profile {0} on {1}. Check the device before loading it again. {2}",
            &[&profile, &name, &problem],
        )),
    }
}

impl Watch {
    /// Takes the answers to the loads a global profile asked for. Names each QUADRO
    /// whose settings changed.
    pub fn profiles_loaded(
        &mut self,
        session: &mut Session,
        folders: &Folders,
        now: Instant,
    ) -> Vec<Event> {
        let mut changed = Vec::new();
        for answer in std::mem::take(&mut self.rules.answers) {
            let Event::QuadroSettings {
                serial,
                query,
                report,
                ..
            } = answer
            else {
                continue;
            };
            let Some((_, step)) = self
                .rules
                .running
                .remove(&serial)
                .filter(|at| at.0 == query)
            else {
                continue;
            };
            match (step, report) {
                (Step::Read, Ok(_)) => self.load_after_read(session, &serial, query, folders, now),
                (Step::Read, Err(_)) => {
                    self.rules.again.insert(serial, now + AGAIN);
                }
                (Step::Load(profile), report) => {
                    note_load(session, &serial, profile, report);
                    changed.push(Event::ReadAgain { serial });
                }
            }
        }
        changed
    }

    /// Notes how the last loads ended before the service does.
    pub fn loads_ended(&mut self, session: &Session) {
        for answer in std::mem::take(&mut self.rules.answers) {
            if let Event::QuadroSettings {
                serial,
                query,
                report,
                ..
            } = answer
                && let Some((number, Step::Load(profile))) = self.rules.running.remove(&serial)
                && number == query
            {
                note_load(session, &serial, profile, report);
            }
        }
    }

    fn load_after_read(
        &mut self,
        session: &mut Session,
        serial: &str,
        read: u32,
        folders: &Folders,
        now: Instant,
    ) {
        // Another global profile may have started since.
        let Some(profile) = session.quadro_profile(serial) else {
            return;
        };
        if self.jobs.contains_key(serial) {
            self.rules.again.insert(serial.to_owned(), now + AGAIN);
            return;
        }
        let query = self.rules.next();
        let load = Request::SwitchQuadroProfile {
            serial: serial.to_owned(),
            read,
            query,
            profile,
        };
        let result = self.settings(&load, RULES, folders);
        session.quadro_profile_chosen(serial);
        match result {
            Ok(()) => {
                let running = (query, Step::Load(profile));
                self.rules.running.insert(serial.to_owned(), running);
            }
            Err(problem) => {
                let name = Source::quadro(serial).name;
                // i18n: a line of the event log; {0} is the number of a device profile, {1} a device, QUADRO and its serial number, {2} is the reason
                session.warn(&trf(
                    "Profile {0} was not loaded on {1}. {2}",
                    &[&profile, &name, &problem],
                ));
            }
        }
    }

    /// Starts the loads that wait for a QUADRO, once it sends live readings.
    pub fn load_profiles(&mut self, session: &mut Session, folders: &Folders, now: Instant) {
        let waiting = session.quadros_to_load();
        self.rules.told.retain(|serial| waiting.contains(serial));
        for serial in waiting {
            if self.rules.running.contains_key(&serial) {
                continue;
            }
            if self.target(&serial).is_none() {
                if self.rules.told.insert(serial.clone()) {
                    let name = Source::quadro(&serial).name;
                    // i18n: a line of the event log; {0} is the number of a global profile, {1} a device, QUADRO and its serial number
                    session.note(&trf(
                        "Global profile {0} is waiting for {1} before loading a device profile.",
                        &[&session.automation().1, &name],
                    ));
                }
                continue;
            }
            let later = self.rules.again.get(&serial).is_some_and(|at| *at > now);
            if later || self.jobs.contains_key(&serial) {
                continue;
            }
            self.rules.again.remove(&serial);
            let query = self.rules.next();
            let read = Request::ReadQuadroSettings {
                serial: serial.clone(),
                query,
            };
            match self.settings(&read, RULES, folders) {
                Ok(()) => {
                    self.rules.running.insert(serial, (query, Step::Read));
                }
                Err(_) => {
                    self.rules.again.insert(serial, now + AGAIN);
                }
            }
        }
    }
}
