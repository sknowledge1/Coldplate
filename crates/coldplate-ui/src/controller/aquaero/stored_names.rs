use std::collections::BTreeMap;
use std::time::Instant;

use coldplate_ipc::aquaero::{DeviceNames, Names, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AQUAERO_CHANGES_SINCE, Request};
use coldplate_proto::aquaero::Model as Kind;
use slint::ComponentHandle;

use super::own_names::label;
use super::{Awaiting, Unit};
use crate::controller::Controller;
use crate::{App, AquaeroStoredNames, D5PageChange, DeviceView};

/// A request for names under way.
struct Asked {
    unit: Unit,
    query: u32,
    writes: bool,
}

/// What the page knows about the names an aquaero itself keeps. They come with a reading of its
/// settings, so the page waits for them like for any other reading.
#[derive(Default)]
pub(super) struct Stored {
    /// Whether the Names page is open, so that opening it reads once and no more.
    open: bool,
    names: Option<DeviceNames>,
    /// The number of the reading that brought the names. A write has to name it.
    read: u32,
    /// Whether the next reading of the page asks for the names too.
    wanted: bool,
    /// What the last write told, kept while the names are read again without the user asking.
    told: String,
    asked: Option<Asked>,
    /// Whether a page waits until the aquaero has answered a request another page left behind.
    blocks: bool,
    /// Whether a button was pressed while a name given here was still on its way to the service.
    renamed: bool,
}

impl Stored {
    pub(super) fn asked(&self, query: u32) -> Option<&Unit> {
        let asked = self.asked.as_ref().filter(|asked| asked.query == query);
        asked.map(|asked| &asked.unit)
    }

    pub(super) fn ask(&mut self, unit: Unit, query: u32, writes: bool) {
        self.wanted = false;
        if !writes {
            self.names = None;
        }
        self.asked = Some(Asked {
            unit,
            query,
            writes,
        });
    }

    pub(super) fn wanted(&self) -> bool {
        self.wanted
    }

    pub(super) fn blocks(&self) -> bool {
        self.blocks
    }

    /// Whether the service would refuse another reading of this aquaero for now.
    pub(super) fn holds_up(&mut self, unit: &Unit) -> bool {
        let asked = self.asked.as_ref();
        self.blocks = asked.is_some_and(|asked| asked.unit.serial == unit.serial);
        self.blocks
    }
}

fn row(key: &str, before: &str, after: &str) -> D5PageChange {
    D5PageChange {
        label: label(key).unwrap_or_else(|| key.to_owned()).into(),
        before: before.into(),
        after: after.into(),
        ..Default::default()
    }
}

type List = BTreeMap<String, String>;

fn in_order(names: &List) -> Vec<(&String, &String)> {
    let mut names: Vec<_> = names.iter().collect();
    names.sort_by_key(|(key, _)| Names::place(key));
    names
}

impl Controller {
    pub(super) fn has_stored_names(&self) -> bool {
        self.protocol >= AQUAERO_CHANGES_SINCE
            && self.aquaero.selected.as_ref().is_some_and(|unit| {
                !unit.read_only && Kind::from_hardware(unit.status.hardware) == Some(Kind::Aquaero6)
            })
    }

    /// The names are wanted when their page opens.
    pub(super) fn follow_stored_names(&mut self, app: &App) {
        let open = app.get_other_view() == DeviceView::Names && self.has_stored_names();
        let stored = &mut self.aquaero.stored;
        stored.wanted = open && (stored.wanted || !stored.open);
        stored.open = open;
        if !open {
            stored.told.clear();
        }
    }

    pub(super) fn close_stored_names(&mut self) {
        let stored = &mut self.aquaero.stored;
        (stored.open, stored.wanted, stored.blocks) = (false, false, false);
        stored.names = None;
        stored.told.clear();
        self.show_stored_names();
    }

    fn read_stored_names(&mut self) {
        let stored = &mut self.aquaero.stored;
        (stored.wanted, stored.told) = (true, String::new());
        self.renew_stored_names();
    }

    /// Reads the names if they are wanted, or if the page was read again without them. After a
    /// failed read only the user tries again.
    pub(super) fn renew_stored_names(&mut self) {
        let stored = &mut self.aquaero.stored;
        let known = stored.names.as_ref().filter(|n| !n.names.is_empty());
        let page = self.aquaero.page.as_ref();
        if let Some(names) = known
            && stored.open
            && !stored.wanted
            && page.is_some_and(|page| page.read != stored.read)
        {
            stored.wanted = true;
            stored.told.clone_from(&names.note);
        }
        if stored.wanted {
            self.request_aquaero();
            self.show_aquaero();
            self.show_stored_names();
        }
    }

    fn write_stored_names(&mut self, names: List) {
        let Some(unit) = self.aquaero.selected.clone() else {
            return;
        };
        let query = self.aquaero.next_query();
        let stored = &mut self.aquaero.stored;
        let Some(page) = (self.aquaero.page.as_mut()).filter(|page| {
            !page.busy()
                && page.reading.is_none()
                && page.read == stored.read
                && stored.asked.is_none()
        }) else {
            return;
        };
        page.reading = Some(query);
        let (serial, read) = (unit.serial.clone(), page.read);
        stored.ask(unit, query, true);
        let request = Request::WriteAquaeroNames {
            serial,
            read,
            query,
            names,
        };
        self.send(request, Awaiting::AquaeroSettings(query));
        self.show_aquaero();
        self.show_stored_names();
    }

    /// Takes the names out of an answer. Returns whether nothing else is left to do with it.
    pub(super) fn stored_names_result(
        &mut self,
        query: u32,
        result: &mut Result<Snapshot, String>,
    ) -> bool {
        let stored = &mut self.aquaero.stored;
        let Some(asked) = stored.asked.take_if(|asked| asked.query == query) else {
            return false;
        };
        let mut names = match result {
            Ok(snapshot) => snapshot.names.take().map(|n| *n).unwrap_or_default(),
            Err(problem) => DeviceNames::unread(problem.clone()),
        };
        let told = std::mem::take(&mut stored.told);
        if !asked.writes && names.note.is_empty() {
            names.note = told;
        }
        let blocks = std::mem::take(&mut stored.blocks);
        if blocks || Some(&asked.unit) != self.aquaero.selected.as_ref() {
            if asked.writes && !names.note.is_empty() {
                self.aquaero_problem(&asked.unit.serial, &names.note);
            }
            if blocks {
                self.aquaero.stored.wanted = self.aquaero.stored.open;
                self.request_aquaero();
                self.show_aquaero();
                self.show_stored_names();
            }
            return false;
        }
        // A change that waited would save names nobody has checked yet.
        if result.is_err()
            && asked.writes
            && let Some(page) = &mut self.aquaero.page
            && page.holds_back()
        {
            page.undo(Instant::now());
            super::super::quadro::add_unsent(&mut names.note);
            self.aquaero.lost = true;
        }
        let stored = &mut self.aquaero.stored;
        // Opening the page while names were written asks for nothing that this answer lacks.
        stored.wanted = false;
        let unseen = (asked.writes && !stored.open).then(|| names.note.clone());
        (stored.names, stored.read) = (Some(names), query);
        if let Some(note) = unseen.filter(|note| !note.is_empty()) {
            self.aquaero_problem(&asked.unit.serial, &note);
        }
        self.show_stored_names();
        let failed = result.is_err();
        if failed {
            // The settings are read again without the names.
            self.aquaero.opening = None;
            if let Some(page) = &mut self.aquaero.page {
                page.reading = None;
            }
            self.request_aquaero();
            self.show_aquaero();
        }
        failed
    }

    pub(super) fn stored_names_lost(&mut self) {
        let asked = self.aquaero.stored.asked.take();
        if asked.is_some_and(|asked| asked.writes) {
            self.problem(&tr(
                "The service disconnected while it wrote names to the aquaero. Read the names again.",
            ));
        }
    }

    pub(in crate::controller) fn change_stored_names(&mut self, action: &str) {
        let Some(unit) = self.aquaero.selected.clone() else {
            return;
        };
        // The list the button belongs to does not have that name yet. Clicking the button is what
        // ends the typing in a field.
        let naming = |awaiting: &Awaiting| matches!(awaiting, Awaiting::AquaeroName);
        self.aquaero.stored.renamed =
            matches!(action, "write" | "keep" | "take" | "use") && self.awaiting.iter().any(naming);
        if self.aquaero.stored.renamed {
            self.show_stored_names();
            return;
        }
        let here = self.aquaero_names(&unit.serial);
        let stored = self.aquaero.stored.names.as_ref();
        match (action, stored) {
            ("read", _) => self.read_stored_names(),
            ("write", Some(stored)) => {
                self.write_stored_names(stored.differences(&here).missing);
            }
            ("keep", Some(stored)) => {
                self.write_stored_names(stored.differences(&here).replacing());
            }
            ("restore", Some(stored)) if !stored.previous.is_empty() => {
                let names = stored.previous.clone();
                self.write_stored_names(names);
            }
            ("use", Some(stored)) => {
                for (key, name) in stored.differences(&here).unused {
                    self.name_aquaero(&unit.serial, &key, &name);
                }
            }
            ("take", Some(stored)) => {
                let theirs: Vec<_> = stored
                    .differences(&here)
                    .other
                    .into_keys()
                    .filter_map(|key| Some((stored.names.get(&key)?.text.clone(), key)))
                    .collect();
                for (name, key) in theirs {
                    self.name_aquaero(&unit.serial, &key, &name);
                }
            }
            _ => {}
        }
    }

    pub(super) fn show_stored_names(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let Some(unit) = self
            .aquaero
            .selected
            .as_ref()
            .filter(|_| self.has_stored_names())
        else {
            app.set_aquaero_stored_names(AquaeroStoredNames::default());
            return;
        };
        let here = self.aquaero_names(&unit.serial);
        let stored = &self.aquaero.stored;
        let writing = stored.asked.as_ref().is_some_and(|asked| asked.writes);
        let mut shown = AquaeroStoredNames {
            shown: true,
            reading: !writing && (stored.wanted || stored.asked.is_some()),
            writing,
            ..Default::default()
        };
        if let Some(stored) = &self.aquaero.stored.names {
            let there = |key: &str| {
                let name = stored.names.get(key);
                name.map(|name| name.text.as_str()).unwrap_or_default()
            };
            shown.ready = !stored.names.is_empty();
            shown.note = if self.aquaero.stored.renamed {
                tr("You have just changed a name. Check the list and press the button again.")
                    .into()
            } else {
                stored.note.as_str().into()
            };
            let rows = |names: &List| {
                in_order(names)
                    .into_iter()
                    .map(|(key, name)| row(key, there(key), name))
                    .collect::<Vec<_>>()
                    .as_slice()
                    .into()
            };
            let found = stored.differences(&here);
            shown.missing = rows(&found.missing);
            shown.other = rows(&found.other);
            shown.previous = rows(&stored.previous);
            shown.unused = in_order(&found.unused)
                .into_iter()
                .map(|(key, name)| row(key, "—", name))
                .collect::<Vec<_>>()
                .as_slice()
                .into();
            shown.can_replace = !found.replacing().is_empty();
            let refused = |other: bool| {
                in_order(&found.refused)
                    .into_iter()
                    .filter(|(key, _)| found.other.contains_key(*key) == other)
                    .map(|(key, why)| {
                        let name = label(key).unwrap_or_else(|| key.clone());
                        // i18n: {0} is a sensor or output, {1} why its name cannot be stored
                        trf("{0}: {1}", &[&name, why])
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
                    .into()
            };
            shown.refused = refused(false);
            shown.other_refused = refused(true);
        }
        app.set_aquaero_stored_names(shown);
    }
}
