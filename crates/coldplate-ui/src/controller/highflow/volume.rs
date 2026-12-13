use std::collections::HashMap;
use std::time::{Duration, Instant};

use coldplate_ipc::Request;
use coldplate_ipc::highflow::{ResetVolume, Volume};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::play::duration_text;
use slint::{ComponentHandle, Model};

use super::{Awaiting, Controller};
use crate::{App, DeviceView, FlowVolume, OtherDevice, Page};

#[derive(Default)]
pub(super) struct Counter {
    serial: Option<String>,
    query: u32,
    pending: HashMap<u32, (String, bool)>,
    last: Option<(u32, Volume, Instant)>,
}

fn target<'a>(app: &App, device: Option<&'a OtherDevice>) -> Option<&'a str> {
    device
        .filter(|d| {
            d.highflow
                && app.get_can_check_volume()
                && app.get_service_connected()
                && app.get_other_view() == DeviceView::Sensors
        })
        .map(|d| d.serial.as_str())
}

impl Controller {
    pub(super) fn clear_volume(&mut self) {
        let counter = &mut self.highflow.volume;
        if counter.serial.take().is_some() {
            counter.last = None;
            if let Some(window) = self.window.upgrade() {
                window
                    .global::<App>()
                    .set_flow_volume(FlowVolume::default());
            }
        }
    }

    pub(super) fn disconnect_volume(&mut self) {
        let pending = std::mem::take(&mut self.highflow.volume.pending);
        if pending.values().any(|(_, reset)| *reset) {
            self.problem(&tr("The volume reset is unconfirmed. Read the high flow NEXT again before trying another reset."));
        }
    }

    pub(in crate::controller) fn follow_volume(&mut self, app: &App, device: Option<&OtherDevice>) {
        let Some(serial) = target(app, device) else {
            self.clear_volume();
            return;
        };
        if self.highflow.volume.serial.as_deref() != Some(serial) {
            self.clear_volume();
            self.highflow.volume.serial = Some(serial.to_owned());
            if let Some((_, reset)) = self
                .highflow
                .volume
                .pending
                .values()
                .find(|(s, _)| s == serial)
            {
                app.set_flow_volume(FlowVolume {
                    resetting: *reset,
                    ..Default::default()
                });
                return;
            }
        }
        let display = app.get_flow_volume();
        if display.reviewing
            || display.resetting
            || !display.problem.is_empty()
            || app.get_flow_setup().saving
            || self
                .highflow
                .volume
                .last
                .is_some_and(|(_, _, time)| time.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.read_volume();
    }

    pub(in crate::controller) fn read_volume(&mut self) {
        self.send_volume(None);
    }

    pub(in crate::controller) fn review_volume(&mut self, review: bool) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let mut display = app.get_flow_volume();
        if review
            && (display.empty
                || display.litres.is_empty()
                || display.resetting
                || app.get_flow_setup().saving
                || !app.get_flow_setup().changes.is_empty())
        {
            return;
        }
        display.reviewing = review;
        app.set_flow_volume(display);
    }

    pub(in crate::controller) fn reset_volume(&mut self, session: i32) {
        let Some((read, before, _)) = self.highflow.volume.last else {
            return;
        };
        if read as i32 == session && !before.empty() {
            self.send_volume(Some(ResetVolume { read, before }));
        }
    }

    fn send_volume(&mut self, reset: Option<ResetVolume>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let selected = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize);
        let Some(serial) = target(&app, selected.as_ref()) else {
            return;
        };
        let state = &mut self.highflow.volume;
        let mut display = app.get_flow_volume();
        if window.get_page() != Page::OtherDevice
            || state.serial.as_deref() != Some(serial)
            || state.pending.values().any(|(s, _)| s == serial)
            || app.get_flow_setup().saving
            || display.reviewing != reset.is_some()
            || (reset.is_some() && !app.get_flow_setup().changes.is_empty())
        {
            return;
        }
        if reset.is_some() || !display.problem.is_empty() {
            state.last = None;
            display = FlowVolume {
                resetting: reset.is_some(),
                ..Default::default()
            };
        }
        display.refreshing = reset.is_none();
        app.set_flow_volume(display);
        state.query = state.query.wrapping_add(1);
        let query = state.query;
        state
            .pending
            .insert(query, (serial.to_owned(), reset.is_some()));
        self.send(
            Request::HighFlowVolume {
                serial: serial.to_owned(),
                query,
                reset,
            },
            Awaiting::Volume(query),
        );
    }

    pub(in crate::controller) fn volume_failure(&mut self, query: u32, problem: String) {
        if let Some((serial, reset)) = self.highflow.volume.pending.remove(&query) {
            if self.highflow.volume.serial.as_ref() == Some(&serial)
                && let Some(window) = self.window.upgrade()
            {
                self.highflow.volume.last = None;
                window.global::<App>().set_flow_volume(FlowVolume {
                    problem: problem.into(),
                    ..Default::default()
                });
            } else if reset {
                self.problem(&problem);
            }
        }
    }

    pub(in crate::controller) fn volume_answer(
        &mut self,
        serial: &str,
        query: u32,
        result: Result<Volume, String>,
    ) {
        let state = &mut self.highflow.volume;
        if state.pending.get(&query).is_none_or(|(s, _)| s != serial) {
            return;
        }
        let value = match result {
            Ok(value) => value,
            Err(message) => return self.volume_failure(query, message),
        };
        let Some((_, reset)) = state.pending.remove(&query) else {
            return;
        };
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if state.serial.as_deref() != Some(serial) {
            return;
        }
        let app = window.global::<App>();
        state.last = Some((query, value, Instant::now()));
        app.set_flow_volume(FlowVolume {
            session: query as i32,
            device: trf(
                "high flow NEXT {0}, firmware {1}",
                &[&serial, &value.firmware],
            )
            .into(),
            litres: value.litres.to_string().into(),
            impulses: value.impulses.to_string().into(),
            elapsed: duration_text(u64::from(value.seconds)).into(),
            empty: value.empty(),
            reviewing: app.get_flow_volume().reviewing && !value.empty(),
            confirmed: reset,
            ..Default::default()
        });
    }
}
