use coldplate_engine::readings::Source;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::{Feed, Feeds, Target};
use coldplate_proto::quadro::{Fan, Setting, Settings, SoftwareSensor, USB_PRODUCT_ID};
use slint::{ComponentHandle, Model, SharedString};

use super::{App, Awaiting, Controller, DeviceView, Read};
use crate::QuadroFeed;

fn off(sensor: u8) -> Feed {
    Feed {
        sensor,
        source: String::new(),
        thousandths: 1000,
        offset_hundredths: 0,
    }
}

fn affected(settings: &Settings) -> String {
    let mut outputs = Vec::new();
    for fan in Fan::all() {
        let mut leader = fan;
        for _ in 0..Fan::COUNT {
            let mode = settings.get(Setting::Mode(leader));
            if (1..=2).contains(&mode) {
                let source = settings.get(Setting::Source(leader));
                if (5..=20).contains(&source) {
                    let fallback = settings.get(Setting::FallbackPower(fan)) as f64 / 100.0;
                    outputs.push(trf(
                        "Fan {0} uses software sensor {1}. Fallback power is {2} %.",
                        &[&fan.number(), &(source - 4), &format!("{fallback:.2}")],
                    ));
                }
                break;
            }
            let Some(next) = Fan::new((mode - 3) as usize) else {
                break;
            };
            leader = next;
        }
    }
    outputs.join("\n")
}

impl Read {
    pub(in crate::controller) fn set_feeds(&mut self, sets: Vec<Feeds>) {
        if let Some(target) = &self.target {
            let same = |set: &&Feeds| set.target.serial == target.serial;
            if self.feeds.iter().find(same) != sets.iter().find(same) {
                self.draft = None;
            }
        }
        self.feeds = sets;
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

fn selected(set: &Feeds, number: u8) -> Feed {
    set.slots
        .iter()
        .find(|s| s.sensor == number)
        .cloned()
        .unwrap_or_else(|| off(number))
}

impl Controller {
    fn feed_name(&self, id: &str) -> String {
        if id.is_empty() {
            return tr("Off");
        }
        self.catalogue
            .iter()
            .find(|info| info.id.strip_prefix("host/") == Some(id))
            .map_or_else(
                || trf("Unavailable · {0}", &[&id]),
                |info| info.title.clone(),
            )
    }

    pub(in crate::controller) fn show_quadro_feed(&self, app: &App) {
        let Some(target) =
            self.quadro.target.as_ref().filter(|_| {
                self.quadro.view == Some(DeviceView::Sensors) && app.get_can_feed_quadro()
            })
        else {
            return;
        };
        let set = self.quadro.saved(target);
        let previous = app.get_quadro_feed();
        let number = previous.sensor.clamp(1, 16) as u8;
        let default = selected(&set, number);
        let draft = self.quadro.draft.as_ref().unwrap_or(&default);
        let saved = selected(&set, draft.sensor);
        let slots: Vec<SharedString> = SoftwareSensor::all()
            .map(|s| {
                let label = app
                    .get_setup_sources()
                    .row_data(5 + s.index())
                    .unwrap_or_default();
                match set
                    .slots
                    .iter()
                    .find(|slot| usize::from(slot.sensor) == s.number())
                {
                    None => label,
                    Some(slot) => format!("{label}  ·  {}", self.feed_name(&slot.source)).into(),
                }
            })
            .collect();
        if !app.get_feed_slots().iter().eq(slots.iter().cloned()) {
            app.set_feed_slots(slots.as_slice().into());
        }
        let mut sources = vec![SharedString::from(tr("Off"))];
        let mut index = 0;
        for info in self.host_sensors.iter().filter(|info| Feed::offered(info)) {
            if info.id == draft.source {
                index = sources.len();
            }
            sources.push(self.feed_name(&info.id).into());
        }
        if index == 0 && !draft.source.is_empty() {
            index = sources.len();
            sources.push(self.feed_name(&draft.source).into());
        }
        if !app.get_feed_sources().iter().eq(sources.iter().cloned()) {
            app.set_feed_sources(sources.as_slice().into());
        }
        let id = format!("host/{}", draft.source);
        let input = self.reading_raw(&id);
        let preview = input.and_then(|v| draft.value((v * 100.0).round() as i64));
        let prefix = Source::quadro(&target.serial).prefix;
        let received = self.reading_raw(&format!("host/{prefix}soft{}", draft.sensor));
        let temperature = |v: Option<f64>| {
            SharedString::from(v.map_or_else(|| "—".to_owned(), |x| format!("{x:.2} °C")))
        };
        let problem = self
            .seen
            .iter()
            .find(|d| d.product == USB_PRODUCT_ID && d.serial == target.serial)
            .map(|d| d.feed_problem.as_str())
            .unwrap_or_default();
        let state = QuadroFeed {
            sensor: i32::from(draft.sensor),
            source: index as i32,
            multiplier: draft.thousandths,
            offset: draft.offset_hundredths,
            saved: self.feed_name(&saved.source).into(),
            input: temperature(input),
            preview: temperature(preview.map(|v| f64::from(v) / 100.0)),
            received: temperature(received),
            outputs: self
                .quadro
                .edit
                .as_ref()
                .map(|e| affected(&e.before))
                .unwrap_or_default()
                .into(),
            problem: problem.into(),
            dirty: draft != &saved,
            paused: set.target != *target,
        };
        if state.sensor != previous.sensor
            || state.dirty != previous.dirty
            || state.paused != previous.paused
        {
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
        let set = self.quadro.saved(target);
        let sensor = app.get_quadro_feed().sensor as u8;
        let mut draft = self
            .quadro
            .draft
            .clone()
            .unwrap_or_else(|| selected(&set, sensor));
        match field {
            "slot" if (0..16).contains(&value) => draft = selected(&set, value as u8 + 1),
            "discard" => draft = selected(&set, sensor),
            "source" if value == 0 => draft = off(sensor),
            "source" if value > 0 && set.target == *target => {
                let Some(source) = self
                    .host_sensors
                    .iter()
                    .filter(|info| Feed::offered(info))
                    .nth(value as usize - 1)
                else {
                    return;
                };
                draft.source.clone_from(&source.id);
            }
            "multiplier" => draft.thousandths = value,
            "offset" => draft.offset_hundredths = value,
            _ => return,
        }
        self.quadro.draft = Some(draft);
        self.show_quadro_feed(&app);
    }

    pub(in crate::controller) fn apply_quadro_feed(&mut self) {
        let (Some(target), Some(draft)) = (&self.quadro.target, &self.quadro.draft) else {
            return;
        };
        let set = self.quadro.saved(target);
        if !draft.source.is_empty() && (set.target != *target || self.quadro.edit.is_none()) {
            return;
        }
        let request = set.change(
            draft.sensor,
            (!draft.source.is_empty()).then(|| draft.clone()),
        );
        self.send(request, Awaiting::Other);
    }
}
