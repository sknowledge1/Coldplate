use coldplate_engine::readings::Source;
use coldplate_ipc::aquaero::{Feeds, Sent};
use coldplate_ipc::graph::{Kind, Missing};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::pumps::reads_set_power;
use coldplate_ipc::quadro::Feed;
use coldplate_ipc::{HostSensorInfo, values};
use coldplate_proto::aquaero::{SOFTWARE_SENSOR_COUNT, USB_PRODUCT_ID};
use slint::{ComponentHandle, Model, SharedString};

use super::super::quadro::feeds::{off, selected};
use super::{Awaiting, Controller, State};
use crate::{App, DeviceView, SensorFeed};

fn offered(info: &&HostSensorInfo) -> bool {
    Feeds::offered(info) && !reads_set_power(&format!("host/{}", info.id), &[], &[])
}

impl State {
    pub(in crate::controller) fn set_feeds(&mut self, sets: Vec<Feeds>) {
        if let Some(unit) = &self.selected {
            let same = |set: &&Feeds| set.serial == unit.serial;
            if self.feeds.iter().find(same) != sets.iter().find(same) {
                self.feed_draft = None;
            }
        }
        self.feeds = sets;
    }

    fn saved_feeds(&self, serial: &str) -> Feeds {
        self.feeds
            .iter()
            .find(|set| set.serial == serial)
            .cloned()
            .unwrap_or_else(|| Feeds {
                serial: serial.to_owned(),
                slots: Vec::new(),
            })
    }
}

impl Controller {
    fn aquaero_feed_problem(&self, set: &Feeds) -> String {
        let sending = self
            .seen
            .iter()
            .find(|d| d.product == USB_PRODUCT_ID && d.serial == set.serial)
            .map(|d| d.feed_problem.as_str())
            .unwrap_or_default();
        if !sending.is_empty() {
            return sending.to_owned();
        }
        let name = Source::aquaero_usb(&set.serial, "aquaero").name;
        set.gap(&name, |slot| self.feed_sample(slot).1.is_some())
    }

    fn last_sent(&self, serial: &str, sensor: u8) -> String {
        let device = self
            .seen
            .iter()
            .find(|d| d.product == USB_PRODUCT_ID && d.serial == serial);
        let sent =
            device.and_then(|d| *d.software_sent.get(usize::from(sensor).checked_sub(1)?)?);
        match sent {
            None => String::new(),
            Some(Sent::Now) => tr("Less than 5 s ago"),
            Some(Sent::At(time)) => {
                let age = (chrono::Utc::now().timestamp() as u64).saturating_sub(time);
                // i18n: {0} is a number of seconds
                trf("{0} s ago", &[&age])
            }
        }
    }

    fn uses_fallback(&self, id: &str) -> bool {
        let sensors = self.play.confirmed_sensors();
        let mut found = vec![format!("host/{id}")];
        let mut next = 0;
        while let Some(id) = found.get(next).cloned() {
            next += 1;
            let Some(sensor) = sensors
                .iter()
                .find(|s| id.strip_prefix("host/") == Some(&s.host_id()))
            else {
                continue;
            };
            for block in &sensor.graph.blocks {
                if let Kind::Source { value, missing, .. } = &block.kind {
                    if *missing == Missing::Fallback {
                        return true;
                    }
                    if !found.contains(value) {
                        found.push(value.clone());
                    }
                }
            }
        }
        false
    }

    fn unit_of(&self, id: &str) -> &str {
        self.host_sensors
            .iter()
            .find(|info| info.id == id)
            .map_or("", |info| values::measured_symbol(id, info.unit))
    }

    pub(in crate::controller) fn show_aquaero_feed(&self, app: &App) {
        let Some(unit) = &self.aquaero.selected else {
            return;
        };
        if app.get_other_view() != DeviceView::Controllers || !app.get_can_feed_aquaero() {
            return;
        }
        let set = self.aquaero.saved_feeds(&unit.serial);
        let previous = app.get_aquaero_feed();
        let number = previous.sensor.clamp(1, SOFTWARE_SENSOR_COUNT as i32) as u8;
        let default = selected(&set.slots, number);
        let draft = self.aquaero.feed_draft.as_ref().unwrap_or(&default);
        let saved = selected(&set.slots, draft.sensor);
        let mut sources = vec![SharedString::from(tr("Off"))];
        let mut index = 0;
        for info in self.host_sensors.iter().filter(offered) {
            if info.id == draft.source {
                index = sources.len();
            }
            sources.push(self.feed_name(&info.id).into());
        }
        if index == 0 && !draft.source.is_empty() {
            index = sources.len();
            sources.push(self.feed_name(&draft.source).into());
        }
        if !app
            .get_aquaero_feed_sources()
            .iter()
            .eq(sources.iter().cloned())
        {
            app.set_aquaero_feed_sources(sources.as_slice().into());
        }
        let (input, preview) = self.feed_sample(draft);
        let shown = |value: Option<f64>, unit: &str| {
            let text = value.map_or_else(|| "—".to_owned(), |v| format!("{v:.2} {unit}"));
            SharedString::from(text.trim_end())
        };
        let source = Source::aquaero_usb(&unit.serial, "aquaero");
        let current = self.reading_raw(&format!("host/{}soft{}", source.prefix, draft.sensor));
        let state = SensorFeed {
            sensor: i32::from(draft.sensor),
            source: index as i32,
            multiplier: draft.thousandths,
            offset: draft.offset_hundredths,
            saved: self.feed_name(&saved.source).into(),
            input: shown(input, self.unit_of(&draft.source)),
            preview: shown(preview.map(|v| f64::from(v) / 100.0), "°C"),
            problem: self.aquaero_feed_problem(&set).into(),
            dirty: draft != &saved,
            uses_fallback: self.uses_fallback(&draft.source),
            current: shown(current, "°C"),
            last_sent: self.last_sent(&unit.serial, draft.sensor).into(),
            fed: set
                .slots
                .iter()
                .map(|slot| format!("{} ({})", slot.sensor, self.feed_name(&slot.source)))
                .collect::<Vec<_>>()
                .join(", ")
                .into(),
            ..Default::default()
        };
        if state.sensor != previous.sensor
            || state.source != previous.source
            || state.dirty != previous.dirty
        {
            app.set_aquaero_feed_session(app.get_aquaero_feed_session().wrapping_add(1));
        }
        if state != previous {
            app.set_aquaero_feed(state);
        }
    }

    pub(in crate::controller) fn edit_aquaero_feed(&mut self, field: &str, value: i32) {
        let (Some(window), Some(unit)) = (self.window.upgrade(), &self.aquaero.selected) else {
            return;
        };
        let app = window.global::<App>();
        let set = self.aquaero.saved_feeds(&unit.serial);
        let sensor = app.get_aquaero_feed().sensor;
        if !(1..=SOFTWARE_SENSOR_COUNT as i32).contains(&sensor) {
            return;
        }
        let sensor = sensor as u8;
        let mut draft = self
            .aquaero
            .feed_draft
            .clone()
            .unwrap_or_else(|| selected(&set.slots, sensor));
        match field {
            "slot" if (0..SOFTWARE_SENSOR_COUNT as i32).contains(&value) => {
                draft = selected(&set.slots, value as u8 + 1);
            }
            "discard" => draft = selected(&set.slots, sensor),
            "source" if value == 0 => draft = off(sensor),
            "source" if value > 0 && !unit.read_only => {
                let Some(source) = self
                    .host_sensors
                    .iter()
                    .filter(offered)
                    .nth(value as usize - 1)
                else {
                    return;
                };
                draft.source.clone_from(&source.id);
            }
            "multiplier" if !unit.read_only => draft.thousandths = value,
            "offset" if !unit.read_only => draft.offset_hundredths = value,
            _ => return,
        }
        self.aquaero.feed_draft = Some(draft);
        self.show_aquaero_feed(&app);
    }

    pub(in crate::controller) fn apply_aquaero_feed(&mut self) {
        let (Some(unit), Some(draft)) = (&self.aquaero.selected, &self.aquaero.feed_draft) else {
            return;
        };
        if !draft.source.is_empty() && unit.read_only {
            return;
        }
        let request = self.aquaero.saved_feeds(&unit.serial).change(
            draft.sensor,
            (!draft.source.is_empty()).then(|| Feed::clone(draft)),
        );
        self.send(request, Awaiting::Other);
    }
}
