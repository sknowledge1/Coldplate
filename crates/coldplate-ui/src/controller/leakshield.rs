use coldplate_engine::readings::Source;
use coldplate_ipc::Request;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::leakshield::{Feed, PressureComparison, Sources};
use slint::{ComponentHandle, Model, SharedString};

use super::{Awaiting, Controller};
use crate::{App, DeviceView, LeakFeed, LeakReadings, OtherDevice};

pub(super) struct Draft {
    serial: String,
    revision: u64,
    sources: Sources,
    review: bool,
}

impl Controller {
    pub(super) fn leak_readings(&self, serial: &str) -> Option<LeakReadings> {
        let source = Source::leakshield(serial);
        let id = |key: &str| format!("host/{}{key}", source.prefix);
        let raw = |key| self.reading_raw(&id(key));
        let text = |key| {
            let id = id(key);
            match (self.info(&id), self.reading(&id)) {
                (Some(info), Some(value)) => self.value_text(info, Some(value)),
                _ => tr("No reading"),
            }
        };
        let pressure = raw("pressure")?;
        let min = raw("minimum")?;
        let max = raw("maximum")?;
        let tenths = |mbar: f64| (mbar * 10.0).round() as i16;
        let compared =
            PressureComparison::from_decimillibars(tenths(pressure), tenths(min), tenths(max));
        let position = |value: f64| {
            if compared == PressureComparison::Within && (min..=max).contains(&value) {
                ((value - min) / (max - min)) as f32
            } else {
                -1.0
            }
        };
        Some(LeakReadings {
            ready: true,
            pressure: text("pressure").into(),
            minimum: text("minimum").into(),
            target: text("target").into(),
            maximum: text("maximum").into(),
            pressure_change: text("pressure-change").into(),
            compared: compared.text().into(),
            diagnostics: self.info(&id("raw-pressure1")).is_some(),
            raw_pressure1: text("raw-pressure1").into(),
            raw_pressure2: text("raw-pressure2").into(),
            average: text("pressure-average").into(),
            correction: text("pressure-correction").into(),
            position: position(pressure),
            target_position: position(raw("target")?),
            level: text("level").into(),
            fraction: raw("level").map_or(-1.0, |level| (level / 100.0) as f32),
            capacity: text("capacity").into(),
            filled: text("filled").into(),
            volume_change: text("volume-change").into(),
            pump: text("rpm").into(),
            flow: text("flow").into(),
            temp1: text("temp1").into(),
            temp2: text("temp2").into(),
            // i18n: {0} is a folder of readings in the list of values.
            location: trf("Find these USB readings under “{0}” to add them to a page, a log or an automation.", &[&format!("{} › {}", tr("This computer"), source.folder)]).into(),
        })
    }

    fn leak_state(&self, serial: &str) -> Option<&Feed> {
        self.seen
            .iter()
            .find(|device| {
                device.product == coldplate_proto::leakshield::USB_PRODUCT_ID
                    && device.serial == serial
            })?
            .leak_feed
            .as_ref()
    }

    pub(super) fn show_leak_feed(&mut self, app: &App, device: Option<&OtherDevice>) {
        let selected = device.filter(|d| {
            d.leakshield
                && app.get_other_view() == DeviceView::Sensors
                && app.get_service_connected()
                && app.get_leak_readings().ready
                && app.get_can_feed_leak()
        });
        let Some((serial, state)) = selected
            .and_then(|d| Some((d.serial.to_string(), self.leak_state(&d.serial)?.clone())))
        else {
            self.leak = None;
            app.set_leak_feed(LeakFeed::default());
            return;
        };
        if self
            .leak
            .as_ref()
            .is_none_or(|d| d.serial != serial || d.revision != state.revision)
        {
            self.leak = Some(Draft {
                serial: serial.clone(),
                revision: state.revision,
                sources: state.active.clone().unwrap_or_default(),
                review: false,
            });
        }
        let Some(draft) = &self.leak else { return };
        let choices = |pump, selected: &Option<String>| {
            let mut rows = vec![SharedString::from(tr("Off"))];
            let mut index = 0;
            for input in state.inputs.iter().filter(|i| i.pump == pump) {
                if selected.as_ref() == Some(&input.id) {
                    index = rows.len() as i32;
                }
                let title = self.info(&input.id).map_or(&input.id, |info| &info.title);
                let model = if input.model.is_empty() {
                    title
                } else {
                    &input.model
                };
                let label = if input.id.starts_with("octo/") {
                    format!("OCTO · {title}")
                } else if input.id.starts_with("host/hwmon/") {
                    // i18n: {0} identifies a pump or flow meter.
                    trf("Linux · {0}", &[model])
                } else {
                    trf("USB · {0}", &[model])
                };
                rows.push(format!("{label} · {}", input.serial).into());
            }
            (index, rows)
        };
        let (pump, pumps) = choices(true, &draft.sources.pump);
        let (flow, flows) = choices(false, &draft.sources.flow);
        if !app.get_leak_pumps().iter().eq(pumps.iter().cloned()) {
            app.set_leak_pumps(pumps.as_slice().into());
        }
        if !app.get_leak_flows().iter().eq(flows.iter().cloned()) {
            app.set_leak_flows(flows.as_slice().into());
        }
        let preview = draft
            .sources
            .values(&state.inputs, |id| self.reading_raw(id));
        let value = |source: &Option<String>| {
            source
                .as_ref()
                .and_then(|id| {
                    self.info(id)
                        .map(|info| self.value_text(info, self.reading(id)))
                })
                .unwrap_or_default()
                .into()
        };
        let sent = state
            .sent
            .map(|sent| {
                let age = (chrono::Utc::now().timestamp() as u64).saturating_sub(sent.time);
                let mut values = Vec::new();
                if let Some(rpm) = sent.values.rpm {
                    values.push(format!("{rpm} rpm"));
                }
                if let Some(flow) = sent.values.flow {
                    values.push(format!("{:.1} l/h", f64::from(flow) / 10.0));
                }
                let reading = values.join(" · ");
                if sent.confirmed {
                    trf(
                        "Confirmed by the LEAKSHIELD · {0} · sent {1} s ago",
                        &[&reading, &age],
                    )
                } else {
                    trf("Unconfirmed · {0} · {1} s ago", &[&reading, &age])
                }
            })
            .unwrap_or_default();
        let ready = preview.is_ok();
        let problem = if draft.sources == Sources::default() {
            state.problem
        } else {
            preview.err().unwrap_or_default()
        };
        let view = LeakFeed {
            available: true,
            device: trf("LEAKSHIELD {0} · firmware {1}", &[&serial, &state.firmware]).into(),
            pump,
            flow,
            speed: value(&draft.sources.pump),
            rate: value(&draft.sources.flow),
            aquastream_flow: draft.sources.aquastream_flow(),
            mps_warning: draft
                .sources
                .mps_warning(&state.inputs)
                .unwrap_or_default()
                .into(),
            problem: problem.into(),
            review: draft.review,
            running: state.active.is_some(),
            ready,
            sent: sent.into(),
            confirmed: state.sent.is_some_and(|s| s.confirmed),
        };
        if view != app.get_leak_feed() {
            app.set_leak_feed(view);
        }
    }

    pub(super) fn edit_leak_feed(&mut self, field: &str, index: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let Some(device) = app
            .get_other_devices()
            .row_data(app.get_other_selected() as usize)
        else {
            return;
        };
        let Some(state) = self.leak_state(&device.serial).cloned() else {
            return;
        };
        let Some(draft) = self
            .leak
            .as_mut()
            .filter(|d| d.serial == device.serial.as_str() && d.revision == state.revision)
        else {
            return;
        };
        match field {
            "pump" | "flow" if !draft.review && state.active.is_none() => {
                let pump = field == "pump";
                let id = usize::try_from(index)
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|i| state.inputs.iter().filter(|i| i.pump == pump).nth(i))
                    .map(|input| input.id.clone());
                if pump {
                    draft.sources.pump = id;
                } else {
                    draft.sources.flow = id;
                }
            }
            "review" if app.get_leak_feed().ready && state.active.is_none() => draft.review = true,
            "back" => draft.review = false,
            "start" | "stop" => {
                let start = field == "start";
                if start == state.active.is_some()
                    || (start && (!draft.review || !app.get_leak_feed().ready))
                {
                    return;
                }
                let request = Request::SetLeakshieldFeed {
                    serial: draft.serial.clone(),
                    revision: draft.revision,
                    sources: start.then(|| draft.sources.clone()),
                };
                draft.review = false;
                self.send(request, Awaiting::Other);
            }
            _ => return,
        }
        self.show_leak_feed(&app, Some(&device));
    }
}
