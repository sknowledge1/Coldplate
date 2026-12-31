use std::collections::BTreeMap;

use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::quadro::Overriding;
use coldplate_ipc::values::Source;
use coldplate_ipc::{Event, FanOverride};
use coldplate_proto::octo::Status;
use coldplate_proto::quadro::{Fan, Override, Overrides, STRIP_CHANNEL};

use super::overrides::{as_sent, drives_no_override, override_input};
use super::{Outcome, Session};

/// What was sent to a connected QUADRO, and what it reports.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Held {
    pub sent: Option<Overrides>,
    pub reported: Option<[Override; Fan::COUNT]>,
}

impl Session {
    pub(super) fn set_quadro_override(
        &mut self,
        serial: &str,
        channel: u8,
        settings: FanOverride,
    ) -> Outcome {
        let Some(place) = usize::from(channel)
            .checked_sub(1)
            .filter(|place| *place <= STRIP_CHANNEL)
        else {
            return Outcome::failed(trf("There is no fan {0}.", &[&channel]));
        };
        let strip = place == STRIP_CHANNEL;
        let settings = if strip {
            FanOverride {
                input_offset: 0.0,
                output_offset: 0.0,
                input_source: String::new(),
                output_source: String::new(),
                ..settings
            }
        } else {
            settings
        };
        let numbers_ok = Override::typed_offset(settings.input_offset).is_some()
            && Override::typed_offset(settings.output_offset).is_some()
            && Override::typed_scale(settings.output_scale).is_some();
        let sources = [
            &settings.input_source,
            &settings.output_source,
            &settings.scale_source,
        ];
        if !numbers_ok || sources.iter().any(|id| id.len() > 200) {
            return Outcome::failed(tr(
                "An input offset is up to 100 K either way, an output offset up to 100 % either \
                 way, and an output scale between 0 and 10.",
            ));
        }
        if settings.linked {
            if let Some(refused) = drives_no_override(&settings) {
                return refused;
            }
            let blocked = self.blocked_for_overrides();
            if sources.iter().any(|id| blocked.blocks(id)) {
                return Outcome::failed(tr(
                    "A reading that depends on Home Assistant cannot drive an override of a QUADRO.",
                ));
            }
        }
        if !(settings.is_none() || self.monitor().quadro && !self.config.service.safe_mode) {
            return Outcome::failed(crate::quadro::off());
        }
        let mut changed = self.config.clone();
        let units = &mut changed.play.quadro_overrides;
        let at = units.iter().position(|unit| unit.serial == serial);
        if at.is_none() && settings.is_none() && !settings.linked {
            return Outcome::done(Vec::new());
        }
        let at = at.unwrap_or(units.len());
        if at == units.len() {
            units.push(coldplate_ipc::quadro::Overrides {
                serial: serial.to_owned(),
                channels: Vec::new(),
            });
        }
        let channels = &mut units[at].channels;
        channels.resize(STRIP_CHANNEL + 1, FanOverride::default());
        channels[place] = settings;
        match self.commit(changed) {
            Ok(_) => Outcome::done(vec![self.quadro_overrides_event(serial)]),
            Err(message) => Outcome::failed(message),
        }
    }

    pub(super) fn link_quadro_override(
        &mut self,
        serial: &str,
        channel: u8,
        name: &str,
        parts: [bool; 3],
    ) -> Outcome {
        let strip = usize::from(channel) == STRIP_CHANNEL + 1;
        let parts = if strip {
            [false, false, parts[2]]
        } else {
            parts
        };
        let stored = &self.config.play.quadro_overrides;
        let current = stored
            .iter()
            .find(|unit| unit.serial == serial)
            .and_then(|unit| unit.channels.get(usize::from(channel).checked_sub(1)?))
            .cloned()
            .unwrap_or_default();
        let output = if strip {
            "strip".to_owned()
        } else {
            format!("fan{channel}")
        };
        let name = match name.trim() {
            "" if strip => tr("Strip"),
            "" => trf("Fan {0}", &[&channel]),
            name => name.chars().take(40).collect(),
        };
        let mut linked = current.linked_to_inputs(channel, [false; 3]);
        let mut inputs = self.config.play.inputs.clone();
        let sources = [
            &mut linked.input_source,
            &mut linked.output_source,
            &mut linked.scale_source,
        ];
        for (part, source) in sources.into_iter().enumerate() {
            if !parts[part] {
                continue;
            }
            // The number of the device keeps two QUADROs apart. An ID has at most 32 characters.
            let kind = ["input-offset", "output-offset", "output-scale"][part];
            let id = format!("q{serial}-{output}-{kind}");
            *source = format!("host/input/{id}");
            if !inputs.iter().any(|input| input.id == id) {
                let icon = if strip { "sun" } else { "fan" };
                inputs.push(override_input(id, &format!("QUADRO.{name}"), part, icon));
            }
        }
        let made = self.set_inputs(inputs);
        if made.reply != [Event::Done] {
            return made;
        }
        let mut outcome = self.set_quadro_override(serial, channel, linked);
        let mut broadcast = made.broadcast;
        broadcast.append(&mut outcome.broadcast);
        outcome.broadcast = broadcast;
        outcome
    }

    pub(super) fn prepare_quadro_overrides(
        &mut self,
        status: Option<&Status>,
        host: &[Option<i64>],
    ) {
        let stored = &self.config.play.quadro_overrides;
        if stored.is_empty() || !self.monitor().quadro {
            return;
        }
        let blocked = self.blocked_for_overrides();
        let source =
            |id: &str| Source::parse(id, &self.host_sensors, &self.config.software_sensors);
        let read = |id: &str| {
            if blocked.blocks(id) {
                return None;
            }
            source(id)?.read(status, host)
        };
        let unit = |id: &str| source(id)?.unit(&self.host_sensors, &self.config.software_sensors);
        let packets = stored.iter().map(|unit_of| {
            let mut wanted = Overrides::default();
            for (one, stored) in wanted.iter_mut().zip(&unit_of.channels) {
                *one = as_sent(stored.now(&read, &unit));
            }
            (unit_of.serial.clone(), wanted)
        });
        self.quadro_override_packets = packets.collect();
    }

    /// What this QUADRO should hold, or nothing while nothing may be sent.
    pub fn quadro_overrides(&self, serial: &str) -> Option<&Overrides> {
        self.quadro_override_packets.get(serial)
    }

    /// The same, but linked parts that slow a fan are let go, because nothing will update them.
    pub(crate) fn quadro_release(&self, serial: &str, sent: Overrides) -> Overrides {
        let mut released = sent;
        let stored = self.config.play.quadro_overrides.iter();
        let links = stored
            .filter(|unit| unit.serial == serial)
            .flat_map(|unit| &unit.channels);
        for (fan, link) in released[..STRIP_CHANNEL].iter_mut().zip(links) {
            if !link.linked {
                continue;
            }
            if !link.input_source.is_empty() {
                fan.input_offset = fan.input_offset.max(Override::NONE.input_offset);
            }
            if !link.output_source.is_empty() {
                fan.output_offset = fan.output_offset.max(Override::NONE.output_offset);
            }
            if !link.scale_source.is_empty() {
                fan.output_scale = fan.output_scale.max(Override::NONE.output_scale);
            }
        }
        released
    }

    /// Takes what the connected QUADROs hold now, and names each one where that changed.
    pub(crate) fn quadros_hold(&mut self, held: BTreeMap<String, Held>) -> Vec<Event> {
        let mut changed: Vec<String> = Vec::new();
        for serial in self.quadros_held.keys().chain(held.keys()) {
            if self.quadros_held.get(serial) != held.get(serial) && !changed.contains(serial) {
                changed.push(serial.clone());
            }
        }
        self.quadros_held = held;
        self.forget_neutral_overrides();
        changed
            .iter()
            .map(|serial| self.quadro_overrides_event(serial))
            .collect()
    }

    /// Once a QUADRO has the neutral packet, there is nothing left to remember.
    fn forget_neutral_overrides(&mut self) {
        let neutral = Some(Overrides::default());
        let held = &self.quadros_held;
        let done = |unit: &coldplate_ipc::quadro::Overrides| {
            unit.is_none()
                && held
                    .get(&unit.serial)
                    .is_some_and(|held| held.sent == neutral)
        };
        if !self.config.play.quadro_overrides.iter().any(done) {
            return;
        }
        let mut changed = self.config.clone();
        changed.play.quadro_overrides.retain(|unit| !done(unit));
        if let Err(problem) = self.commit(changed) {
            eprintln!("QUADRO overrides: {problem}");
        }
    }

    fn quadro_overrides_event(&self, serial: &str) -> Event {
        let stored = self.config.play.quadro_overrides.iter();
        let mut overrides = stored
            .filter(|unit| unit.serial == serial)
            .map(|unit| unit.channels.clone())
            .next()
            .unwrap_or_default();
        overrides.resize(STRIP_CHANNEL + 1, FanOverride::default());
        let held = self.quadros_held.get(serial).copied().unwrap_or_default();
        let list = |values: &[Override]| values.iter().copied().map(Overriding::from).collect();
        Event::QuadroOverrides {
            serial: serial.to_owned(),
            overrides,
            sent: held.sent.map(|sent| list(&sent)),
            reported: held.reported.map(|reported| list(&reported)),
        }
    }

    pub(super) fn quadro_overrides_events(&self) -> Vec<Event> {
        let stored = self.config.play.quadro_overrides.iter();
        let mut serials: Vec<_> = stored.map(|unit| &unit.serial).collect();
        serials.extend(self.quadros_held.keys());
        serials.sort();
        serials.dedup();
        serials
            .into_iter()
            .map(|serial| self.quadro_overrides_event(serial))
            .collect()
    }
}
