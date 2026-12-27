use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{
    Aquaero4Change, Aquaero4Edit, Aquaero4Names as Stored, Aquaero4Outcome, Aquaero4Rename,
    Aquaero4Status, Request,
};
use coldplate_proto::aquaero4::stored_name;
use slint::{ComponentHandle, Model, SharedString};

use super::{Awaiting, Controller};
use crate::{App, Aquaero4Name, Aquaero4Names, D5PageChange, DeviceView, OtherDevice};

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    query: u32,
    stored: Option<Stored>,
    live: u64,
    moved: bool,
    interrupted: bool,
}

fn label(sensor: usize) -> String {
    trf("Sensor {0}", &[&(sensor + 1)])
}

fn quoted(name: &str) -> SharedString {
    if name.trim().is_empty() {
        tr("default label").into()
    } else {
        // i18n: {0} is a name the user gave, in the quotation marks of the language
        trf("“{0}”", &[&name.trim()]).into()
    }
}

fn problem(row: &Aquaero4Name) -> SharedString {
    if row.value == row.saved {
        return SharedString::default();
    }
    stored_name(&row.value)
        .err()
        .map(|error| error.to_string().into())
        .unwrap_or_default()
}

fn changed(row: &Aquaero4Name) -> bool {
    row.value.trim() != row.saved.as_str()
}

fn drafted(names: &Aquaero4Names) -> Vec<Aquaero4Rename> {
    names
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| changed(row))
        .map(|(sensor, row)| Aquaero4Rename {
            sensor,
            name: row.value.trim().into(),
        })
        .collect()
}

fn listed(names: &Aquaero4Names, renames: &[Aquaero4Rename]) -> Vec<D5PageChange> {
    renames
        .iter()
        .filter_map(|rename| {
            let row = names.rows.row_data(rename.sensor)?;
            Some(D5PageChange {
                label: row.label,
                before: quoted(&row.saved),
                after: quoted(&rename.name),
                ..Default::default()
            })
        })
        .collect()
}

fn lost(stored: &Stored) -> SharedString {
    let names: Vec<_> = stored
        .lost
        .iter()
        .map(|lost| quoted(&lost.name).to_string())
        .collect();
    if names.is_empty() {
        return SharedString::default();
    }
    // i18n: {0} is one or more new names of sensors, in quotation marks
    trf(
        "The aquaero has its old name again and lost {0}. It may have been without power before the save took effect.",
        &[&names.join(", ")],
    )
    .into()
}

impl Controller {
    pub(super) fn clear_aquaero4(&mut self) {
        if self.aquaero4.serial.take().is_none() {
            return;
        }
        self.aquaero4.stored = None;
        self.aquaero4.interrupted = false;
        let Some(window) = self.window.upgrade() else {
            return;
        };
        window
            .global::<App>()
            .set_aquaero4_names(Aquaero4Names::default());
    }

    pub(super) fn disconnect_aquaero4(&mut self) {
        let saving = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<App>().get_aquaero4_names().saving);
        if saving {
            self.problem(&tr(
                "The connection to the Coldplate service was lost while it changed the aquaero 4. Read the names again before you change them.",
            ));
        }
        self.clear_aquaero4();
    }

    pub(super) fn follow_aquaero4(
        &mut self,
        app: &App,
        selected: Option<&OtherDevice>,
        status: Option<&Aquaero4Status>,
    ) {
        let (Some(device), Some(status)) = (
            selected.filter(|device| {
                device.aquaero4
                    && app.get_service_connected()
                    && app.get_can_name_aquaero4()
                    && app.get_other_view() == DeviceView::Sensors
            }),
            status,
        ) else {
            return self.clear_aquaero4();
        };
        if self.aquaero4.serial.as_deref() != Some(device.serial.as_str()) {
            self.clear_aquaero4();
            self.aquaero4.serial = Some(device.serial.to_string());
            self.aquaero4.live = status.settings_mark;
            return self.read_aquaero4_names();
        }
        if self.aquaero4.live != status.settings_mark {
            self.aquaero4.live = status.settings_mark;
            let shown = app.get_aquaero4_names();
            self.aquaero4.moved = shown.reading || shown.saving;
            if !self.aquaero4.moved {
                self.renew_aquaero4_names();
            }
        }
    }

    fn renew_aquaero4_names(&mut self) {
        let known = self.aquaero4.stored.as_ref().map(|n| n.settings_mark);
        if known != Some(self.aquaero4.live) {
            self.read_aquaero4_names();
        }
    }

    fn read_aquaero4_names(&mut self) {
        let (Some(window), Some(serial)) = (self.window.upgrade(), self.aquaero4.serial.clone())
        else {
            return;
        };
        let query = self.aquaero4.query.wrapping_add(1);
        self.aquaero4.query = query;
        self.aquaero4.moved = false;
        let app = window.global::<App>();
        let shown = app.get_aquaero4_names();
        self.aquaero4.interrupted |= !shown.review.is_empty();
        app.set_aquaero4_names(Aquaero4Names {
            session: query as i32,
            reading: true,
            rows: shown.rows,
            lost: shown.lost,
            previous: shown.previous,
            unsaved: shown.unsaved,
            save_unsure: shown.save_unsure,
            ..Default::default()
        });
        self.send(
            Request::ReadAquaero4Names { serial, query },
            Awaiting::Aquaero4Names(query),
        );
    }

    fn resting_aquaero4(&self) -> Option<(crate::AppWindow, Aquaero4Names)> {
        let window = self.window.upgrade()?;
        let names = window.global::<App>().get_aquaero4_names();
        (self.aquaero4.stored.is_some() && names.ready && !names.reading && !names.saving)
            .then_some((window, names))
    }

    pub(super) fn edit_aquaero4_name(&mut self, sensor: i32, name: SharedString) {
        let Some((window, names)) = self.resting_aquaero4() else {
            return;
        };
        let Some(mut row) = names.rows.row_data(sensor as usize) else {
            return;
        };
        if !names.review.is_empty() {
            return;
        }
        row.value = name;
        row.problem = problem(&row);
        names.rows.set_row_data(sensor as usize, row);
        Self::show_aquaero4_draft(&window.global::<App>(), names);
    }

    fn show_aquaero4_draft(app: &App, mut names: Aquaero4Names) {
        names.changes = listed(&names, &drafted(&names)).as_slice().into();
        names.warning = names
            .rows
            .iter()
            .find(|row| !row.problem.is_empty())
            .map(|row| trf("{0}: {1}", &[&row.label, &row.problem]).into())
            .unwrap_or_default();
        app.set_aquaero4_names(names);
    }

    pub(super) fn change_aquaero4_names(&mut self, action: &str) {
        if action == "read" {
            return self.read_aquaero4_names();
        }
        let (Some((window, mut names)), Some(stored)) =
            (self.resting_aquaero4(), self.aquaero4.stored.clone())
        else {
            return;
        };
        let app = window.global::<App>();
        match action {
            "review" if names.warning.is_empty() && names.changes.row_count() > 0 => {
                names.review = "rename".into();
            }
            "restore" if !stored.previous.is_empty() => {
                names.changes = listed(&names, &stored.previous).as_slice().into();
                names.review = "restore".into();
            }
            "save" if stored.unsaved => {
                names.changes = Default::default();
                names.review = "save".into();
            }
            "discard" => {
                for (index, mut row) in names.rows.iter().enumerate() {
                    row.value = row.saved.clone();
                    row.problem = SharedString::default();
                    names.rows.set_row_data(index, row);
                }
                return Self::show_aquaero4_draft(&app, names);
            }
            "back" => {
                names.review = SharedString::default();
                return Self::show_aquaero4_draft(&app, names);
            }
            "confirm" => return self.send_aquaero4_names(&app, names),
            _ => return,
        }
        app.set_aquaero4_names(names);
    }

    fn send_aquaero4_names(&mut self, app: &App, mut names: Aquaero4Names) {
        let Some(serial) = self.aquaero4.serial.clone() else {
            return;
        };
        let change = match names.review.as_str() {
            "rename" => Aquaero4Change::Rename(drafted(&names)),
            "restore" => Aquaero4Change::Restore,
            "save" => Aquaero4Change::Save,
            _ => return,
        };
        let read = self.aquaero4.query;
        let query = read.wrapping_add(1);
        self.aquaero4.query = query;
        self.aquaero4.moved = false;
        names.review = SharedString::default();
        names.changes = Default::default();
        names.note = SharedString::default();
        names.saved = false;
        names.saving = true;
        app.set_aquaero4_names(names);
        self.send(
            Request::SetAquaero4Names {
                serial,
                query,
                edit: Aquaero4Edit { read, change },
            },
            Awaiting::Aquaero4Names(query),
        );
    }

    pub(super) fn aquaero4_names_failed(&mut self, query: u32, message: &str) {
        if self.aquaero4.serial.is_none() || self.aquaero4.query != query {
            return self.problem(message);
        }
        self.aquaero4.stored = None;
        self.aquaero4.interrupted = false;
        if let Some(window) = self.window.upgrade() {
            window.global::<App>().set_aquaero4_names(Aquaero4Names {
                session: query as i32,
                note: message.into(),
                ..Default::default()
            });
        }
    }

    pub(super) fn aquaero4_names_answer(
        &mut self,
        serial: &str,
        query: u32,
        outcome: Option<Aquaero4Outcome>,
        note: String,
        names: Option<Stored>,
    ) {
        if self.aquaero4.serial.as_deref() != Some(serial) || self.aquaero4.query != query {
            if outcome.is_some() && !note.is_empty() {
                self.problem(&note);
            }
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let Some(stored) = names else {
            return self.aquaero4_names_failed(query, &note);
        };
        let app = window.global::<App>();
        let draft = app.get_aquaero4_names().rows;
        let kept = matches!(outcome, None | Some(Aquaero4Outcome::NotChanged));
        let interrupted = std::mem::take(&mut self.aquaero4.interrupted);
        let note = if interrupted && note.is_empty() {
            tr("A setting changed on the aquaero. Its names were read again.")
        } else {
            note
        };
        let rows: Vec<_> = stored
            .sensors
            .iter()
            .enumerate()
            .map(|(sensor, name)| {
                let mut row = Aquaero4Name {
                    label: label(sensor).into(),
                    saved: name.as_str().into(),
                    value: name.as_str().into(),
                    problem: SharedString::default(),
                };
                if let Some(old) = draft
                    .row_data(sensor)
                    .filter(|old| kept && old.saved == row.saved)
                {
                    row.value = old.value;
                    row.problem = problem(&row);
                }
                row
            })
            .collect();
        let shown = Aquaero4Names {
            session: query as i32,
            ready: true,
            rows: rows.as_slice().into(),
            note: note.into(),
            saved: outcome == Some(Aquaero4Outcome::SaveSent),
            lost: lost(&stored),
            previous: !stored.previous.is_empty(),
            unsaved: stored.unsaved,
            save_unsure: stored.save_unsure,
            ..Default::default()
        };
        self.aquaero4.stored = Some(stored);
        Self::show_aquaero4_draft(&app, shown);
        if std::mem::take(&mut self.aquaero4.moved) {
            self.renew_aquaero4_names();
        }
    }
}
