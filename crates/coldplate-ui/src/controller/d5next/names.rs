use coldplate_ipc::Request;
use coldplate_ipc::d5next::backup::Backup;
use coldplate_ipc::d5next::names::{Change, Edit, Snapshot, can_undo, changes, kept};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{NameSlot, Names, Settings};
use coldplate_proto::octo::NameError;
use slint::{ComponentHandle, Model, SharedString};

use super::super::{Awaiting, Controller, name_error};
use super::page::Group;
use super::reviews;
use crate::{App, D5Name, D5Names, D5PageChange, DeviceView};

#[derive(Default)]
pub(super) struct State {
    pub(super) query: u32,
    snapshot: Option<Box<Snapshot>>,
    held: Option<Settings>,
}

impl State {
    pub(super) fn current(&self) -> Option<Names> {
        self.snapshot.as_ref()?.current()
    }

    fn forget(&mut self) {
        self.snapshot = None;
        self.held = None;
    }
}

fn default_label(slot: NameSlot) -> String {
    match slot {
        NameSlot::Fan => tr("Fan"),
        NameSlot::Pump => tr("Pump"),
        NameSlot::LedController => trf("LED controller {0}", &[&1]),
        NameSlot::Coolant => tr("Coolant"),
        NameSlot::Flow => tr("Flow"),
        NameSlot::Strip => tr("RGBpx strip"),
        NameSlot::SoftwareSensor(index) => trf("Software sensor {0}", &[&(index + 1)]),
    }
}

fn rows(names: Option<&Names>) -> Vec<D5Name> {
    NameSlot::all()
        .map(|slot| {
            let label: SharedString = default_label(slot).into();
            let saved = names.map(|names| names.get(slot)).unwrap_or_default();
            let given = saved.trim();
            D5Name {
                shown: if given.is_empty() || given.chars().any(char::is_control) {
                    label.clone()
                } else {
                    given.into()
                },
                label,
                value: saved.as_str().into(),
                saved: saved.into(),
                locked: names.is_some_and(|names| !can_undo(names, slot)),
                ..Default::default()
            }
        })
        .collect()
}

fn problem(error: NameError) -> String {
    sentence(&match error {
        NameError::TooLong { .. } => error.to_string(),
        NameError::UnsupportedCharacter(_) => name_error(error),
    })
}

fn refused(names: &mut Names, slot: NameSlot, saved: &str, name: &str) -> SharedString {
    if name == saved {
        return SharedString::default();
    }
    names
        .set(slot, name)
        .err()
        .map(|error| problem(error).into())
        .unwrap_or_default()
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let mut whole: String = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default();
    if whole.ends_with(char::is_alphanumeric) {
        whole.push('.');
    }
    whole
}

fn quoted(name: &str) -> SharedString {
    if name.is_empty() {
        tr("default label").into()
    } else {
        // i18n: {0} is a name the user gave, in the quotation marks of the language
        trf("“{0}”", &[&name]).into()
    }
}

fn drafted(names: &D5Names) -> Vec<Change> {
    NameSlot::all()
        .zip(names.rows.iter())
        .filter(|(_, row)| row.value != row.saved)
        .map(|(slot, row)| Change {
            slot: slot.to_string(),
            name: row.value.into(),
        })
        .collect()
}

fn fill(names: &D5Names, value: impl Fn(NameSlot, &D5Name) -> SharedString) {
    for (index, slot) in NameSlot::all().enumerate() {
        if let Some(mut row) = names.rows.row_data(index) {
            row.value = value(slot, &row);
            row.problem = SharedString::default();
            names.rows.set_row_data(index, row);
        }
    }
}

fn propose(names: &D5Names, changes: &[Change]) {
    fill(names, |slot, row| {
        changes
            .iter()
            .find(|change| change.slot == slot.to_string())
            .map_or_else(|| row.saved.clone(), |change| change.name.as_str().into())
    });
}

fn named_on(view: DeviceView) -> bool {
    matches!(
        view,
        DeviceView::Pump
            | DeviceView::Fans
            | DeviceView::Sensors
            | DeviceView::Rgbpx
            | DeviceView::Details
    )
}

impl Controller {
    pub(super) fn drop_d5_names(&mut self, ready: bool) {
        self.d5.names.forget();
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if self.d5.serial.is_none() {
            return app.set_d5_names(D5Names::default());
        }
        let shown = app.get_d5_names();
        fill(&shown, |_, row| row.saved.clone());
        app.set_d5_names(D5Names {
            session: shown.session,
            ready: ready && shown.ready,
            rows: if shown.rows.row_count() == 0 {
                rows(None).as_slice().into()
            } else {
                shown.rows
            },
            ..Default::default()
        });
    }

    pub(super) fn read_d5_names(&mut self) {
        let (Some(window), Some(serial)) = (self.window.upgrade(), self.d5.serial.clone()) else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_name_d5() || !self.d5.view.is_some_and(named_on) {
            return;
        }
        self.d5.names.query = self.d5.names.query.wrapping_add(1);
        let query = self.d5.names.query;
        app.set_d5_names(D5Names {
            reading: true,
            ..app.get_d5_names()
        });
        self.send(
            Request::ReadD5NextNames { serial, query },
            Awaiting::D5Names(query),
        );
    }

    pub(super) fn renaming_d5(&self, app: &App) -> bool {
        let names = app.get_d5_names();
        names.saving || names.changes.row_count() > 0
    }

    fn d5_names(&self) -> Option<(crate::AppWindow, D5Names)> {
        let window = self.window.upgrade()?;
        let app = window.global::<App>();
        let (names, setup) = (app.get_d5_names(), app.get_d5_setup());
        let clean = self.d5.draft.as_ref().is_none_or(|draft| {
            self.d5.snapshot.as_ref().and_then(|s| s.current()).as_ref() == Some(draft)
        });
        (app.get_can_name_d5()
            && app.get_service_connected()
            && self.d5.view == Some(app.get_other_view())
            && self.d5.names.snapshot.is_some()
            && names.ready
            && !names.reading
            && !names.saving
            && setup.firmware > 0
            && !setup.reading
            && !setup.review
            && clean)
            .then_some((window, names))
    }

    pub(in crate::controller) fn edit_d5_name(&mut self, index: i32, name: SharedString) {
        let (Some((window, names)), Some(mut current)) = (self.d5_names(), self.d5.names.current())
        else {
            return;
        };
        let (Some(slot), Some(mut row)) = (
            NameSlot::all().nth(index as usize),
            names.rows.row_data(index as usize),
        ) else {
            return;
        };
        if names.review || row.locked {
            return;
        }
        row.problem = refused(&mut current, slot, &row.saved, &name);
        row.value = name;
        names.rows.set_row_data(index as usize, row);
        self.show_d5_names(&window.global::<App>(), names, false);
    }

    pub(in crate::controller) fn try_d5_name(&mut self, index: i32, name: &str) -> SharedString {
        let Some(((_, names), mut current)) = self.d5_names().zip(self.d5.names.current()) else {
            return tr("Read the D5 NEXT names again.").into();
        };
        NameSlot::all()
            .nth(index as usize)
            .zip(names.rows.row_data(index as usize))
            .map(|(slot, row)| refused(&mut current, slot, &row.saved, name))
            .unwrap_or_default()
    }

    pub(super) fn lost_d5_names(&self, app: &App) -> Option<String> {
        (app.get_d5_names().changes.row_count() > 0).then(|| {
            tr("Lost the connection to the Coldplate service. The unsaved D5 NEXT names were discarded.")
        })
    }

    pub(in crate::controller) fn change_d5_names(&mut self, action: &str) {
        if action == "save" {
            return self.save_d5_names();
        }
        let (Some((window, names)), Some(snapshot)) = (self.d5_names(), &self.d5.names.snapshot)
        else {
            return;
        };
        match action {
            "discard" => fill(&names, |_, row| row.saved.clone()),
            "previous" => propose(&names, &snapshot.previous),
            "original" => propose(&names, &snapshot.original),
            _ => (),
        }
        self.show_d5_names(&window.global::<App>(), names, reviews(action));
    }

    fn show_d5_names(&mut self, app: &App, mut names: D5Names, review: bool) {
        let mut warning = String::new();
        let listed: Vec<_> = names
            .rows
            .iter()
            .filter(|row| row.value != row.saved)
            .map(|row| {
                if warning.is_empty() && !row.problem.is_empty() {
                    warning = trf("{0}: {1}", &[&row.label, &row.problem]);
                }
                D5PageChange {
                    label: row.label,
                    before: quoted(&row.saved),
                    after: quoted(&row.value),
                    ..Default::default()
                }
            })
            .collect();
        if listed.is_empty() {
            self.release_d5_settings();
        } else if self.d5.names.held.is_none() {
            self.d5.names.held = self.d5.draft.take();
        }
        if warning.is_empty()
            && !listed.is_empty()
            && let Some(state) = &self.d5.snapshot
            && let Some(settings) = state.current()
        {
            warning = state.check_coolant(&settings).err().unwrap_or_default();
        }
        names.saved = false;
        names.review = review && warning.is_empty() && !listed.is_empty();
        names.warning = warning.into();
        names.changes = listed.as_slice().into();
        app.set_d5_names(names);
    }

    fn release_d5_settings(&mut self) {
        if let Some(settings) = self.d5.names.held.take() {
            self.d5.draft = Some(settings);
        }
    }

    fn save_d5_names(&mut self) {
        let (Some((window, names)), Some(snapshot), Some(serial)) = (
            self.d5_names(),
            &self.d5.names.snapshot,
            self.d5.serial.clone(),
        ) else {
            return;
        };
        let edit = Edit {
            read: self.d5.names.query,
            names: drafted(&names),
        };
        if !names.review || snapshot.renamed(&edit.names).is_err() {
            return;
        }
        let query = self.d5.names.query.wrapping_add(1);
        self.d5.names.query = query;
        window.global::<App>().set_d5_names(D5Names {
            saving: true,
            ..names
        });
        let expected = snapshot.renamed(&edit.names).ok();
        self.d5.saves.start_names(query, &serial, expected);
        self.send(
            Request::SetD5NextNames {
                serial,
                query,
                edit,
            },
            Awaiting::D5Names(query),
        );
    }

    pub(in crate::controller) fn d5_names_failure(&mut self, query: u32, message: String) {
        if self.late_d5_names_failure(query, &message)
            || self.d5.serial.is_none()
            || self.d5.names.query != query
        {
            return;
        }
        self.release_d5_settings();
        self.drop_d5_names(false);
        if let Some(window) = self.window.upgrade() {
            let app = window.global::<App>();
            app.set_d5_names(D5Names {
                problem: sentence(&message).into(),
                ..app.get_d5_names()
            });
        }
        self.show_d5_backup();
    }

    pub(in crate::controller) fn d5_names_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Box<Snapshot>, String>,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if self.late_d5_names_answer(serial, query, &result) {
            return;
        }
        let app = window.global::<App>();
        let shown = app.get_d5_names();
        if self.d5.serial.as_deref() != Some(serial)
            || self.d5.names.query != query
            || !(shown.reading || shown.saving)
        {
            return;
        }
        let snapshot = match result {
            Err(message) => return self.d5_names_failure(query, message),
            Ok(value) => value,
        };
        let same = self.d5.snapshot.as_ref().is_some_and(|state| {
            state.firmware == snapshot.firmware
                && state.power_cycles == snapshot.power_cycles
                && state.settings == snapshot.settings
        });
        let expected = self
            .d5
            .names
            .snapshot
            .as_ref()
            .and_then(|old| old.renamed(&drafted(&shown)).ok());
        let Some(current) = snapshot.current().filter(|_| same) else {
            return self.d5_names_failure(
                query,
                if shown.saving {
                    unconfirmed()
                } else {
                    tr("The D5 NEXT changed or disconnected. Read its settings again.")
                },
            );
        };
        if shown.saving && expected.as_ref() != Some(&current) {
            return self.d5_names_failure(query, unconfirmed());
        }
        self.d5.saves.end_names(query);
        self.release_d5_settings();
        app.set_d5_names(D5Names {
            session: query as i32,
            ready: true,
            saved: shown.saving,
            rows: rows(Some(&current)).as_slice().into(),
            previous: !snapshot.previous.is_empty(),
            original: !snapshot.original.is_empty(),
            ..Default::default()
        });
        self.d5.names.snapshot = Some(snapshot);
        self.show_d5_backup();
    }

    pub(super) fn d5_names_missing(&self, app: &App) -> Option<String> {
        let shown = app.get_d5_names();
        if !app.get_can_name_d5() {
            Some(tr(
                "A new backup leaves out the names. Update the Coldplate service to include them.",
            ))
        } else if shown.reading || self.d5.names.snapshot.is_some() {
            None
        } else {
            Some(trf(
                "A new backup leaves out the names, because Coldplate could not read them. {0}",
                &[&shown.problem],
            ))
        }
    }

    pub(super) fn d5_names_in(&self, app: &App, file: &Backup) -> Result<Vec<Change>, String> {
        let saved = file
            .names
            .as_ref()
            .ok_or_else(|| tr("This backup has no names. The names on the D5 NEXT stay."))?;
        if !app.get_can_name_d5() {
            return Err(tr(
                "Update the Coldplate service to read and change D5 NEXT names.",
            ));
        }
        let current = self
            .d5
            .names
            .current()
            .ok_or_else(|| tr("Read the D5 NEXT names again."))?;
        let changes = changes(&current, saved);
        if !changes.is_empty()
            && let Some(state) = &self.d5.snapshot
            && let Some(settings) = state.current()
        {
            state.check_coolant(&settings)?;
        }
        Ok(changes)
    }

    pub(super) fn d5_names_kept(&self, file: &Backup) -> Option<String> {
        let current = self.d5.names.current()?;
        (kept(&current, file.names.as_ref()?) > 0).then(|| {
            tr("Names with characters Coldplate could not put back exactly stay as they are on the D5 NEXT.")
        })
    }

    pub(super) fn preview_d5_names(&mut self, app: &App, changes: &[Change]) {
        let Some((snapshot, settings)) = self
            .d5
            .snapshot
            .as_ref()
            .and_then(|snapshot| Some((snapshot, snapshot.current()?)))
        else {
            return;
        };
        let mut setup = app.get_d5_setup();
        Group::Sensors.open(&mut setup, snapshot, &settings);
        app.set_d5_setup(setup);
        self.d5.draft = Some(settings);
        self.d5.view = Some(DeviceView::Sensors);
        app.set_other_view(DeviceView::Sensors);
        propose(&app.get_d5_names(), changes);
        self.change_d5_names("review");
    }
}

pub(super) fn unconfirmed() -> String {
    tr(
        "The D5 NEXT names are unconfirmed. They may persist after a restart, and so may an earlier unconfirmed pump change. Check cooling and read the pump again before making another change.",
    )
}
