use std::collections::BTreeMap;

use coldplate_ipc::aquaero::{DeviceNames, Names, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{AQUAERO_CHANGES_SINCE, Request};
use coldplate_proto::aquaero::Model as Kind;
use slint::ComponentHandle;

use super::own_names::label;
use super::{Awaiting, Unit};
use crate::controller::Controller;
use crate::{App, AquaeroSetup, AquaeroStoredNames, D5PageChange, DeviceView};

/// What the page knows about the names an aquaero itself keeps.
#[derive(Default)]
pub(super) struct Stored {
    /// Whether the Names page is open, so that opening it reads once and no more.
    open: bool,
    names: Option<DeviceNames>,
    /// The aquaero a request under way is for, and whether it writes.
    asked: Option<(Unit, bool)>,
    /// Whether a button was pressed while a name given here was still on its way to the service.
    renamed: bool,
}

impl Stored {
    pub(super) fn asked(&self) -> Option<&Unit> {
        self.asked.as_ref().map(|(unit, _)| unit)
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

    /// Reads the names when their page opens.
    pub(super) fn follow_stored_names(&mut self, app: &App) {
        let open = app.get_other_view() == DeviceView::Names && self.has_stored_names();
        if open && !self.aquaero.stored.open {
            // The service refuses a second kind of read while the settings are on their way.
            if app.get_aquaero_setup().reading || app.get_aquaero_setup().writing {
                return;
            }
            self.read_stored_names();
        }
        self.aquaero.stored.open = open;
    }

    pub(super) fn close_stored_names(&mut self) {
        self.aquaero.stored.open = false;
        self.aquaero.stored.names = None;
        self.show_stored_names();
    }

    fn read_stored_names(&mut self) {
        self.ask_stored_names(None);
    }

    /// Reads again what the open page shows, after another window changed the aquaero. After a
    /// failed read only the user tries again.
    pub(super) fn renew_stored_names(&mut self) -> bool {
        let stored = &self.aquaero.stored;
        let known = stored.names.as_ref().is_some_and(|n| !n.names.is_empty());
        let open = stored.open && known;
        if open {
            self.read_stored_names();
        }
        open
    }

    fn ask_stored_names(&mut self, names: Option<List>) {
        let Some(unit) = self.aquaero.selected.clone() else {
            return;
        };
        if self.aquaero.stored.asked.is_some() || self.aquaero.writing.is_some() {
            return;
        }
        let (serial, read) = (unit.serial.clone(), self.aquaero.query);
        self.aquaero.stored.asked = Some((unit, names.is_some()));
        if names.is_none() {
            self.aquaero.stored.names = None;
        }
        self.start_aquaero_query();
        if let Some(window) = self.window.upgrade() {
            window.global::<App>().set_aquaero_setup(AquaeroSetup {
                reading: names.is_none(),
                writing: names.is_some(),
                ..Default::default()
            });
        }
        let query = self.aquaero.query;
        let request = match names {
            Some(names) => Request::WriteAquaeroNames {
                serial,
                read,
                query,
                names,
            },
            None => Request::ReadAquaeroNames { serial, query },
        };
        self.send(request, Awaiting::AquaeroSettings(query));
        self.show_stored_names();
    }

    pub(super) fn stored_names_answered(&mut self, snapshot: &mut Snapshot) {
        if self.aquaero.stored.asked.take().is_some() {
            self.aquaero.stored.names = snapshot.names.take().map(|names| *names);
        }
        self.show_stored_names();
    }

    /// Whether the failed request was one for names.
    pub(super) fn stored_names_failed(&mut self, problem: &str) -> bool {
        let Some((unit, _)) = self.aquaero.stored.asked.take() else {
            return false;
        };
        if Some(&unit) == self.aquaero.selected.as_ref() {
            self.aquaero.stored.names = Some(DeviceNames::unread(problem.to_owned()));
        } else {
            self.problem(problem);
        }
        self.show_stored_names();
        true
    }

    pub(super) fn stored_names_lost(&mut self) {
        if let Some((_, true)) = self.aquaero.stored.asked.take() {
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
                self.ask_stored_names(Some(stored.differences(&here).missing));
            }
            ("keep", Some(stored)) => {
                self.ask_stored_names(Some(stored.differences(&here).replacing()));
            }
            ("restore", Some(stored)) if !stored.previous.is_empty() => {
                let names = stored.previous.clone();
                self.ask_stored_names(Some(names));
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
        let asked = self
            .aquaero
            .stored
            .asked
            .as_ref()
            .map(|(_, writes)| *writes);
        let mut shown = AquaeroStoredNames {
            shown: true,
            reading: asked == Some(false),
            writing: asked == Some(true),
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
