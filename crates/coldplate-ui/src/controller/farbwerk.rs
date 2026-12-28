mod backup;
mod editor;

use std::collections::BTreeMap;
use std::rc::Rc;

use coldplate_ipc::Request;
use coldplate_ipc::farbwerk::{self, Edit, Slot, Snapshot};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::farbwerk360::{
    Controller as Led, LedField, Route, Setting, Settings, TemperatureSensor,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::props::{refusing, sync_props, value_row};
use super::{Awaiting, Controller};
use crate::{App, DeviceView, FarbwerkPosition, FarbwerkSetup, OtherDevice, PropRow};

#[derive(Default)]
pub(super) struct State {
    serial: Option<String>,
    view: DeviceView,
    backup: Option<backup::Preview>,
    query: u32,
    checking: bool,
    session: i32,
    pending: BTreeMap<u32, (String, Snapshot)>,
    draft: Option<Draft>,
    selected: Option<Led>,
    controls: Rc<VecModel<PropRow>>,
}

struct Draft {
    firmware: u16,
    before: Settings,
    after: Settings,
    previous: Option<Settings>,
    undo: Option<Slot>,
    copied_from: Option<Route>,
    slot: Option<Slot>,
    returning: Option<Settings>,
    chosen: Option<Led>,
}

impl Draft {
    fn parse(snapshot: Snapshot) -> Result<Self, String> {
        let before = snapshot
            .current()
            .ok_or_else(|| tr("The service sent settings this version does not understand."))?;
        let previous = snapshot.restore(&before);
        let undo = previous
            .as_ref()
            .and_then(|old| farbwerk::slot_undo(&before, old));
        Ok(Self {
            firmware: snapshot.firmware,
            after: before.clone(),
            before,
            previous,
            undo,
            copied_from: None,
            slot: None,
            returning: None,
            chosen: None,
        })
    }

    fn previous(&self, view: DeviceView, slots: bool) -> Option<&Settings> {
        self.previous.as_ref().filter(|old| {
            if self.undo.is_some() {
                return slots && view == DeviceView::Rgbpx;
            }
            self.before
                .differences(old)
                .iter()
                .all(|d| match d.setting {
                    Setting::TemperatureOffset(_) => view == DeviceView::Sensors,
                    _ => view == DeviceView::Rgbpx,
                })
        })
    }

    fn edits(&self, read: u32, slots: bool, returns: bool) -> Result<Edit, String> {
        if self.slot.is_some() && !slots {
            return Err(editor::slots_need_update());
        }
        if let (Some(Slot::Return { .. }), Some(backup)) = (self.slot, &self.returning) {
            return backup::put_back(&self.before, &self.after, backup, read, returns);
        }
        farbwerk::edit(
            &self.before,
            &self.after,
            self.previous.as_ref(),
            read,
            self.slot,
        )
    }

    fn offsets(&self, setup: &mut FarbwerkSetup, controls: &Rc<VecModel<PropRow>>) {
        let mut rows = Vec::new();
        let mut changes = Vec::new();
        for sensor in TemperatureSensor::all() {
            let setting = Setting::TemperatureOffset(sensor);
            let key = setting.to_string();
            let name = trf("Temperature {0} offset (°C)", &[&sensor.number()]);
            let (Some(old), Some(number)) = (self.before.get(setting), self.after.get(setting))
            else {
                continue;
            };
            if !setting.accepts(old) {
                rows.push(value_row(
                    &key,
                    &name,
                    &trf("{0} (read-only)", &[&setting.format(old)]),
                ));
                continue;
            }
            let (minimum, maximum) = setting.range();
            rows.push(refusing(PropRow {
                key: key.into(),
                label: name.clone().into(),
                kind: 1,
                number,
                minimum,
                maximum,
                scale: 100,
                decimals: 2,
                ..PropRow::default()
            }));
            if old != number {
                changes.push(trf(
                    "{0}  {1} → {2}",
                    &[&name, &setting.format(old), &setting.format(number)],
                ));
            }
        }
        sync_props(controls, rows);
        setup.fields = ModelRc::from(controls.clone());
        setup.changes = changes.join("\n").into();
    }
}

fn available(app: &App, view: DeviceView) -> bool {
    app.get_service_connected()
        && app.get_other_view() == view
        && match view {
            DeviceView::Sensors | DeviceView::Details => app.get_can_edit_farbwerk_offsets(),
            DeviceView::Rgbpx => app.get_can_edit_farbwerk(),
            _ => false,
        }
}

impl Controller {
    pub(super) fn farbwerk_firmware(&self) -> Option<u16> {
        self.farbwerk.draft.as_ref().map(|draft| draft.firmware)
    }

    pub(super) fn clear_farbwerk(&mut self) {
        if self.farbwerk.serial.take().is_some() {
            self.farbwerk.draft = None;
            self.farbwerk.selected = None;
            self.farbwerk.backup = None;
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
        let view = app.get_other_view();
        let Some(device) = selected.filter(|d| d.farbwerk && available(app, view)) else {
            self.clear_farbwerk();
            return;
        };
        let serial = device.serial.to_string();
        if self.farbwerk.serial.as_ref() != Some(&serial) {
            self.clear_farbwerk();
            self.farbwerk.serial = Some(serial.clone());
        } else if self.farbwerk.view == view {
            return;
        }
        self.farbwerk.view = view;
        let known = self.farbwerk.draft.take_if(|_| view != DeviceView::Details);
        self.request_farbwerk(app, serial);
        if let Some(known) = known.filter(|_| app.get_farbwerk().reading) {
            self.farbwerk.checking = true;
            self.farbwerk.draft = Some(Draft {
                chosen: None,
                ..known
            });
            self.restore_farbwerk(false);
        }
    }

    fn request_farbwerk(&mut self, app: &App, serial: String) {
        self.farbwerk.draft = None;
        self.farbwerk.checking = false;
        self.farbwerk.selected = None;
        self.farbwerk.query = self.farbwerk.query.wrapping_add(1);
        if self.farbwerk.pending.values().any(|(s, _)| *s == serial) {
            app.set_farbwerk(FarbwerkSetup {
                saving: true,
                ..Default::default()
            });
            return;
        }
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
        if let (Some(window), Some(serial)) = (self.window.upgrade(), self.farbwerk.serial.clone())
        {
            self.request_farbwerk(&window.global::<App>(), serial);
        }
    }

    pub(super) fn farbwerk_failure(&mut self, query: u32, mut message: String) {
        let saved = self.farbwerk.pending.remove(&query);
        let target = self.farbwerk.serial.as_ref();
        let current = match &saved {
            Some((serial, _)) => target == Some(serial),
            None => target.is_some() && self.farbwerk.query == query,
        };
        if current && let Some(window) = self.window.upgrade() {
            self.farbwerk.draft = None;
            let app = window.global::<App>();
            if !app.get_farbwerk().changes.is_empty() {
                super::quadro::add_unsent(&mut message);
            }
            app.set_farbwerk(FarbwerkSetup {
                problem: message.into(),
                ..Default::default()
            });
        } else if saved.is_some() {
            self.problem(&message);
        }
    }

    pub(super) fn farbwerk_written(&mut self, serial: &str, query: u32) {
        let state = &mut self.farbwerk;
        if state.serial.as_deref() == Some(serial)
            && state.query == query
            && state.draft.is_none()
            && let Some((saving, written)) = state.pending.get(&query)
            && saving == serial
        {
            state.draft = Draft::parse(written.clone()).ok();
            state.session = state.session.wrapping_add(1);
            self.show_farbwerk(false);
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
            None => {
                current
                    && self.farbwerk.query == query
                    && (self.farbwerk.checking || self.farbwerk.draft.is_none())
            }
        } {
            return;
        }
        let draft = match result.and_then(Draft::parse) {
            Ok(draft) => draft,
            Err(message) => return self.farbwerk_failure(query, message),
        };
        if pending.is_some_and(|(_, written)| written.current().as_ref() != Some(&draft.before)) {
            return self.farbwerk_failure(query,tr("The farbwerk 360 read-back differs from the settings you approved. Read the device again."));
        }
        let saved = self.farbwerk.pending.remove(&query).is_some();
        if !current {
            return;
        }
        if self.farbwerk.query != query {
            return self.read_farbwerk();
        }
        if self
            .farbwerk
            .backup
            .as_ref()
            .is_some_and(|file| file.data.device.firmware != draft.firmware)
        {
            self.farbwerk.backup = None;
        }
        self.farbwerk.checking = false;
        let prepared = self.farbwerk.draft.take().filter(|prepared| {
            prepared.firmware == draft.firmware && prepared.before == draft.before
        });
        self.farbwerk.draft = Some(if let Some(prepared) = prepared {
            Draft {
                previous: draft.previous,
                undo: draft.undo,
                ..prepared
            }
        } else {
            self.farbwerk.session = self.farbwerk.session.wrapping_add(1);
            draft
        });
        self.show_farbwerk(saved);
    }

    fn show_farbwerk(&mut self, saved: bool) {
        let state = &mut self.farbwerk;
        let (Some(window), Some(serial), Some(draft)) =
            (self.window.upgrade(), &state.serial, &state.draft)
        else {
            return;
        };
        let slots = window.global::<App>().get_can_edit_farbwerk_slots();
        let returns = window.global::<App>().get_can_return_farbwerk();
        let mut setup = FarbwerkSetup {
            device: trf("farbwerk 360 {0}", &[serial]).into(),
            firmware_note: super::settings::unknown_firmware(
                &coldplate_proto::versions::FARBWERK_360,
                draft.firmware,
            )
            .into(),
            session: state.session,
            saving: state.pending.contains_key(&state.query),
            checking: state.checking,
            saved,
            previous: draft.previous(state.view, slots).is_some(),
            locked: draft.slot.is_some(),
            ..Default::default()
        };
        if state.view == DeviceView::Details {
            backup::show(
                &mut setup.backup,
                &draft.before,
                state.backup.as_ref(),
                returns,
            );
        } else if state.view == DeviceView::Sensors {
            draft.offsets(&mut setup, &state.controls);
        } else {
            editor::show(
                &mut setup,
                &draft.before,
                &draft.after,
                &mut state.selected,
                &state.controls,
            );
            if let Some(slot) = draft.slot {
                setup.position = FarbwerkPosition::default();
                setup.shared = Default::default();
                setup.changes = editor::slot_summary(&draft.before, &draft.after, slot).into();
            } else if draft.after != draft.before {
                setup.changes =
                    editor::summary(&draft.before, &draft.after, draft.copied_from).into();
            } else if let Some(led) = state.selected {
                editor::show_sources(&mut setup, &draft.before, led);
                editor::show_slots(&mut setup, &draft.before, led, slots, returns);
            }
        }
        if draft.after != draft.before
            && let Err(problem) = draft.edits(state.query, slots, returns)
        {
            setup.problem = problem.into();
        }
        window.global::<App>().set_farbwerk(setup);
    }

    pub(super) fn place_farbwerk(&mut self, start: FarbwerkPosition, strip: i32, first: i32) {
        let state = &mut self.farbwerk;
        let (Some(window), Some(draft), Some(led)) =
            (self.window.upgrade(), &mut state.draft, state.selected)
        else {
            return;
        };
        if state.view != DeviceView::Rgbpx
            || window.get_page() != crate::Page::OtherDevice
            || !available(&window.global::<App>(), state.view)
            || state.session != start.session
            || draft.slot.is_some()
            || led.number() as i32 != start.controller
            || draft.after.get(Setting::Led(led, LedField::Strip)) != Some(start.strip)
            || draft.after.get(Setting::Led(led, LedField::FirstLed)) != Some(start.first)
        {
            return;
        }
        let (Ok(strip), Ok(first)) = (strip.try_into(), first.try_into()) else {
            return;
        };
        let Ok(next) = farbwerk::move_controller(&draft.after, led, strip, first) else {
            return;
        };
        if next != draft.after {
            draft.after = next;
            draft.copied_from = None;
            self.show_farbwerk(false);
        }
    }

    pub(super) fn copy_farbwerk_effect(&mut self, session: i32, index: i32) {
        let state = &mut self.farbwerk;
        let (Some(window), Some(draft), Some(destination)) =
            (self.window.upgrade(), &mut state.draft, state.selected)
        else {
            return;
        };
        if state.session != session
            || state.view != DeviceView::Rgbpx
            || window.get_page() != crate::Page::OtherDevice
            || !available(&window.global::<App>(), DeviceView::Rgbpx)
            || draft.after != draft.before
            || index < 1
        {
            return;
        }
        let Some((source, after)) =
            editor::copies(&draft.before, destination).nth(index as usize - 1)
        else {
            return;
        };
        draft.after = after;
        draft.copied_from = Some(source);
        state.session = state.session.wrapping_add(1);
        self.show_farbwerk(false);
    }

    pub(super) fn edit_farbwerk(&mut self, key: &str, value: &str) {
        let state = &mut self.farbwerk;
        let Some(draft) = state.draft.as_mut() else {
            return;
        };
        if state.view == DeviceView::Details {
            return;
        }
        if state.view == DeviceView::Sensors {
            let (Ok(setting @ Setting::TemperatureOffset(_)), Ok(number)) =
                (key.parse(), value.parse())
            else {
                return;
            };
            if draft.slot.is_some()
                || !draft
                    .before
                    .get(setting)
                    .is_some_and(|v| setting.accepts(v))
                || draft.after.set(setting, number).is_err()
            {
                return;
            }
        } else if let Some(strip) = key.strip_prefix("select") {
            let (Ok(strip), Ok(index)) = (strip.parse::<u8>(), value.parse::<usize>()) else {
                return;
            };
            let Some(route) = editor::routes(&draft.after, strip).get(index).copied() else {
                return;
            };
            state.selected = Some(route.controller);
            state.session = state.session.wrapping_add(1);
        } else if draft.slot.is_none()
            && let Some(next) =
                editor::edit(&draft.before, &draft.after, state.selected, key, value)
        {
            draft.after = next;
            draft.copied_from = None;
            if key == "effect" {
                state.session = state.session.wrapping_add(1);
            }
        }
        self.show_farbwerk(false);
    }

    pub(super) fn restore_farbwerk(&mut self, previous: bool) {
        let slots = self
            .window
            .upgrade()
            .is_some_and(|window| window.global::<App>().get_can_edit_farbwerk_slots());
        let state = &mut self.farbwerk;
        let Some(draft) = state.draft.as_mut() else {
            return;
        };
        let after = if previous {
            let Some(copy) = draft.previous(state.view, slots) else {
                return;
            };
            copy.clone()
        } else {
            draft.before.clone()
        };
        let slot = if previous { draft.undo } else { None };
        if let Some(chosen) = draft.chosen.take() {
            state.selected = Some(chosen);
        }
        if slot.is_some() {
            draft.chosen = state.selected;
            state.selected = editor::slot_selection(&draft.before, &after);
        }
        draft.after = after;
        draft.slot = slot;
        draft.returning = None;
        draft.copied_from = None;
        state.session = state.session.wrapping_add(1);
        self.show_farbwerk(false);
    }

    pub(super) fn change_farbwerk_slot(&mut self, session: i32, controller: i32, remove: bool) {
        let state = &mut self.farbwerk;
        let (Some(window), Some(draft), Some(led)) =
            (self.window.upgrade(), &mut state.draft, state.selected)
        else {
            return;
        };
        let app = window.global::<App>();
        if state.session != session
            || state.view != DeviceView::Rgbpx
            || window.get_page() != crate::Page::OtherDevice
            || !available(&app, DeviceView::Rgbpx)
            || !app.get_can_edit_farbwerk_slots()
            || draft.after != draft.before
            || led.number() as i32 != controller
        {
            return;
        }
        let number = led.number() as u8;
        let (after, slot) = if remove {
            (
                farbwerk::remove(&draft.before, led),
                Slot::Remove { led: number },
            )
        } else {
            (
                farbwerk::duplicate(&draft.before, led),
                Slot::Duplicate { from: number },
            )
        };
        let Ok(after) = after else {
            return;
        };
        draft.chosen = Some(led);
        state.selected = editor::slot_selection(&draft.before, &after);
        draft.after = after;
        draft.slot = Some(slot);
        draft.returning = None;
        draft.copied_from = None;
        state.session = state.session.wrapping_add(1);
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
        let Ok(edit) = draft.edits(
            state.query,
            app.get_can_edit_farbwerk_slots(),
            app.get_can_return_farbwerk(),
        ) else {
            return;
        };
        if state.view == DeviceView::Details
            || !available(&app, state.view)
            || state.checking
            || state.pending.contains_key(&state.query)
        {
            return;
        }
        let query = state.query.wrapping_add(1);
        let written = Snapshot::new(draft.firmware, &draft.after, None);
        state.pending.insert(query, (serial.clone(), written));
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
