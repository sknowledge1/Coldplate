use coldplate_engine::readings::Source;
use coldplate_ipc::Request;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{Feed, Feeds, Target};
use coldplate_proto::aquaero;
use coldplate_proto::quadro::{Fan, Setting, Settings, USB_PRODUCT_ID};
use slint::{ComponentHandle, Model, SharedString};

use super::{App, Awaiting, Controller, DeviceView, Read};
use crate::{FanInput, SensorFeed};

pub(in crate::controller) fn off(sensor: u8) -> Feed {
    Feed {
        sensor,
        source: String::new(),
        thousandths: 1000,
        offset_hundredths: 0,
    }
}

fn fan_source(settings: &Settings, mut fan: Fan) -> Option<i32> {
    for _ in 0..Fan::COUNT {
        match settings.get(Setting::Mode(fan)) {
            1 | 2 => return Some(settings.get(Setting::Source(fan))),
            mode @ 3..=6 => fan = Fan::new((mode - 3) as usize)?,
            _ => return None,
        }
    }
    None
}

fn affected(settings: &Settings, sensor: u8) -> String {
    let mut outputs = Vec::new();
    for fan in Fan::all() {
        if fan_source(settings, fan) == Some(i32::from(sensor) + 4) {
            let fallback = settings.get(Setting::FallbackPower(fan)) as f64 / 100.0;
            outputs.push(trf(
                "Fan {0} uses software sensor {1}. Fallback power is {2} %.",
                &[&fan.number(), &sensor, &format!("{fallback:.2}")],
            ));
        }
    }
    outputs.join("\n")
}

/// A change on its way to the service, and what the page wants by now.
pub(super) struct Feeding {
    sent: Feeds,
    wanted: Feeds,
}

impl Read {
    fn wanted(&self, target: &Target) -> Feeds {
        match self.feeding.get(&target.serial) {
            Some(feeding) => feeding.wanted.clone(),
            None => self.saved(target),
        }
    }

    fn saved(&self, target: &Target) -> Feeds {
        self.feeds
            .iter()
            .find(|s| s.target.serial == target.serial)
            .cloned()
            .unwrap_or_else(|| Feeds {
                target: target.clone(),
                slots: Vec::new(),
            })
    }
}

pub(in crate::controller) fn selected(slots: &[Feed], number: u8) -> Feed {
    slots
        .iter()
        .find(|s| s.sensor == number)
        .cloned()
        .unwrap_or_else(|| off(number))
}

impl Controller {
    pub(in crate::controller) fn quadro_feeds_changed(&mut self, sets: Vec<Feeds>) {
        self.quadro.feeds = sets;
        let serials: Vec<_> = self.quadro.feeding.keys().cloned().collect();
        for serial in serials {
            let feeding = &self.quadro.feeding[&serial];
            let saved = self.quadro.saved(&feeding.sent.target);
            if saved.slots != feeding.sent.slots {
                continue;
            }
            if let Some(feeding) = self.quadro.feeding.remove(&serial) {
                self.send_quadro_feeds(feeding.wanted);
            }
        }
    }

    pub(in crate::controller) fn quadro_feeds_refused(&mut self, serial: &str) {
        self.quadro.lost = true;
        self.quadro.feeding.remove(serial);
        if let Some(window) = self.window.upgrade() {
            self.show_quadro_feed(&window.global::<App>());
        }
    }

    /// Changes made while one is on its way go together in the next request.
    fn send_quadro_feeds(&mut self, wanted: Feeds) {
        let serial = wanted.target.serial.clone();
        if let Some(feeding) = self.quadro.feeding.get_mut(&serial) {
            feeding.wanted = wanted;
            return;
        }
        let saved = self.quadro.saved(&wanted.target);
        if saved.slots == wanted.slots {
            return;
        }
        let request = saved.to(&wanted);
        let sent = wanted.clone();
        let feeding = Feeding { sent, wanted };
        self.quadro.feeding.insert(serial.clone(), feeding);
        self.send(request, Awaiting::QuadroFeeds(serial));
    }

    pub(in crate::controller) fn refresh_missing_feeds(&mut self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_feed_quadro() || !self.quadro.devices_current {
            return;
        }
        let quadros = self
            .quadro
            .feeds
            .iter()
            .filter(|set| {
                !self.seen.iter().any(|device| {
                    device.product == USB_PRODUCT_ID && device.serial == set.target.serial
                })
            })
            .flat_map(|set| {
                let name = Source::quadro(&set.target.serial).name;
                set.slots
                    .iter()
                    .map(move |slot| (name.clone(), slot, set.change(slot.sensor, None)))
            });
        let aquaeros = self
            .aquaero
            .feeds
            .iter()
            .filter(|set| {
                !self.seen.iter().any(|device| {
                    device.product == aquaero::USB_PRODUCT_ID
                        && device.serial == set.serial
                        && (device.aquaero.is_some() || device.aquaero_monitor.is_some())
                })
            })
            .flat_map(|set| {
                let name = Source::aquaero_usb(&set.serial, "aquaero").name;
                set.slots
                    .iter()
                    .map(move |slot| (name.clone(), slot, set.change(slot.sensor, None)))
            });
        let (labels, missing): (Vec<SharedString>, Vec<Request>) = quadros
            .chain(aquaeros)
            .map(|(name, slot, removal)| {
                let label = trf(
                    "{0}, software sensor {1}: {2}",
                    &[&name, &slot.sensor, &self.feed_name(&slot.source)],
                );
                (SharedString::from(label), removal)
            })
            .unzip();
        if missing != self.quadro.missing
            || !app.get_missing_feeds().iter().eq(labels.iter().cloned())
        {
            self.quadro.missing = missing;
            app.set_missing_feed_session(app.get_missing_feed_session().wrapping_add(1));
            app.set_missing_feeds(labels.as_slice().into());
        }
    }

    pub(in crate::controller) fn remove_missing_feed(&mut self, row: i32, session: i32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if !app.get_can_feed_quadro() || session != app.get_missing_feed_session() {
            return;
        }
        if let Some(removal) = self.quadro.missing.get(row as usize) {
            self.send(removal.clone(), Awaiting::Other);
        }
    }

    pub(in crate::controller) fn feed_name(&self, id: &str) -> String {
        if id.is_empty() {
            return tr("Off");
        }
        self.catalogue
            .iter()
            .find(|info| info.id.strip_prefix("host/") == Some(id))
            .map(|info| &info.title)
            .or_else(|| {
                let live = self.host_sensors.iter().find(|info| info.id == id);
                live.map(|info| &info.name)
            })
            .cloned()
            .unwrap_or_else(|| trf("Unavailable: {0}", &[&id]))
    }

    fn feed_problem(&self, target: &Target) -> &str {
        self.seen
            .iter()
            .find(|d| d.product == USB_PRODUCT_ID && d.serial == target.serial)
            .map(|d| d.feed_problem.as_str())
            .unwrap_or_default()
    }

    pub(in crate::controller) fn feed_sample(&self, feed: &Feed) -> (Option<f64>, Option<i16>) {
        let input = self.reading_raw(&format!("host/{}", feed.source));
        let preview = input.and_then(|v| feed.value((v * 100.0).round() as i64));
        (input, preview)
    }

    fn show_fan_inputs(&self, app: &App, target: &Target) {
        let Some(edit) = &self.quadro.edit else {
            return;
        };
        let set = self.quadro.saved(target);
        let problem = self.feed_problem(target);
        let prefix = Source::quadro(&target.serial).prefix;
        let inputs: Vec<_> = Fan::all()
            .map(|fan| {
                let source = fan_source(&edit.after, fan).unwrap_or(-1);
                let key = match source {
                    0..=3 => format!("temp{}", source + 1),
                    4 => "flow1".to_owned(),
                    5..=20 => format!("soft{}", source - 4),
                    _ => {
                        return FanInput {
                            source,
                            ..Default::default()
                        };
                    }
                };
                let value = self.reading_raw(&format!("host/{prefix}{key}"));
                let mut input = FanInput {
                    source,
                    present: value.is_some(),
                    value: value.map_or(0, |v| (v * 100.0).round() as i32),
                    ..Default::default()
                };
                if source >= 5
                    && app.get_can_feed_quadro()
                    && let Some(feed) = set
                        .slots
                        .iter()
                        .find(|slot| i32::from(slot.sensor) == source - 4)
                {
                    input.saved = self.feed_name(&feed.source).into();
                    input.problem = if set.target != *target {
                        tr("The saved source is paused because the firmware or profile changed.")
                            .into()
                    } else if !problem.is_empty() {
                        problem.into()
                    } else if self.feed_sample(feed).1.is_none() {
                        tr("The saved source has no usable temperature.").into()
                    } else {
                        SharedString::default()
                    };
                }
                input
            })
            .collect();
        if !app.get_fan_inputs().iter().eq(inputs.iter().cloned()) {
            app.set_fan_inputs(inputs.as_slice().into());
        }
    }

    pub(in crate::controller) fn show_quadro_feed(&self, app: &App) {
        let Some(target) = &self.quadro.target else {
            return;
        };
        if self.quadro.view == Some(DeviceView::Fans) {
            return self.show_fan_inputs(app, target);
        }
        if self.quadro.view != Some(DeviceView::Sensors) || !app.get_can_feed_quadro() {
            return;
        }
        let set = self.quadro.wanted(target);
        let previous = app.get_quadro_feed();
        let number = previous.sensor.clamp(1, 16) as u8;
        let feed = selected(&set.slots, number);
        let mut sources = vec![SharedString::from(tr("Off"))];
        let mut index = 0;
        for info in self.host_sensors.iter().filter(|info| Feed::offered(info)) {
            if info.id == feed.source {
                index = sources.len();
            }
            sources.push(self.feed_name(&info.id).into());
        }
        if index == 0 && !feed.source.is_empty() {
            index = sources.len();
            sources.push(self.feed_name(&feed.source).into());
        }
        if !app.get_feed_sources().iter().eq(sources.iter().cloned()) {
            app.set_feed_sources(sources.as_slice().into());
        }
        let (input, preview) = self.feed_sample(&feed);
        let temperature = |v: Option<f64>| {
            SharedString::from(v.map_or_else(|| "—".to_owned(), |x| format!("{x:.2} °C")))
        };
        let state = SensorFeed {
            sensor: i32::from(number),
            source: index as i32,
            multiplier: feed.thousandths,
            offset: feed.offset_hundredths,
            input: temperature(input),
            preview: temperature(preview.map(|v| f64::from(v) / 100.0)),
            outputs: self
                .quadro
                .edit
                .as_ref()
                .map(|e| affected(&e.after, number))
                .unwrap_or_default()
                .into(),
            problem: self.feed_problem(target).into(),
            paused: set.target != *target,
            fed: set
                .slots
                .iter()
                .filter_map(|slot| {
                    let source = app
                        .get_quadro_sources()
                        .row_data(usize::from(slot.sensor) + 4)?;
                    Some(source.name.to_string())
                })
                .collect::<Vec<_>>()
                .join(", ")
                .into(),
            ..Default::default()
        };
        if state.sensor != previous.sensor || state.paused != previous.paused {
            app.set_feed_session(app.get_feed_session().wrapping_add(1));
        }
        if state != previous {
            app.set_quadro_feed(state);
        }
    }

    pub(in crate::controller) fn edit_quadro_feed(&mut self, field: &str, value: i32) {
        let (Some(window), Some(target)) = (self.window.upgrade(), &self.quadro.target) else {
            return;
        };
        let app = window.global::<App>();
        let set = self.quadro.wanted(target);
        let mut shown = app.get_quadro_feed();
        let sensor = shown.sensor as u8;
        if field == "slot" {
            if (0..16).contains(&value) {
                shown.sensor = value + 1;
                app.set_quadro_feed(shown);
                app.set_feed_session(app.get_feed_session().wrapping_add(1));
                self.show_quadro_feed(&app);
            }
            return;
        }
        let mut feed = selected(&set.slots, sensor);
        match field {
            "source" if value == 0 => feed = off(sensor),
            _ if set.target != *target || self.quadro.edit.is_none() => return,
            "source" if value > 0 => {
                let Some(source) = self
                    .host_sensors
                    .iter()
                    .filter(|info| Feed::offered(info))
                    .nth(value as usize - 1)
                else {
                    return;
                };
                feed.source.clone_from(&source.id);
            }
            "multiplier" => feed.thousandths = value,
            "offset" => feed.offset_hundredths = value,
            _ => return,
        }
        let after = set.with(sensor, (!feed.source.is_empty()).then_some(feed));
        self.send_quadro_feeds(after);
        self.show_quadro_feed(&app);
    }
}
