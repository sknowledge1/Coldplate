mod editor;

use std::collections::BTreeMap;
use std::rc::Rc;

use coldplate_ipc::Request;
use coldplate_ipc::farbwerk::{self, Edit, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::farbwerk360::{Controller as Led, Settings};
use slint::{ComponentHandle, VecModel};

use super::{Awaiting, Controller};
use crate::{App, DeviceView, FarbwerkSetup, OtherDevice, PropRow};

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    query: u32,
    session: i32,
    pending: BTreeMap<u32, (String, Settings)>,
    draft: Option<Draft>,
    selected: Option<Led>,
    controls: Rc<VecModel<PropRow>>,
}

struct Draft {
    firmware: u16,
    before: Settings,
    after: Settings,
    previous: Option<Settings>,
}

impl Draft {
    fn parse(snapshot: Snapshot) -> Result<Self, String> {
        let before = snapshot
            .current()
            .ok_or_else(|| tr("The service sent settings this version does not understand."))?;
        let previous = snapshot.restore(&before);
        Ok(Self {
            firmware: snapshot.firmware,
            after: before.clone(),
            before,
            previous,
        })
    }

    fn edits(&self, read: u32) -> Result<Edit, String> {
        let changes = farbwerk::changes(&self.before, &self.after);
        if farbwerk::apply(&self.before, &changes)? != self.after {
            return Err(tr(
                "Coldplate cannot make or undo this change to the farbwerk 360. Read the lighting settings again.",
            ));
        }
        Ok(Edit { read, changes })
    }
}

impl Controller {
    pub(super) fn clear_farbwerk(&mut self) {
        if self.farbwerk.serial.take().is_some() {
            self.farbwerk.draft = None;
            self.farbwerk.selected = None;
            if let Some(window) = self.window.upgrade() {
                window
                    .global::<App>()
                    .set_farbwerk(FarbwerkSetup::default());
            }
        }
    }

    pub(super) fn disconnect_farbwerk(&mut self) {
        self.clear_farbwerk();
        if !self.farbwerk.pending.is_empty() {
            self.farbwerk.pending.clear();
            self.problem(&tr("The save is unconfirmed. Read the farbwerk 360 again before making another change."));
        }
    }

    pub(super) fn follow_farbwerk(&mut self, app: &App, selected: Option<&OtherDevice>) {
        let Some(device) = selected.filter(|d| {
            d.farbwerk
                && app.get_can_edit_farbwerk()
                && app.get_service_connected()
                && app.get_other_view() == DeviceView::Rgbpx
        }) else {
            self.clear_farbwerk();
            return;
        };
        let serial = device.serial.to_string();
        if self.farbwerk.serial.as_ref() == Some(&serial) {
            return;
        }
        self.clear_farbwerk();
        self.farbwerk.serial = Some(serial.clone());
        if self.farbwerk.pending.values().any(|(s, _)| *s == serial) {
            app.set_farbwerk(FarbwerkSetup {
                saving: true,
                ..Default::default()
            });
            return;
        }
        self.farbwerk.query = self.farbwerk.query.wrapping_add(1);
        let query = self.farbwerk.query;
        app.set_farbwerk(FarbwerkSetup {
            reading: true,
            ..Default::default()
        });
        self.send(
            Request::Farbwerk360Settings {
                serial,
                query,
                edit: None,
            },
            Awaiting::Farbwerk(query),
        );
    }

    pub(super) fn read_farbwerk(&mut self) {
        self.clear_farbwerk();
        self.refresh_other_readings();
    }

    pub(super) fn farbwerk_failure(&mut self, query: u32, message: String) {
        let saved = self.farbwerk.pending.remove(&query);
        let target = self.farbwerk.serial.as_ref();
        let current = match &saved {
            Some((serial, _)) => target == Some(serial),
            None => target.is_some() && self.farbwerk.query == query,
        };
        if current && let Some(window) = self.window.upgrade() {
            self.farbwerk.draft = None;
            window.global::<App>().set_farbwerk(FarbwerkSetup {
                problem: message.into(),
                ..Default::default()
            });
        } else if saved.is_some() {
            self.problem(&message);
        }
    }

    pub(super) fn farbwerk_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Snapshot, String>,
    ) {
        let pending = self.farbwerk.pending.get(&query);
        let current = self.farbwerk.serial.as_deref() == Some(serial);
        if !match pending {
            Some((s, _)) => s == serial,
            None => current && self.farbwerk.query == query && self.farbwerk.draft.is_none(),
        } {
            return;
        }
        let draft = match result.and_then(Draft::parse) {
            Ok(draft) => draft,
            Err(message) => return self.farbwerk_failure(query, message),
        };
        if pending.is_some_and(|(_, expected)| draft.before != *expected) {
            return self.farbwerk_failure(query,tr("The farbwerk 360 read-back differs from the settings you approved. Read the device again."));
        }
        let saved = self.farbwerk.pending.remove(&query).is_some();
        if !current {
            return;
        }
        if self.farbwerk.query != query {
            return self.read_farbwerk();
        }
        self.farbwerk.draft = Some(draft);
        self.farbwerk.session = self.farbwerk.session.wrapping_add(1);
        self.show_farbwerk(saved);
    }

    fn show_farbwerk(&mut self, saved: bool) {
        let state = &mut self.farbwerk;
        let (Some(window), Some(serial), Some(draft)) =
            (self.window.upgrade(), &state.serial, &state.draft)
        else {
            return;
        };
        let mut device = trf("farbwerk 360 {0}, firmware {1}", &[serial, &draft.firmware]);
        if let Some(note) = coldplate_proto::versions::FARBWERK_360.note(draft.firmware) {
            device.push(' ');
            device.push_str(&note);
        }
        let mut setup = FarbwerkSetup {
            device: device.into(),
            session: state.session,
            saved,
            previous: draft.previous.is_some(),
            ..Default::default()
        };
        if draft.after != draft.before {
            setup.changes = editor::summary(&draft.before, &draft.after).into();
            if let Err(problem) = draft.edits(state.query) {
                setup.problem = problem.into();
            }
        }
        editor::show(
            &mut setup,
            &draft.after,
            &mut state.selected,
            &state.controls,
        );
        window.global::<App>().set_farbwerk(setup);
    }

    pub(super) fn edit_farbwerk(&mut self, key: &str, value: &str) {
        let state = &mut self.farbwerk;
        let Some(draft) = state.draft.as_mut() else {
            return;
        };
        if let Some(strip) = key.strip_prefix("select") {
            let (Ok(strip), Ok(index)) = (strip.parse::<u8>(), value.parse::<usize>()) else {
                return;
            };
            let Some(route) = editor::routes(&draft.after, strip).get(index).copied() else {
                return;
            };
            state.selected = Some(route.controller);
            state.session = state.session.wrapping_add(1);
        } else if let Some(next) =
            editor::edit(&draft.before, &draft.after, state.selected, key, value)
        {
            draft.after = next;
            if key == "effect" {
                state.session = state.session.wrapping_add(1);
            }
        }
        self.show_farbwerk(false);
    }

    pub(super) fn restore_farbwerk(&mut self, previous: bool) {
        let Some(draft) = self.farbwerk.draft.as_mut() else {
            return;
        };
        draft.after = if previous {
            let Some(copy) = draft.previous.as_ref() else {
                return;
            };
            copy.clone()
        } else {
            draft.before.clone()
        };
        self.farbwerk.session = self.farbwerk.session.wrapping_add(1);
        self.show_farbwerk(false);
    }

    pub(super) fn apply_farbwerk(&mut self) {
        let state = &mut self.farbwerk;
        let (Some(window), Some(serial), Some(draft)) =
            (self.window.upgrade(), state.serial.clone(), &state.draft)
        else {
            return;
        };
        let app = window.global::<App>();
        let Ok(edit) = draft.edits(state.query) else {
            return;
        };
        if !app.get_can_edit_farbwerk() || !app.get_service_connected() {
            return;
        }
        let query = state.query.wrapping_add(1);
        state
            .pending
            .insert(query, (serial.clone(), draft.after.clone()));
        state.query = query;
        state.draft = None;
        app.set_farbwerk(FarbwerkSetup {
            saving: true,
            ..Default::default()
        });
        self.send(
            Request::Farbwerk360Settings {
                serial,
                query,
                edit: Some(edit),
            },
            Awaiting::Farbwerk(query),
        );
    }
}
