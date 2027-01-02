use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use coldplate_ipc::Category;
use coldplate_ipc::i18n::trf;
use coldplate_proto::octo::Status;

use super::{Config, Session, Source};
use crate::readings::Source as Device;

const FIRST_KERNEL_SLOT: usize = 5;

pub(super) fn octo_slot(index: usize) -> String {
    format!("octo/soft{}", index + 1)
}

pub(super) fn quadro_slot(serial: &str, number: u8) -> String {
    format!("host/{}soft{number}", Device::quadro(serial).prefix)
}

pub(super) fn aquaero_slot(serial: &str, number: u8) -> String {
    format!(
        "host/{}soft{number}",
        Device::aquaero_usb(serial, "aquaero").prefix
    )
}

fn refused(slot: &str) -> String {
    let (device, number) = named(slot);
    // i18n: {0} is the number of a software sensor, {1} the model of its controller, such as OCTO
    trf(
        "This would give software sensor {0} of the {1} its own value back, and a fan could follow an old reading. Choose another source.",
        &[&number, &device],
    )
}

fn named(slot: &str) -> (&'static str, &str) {
    let device = if slot.starts_with("octo/") {
        "OCTO"
    } else if slot.starts_with("host/quadro/") {
        "QUADRO"
    } else {
        "aquaero"
    };
    let number = slot.rsplit_once("soft").map_or(slot, |(_, number)| number);
    (device, number)
}

struct Wiring {
    slots: Vec<String>,
    sources: HashMap<String, Vec<String>>,
}

impl Wiring {
    fn new(config: &Config, octo_chip: Option<&str>, quadro_chip: Option<&str>) -> Self {
        let mut wiring = Self {
            slots: Vec::new(),
            sources: HashMap::new(),
        };
        for (index, source) in config.software_sensors.iter().enumerate() {
            if let Some(source) = source {
                wiring.fed(octo_slot(index), source, octo_chip, index);
            }
        }
        let quadros = config.quadro_sources();
        let quadro_chip = quadro_chip.filter(|_| quadros.len() == 1);
        for set in &quadros {
            for slot in &set.slots {
                let id = quadro_slot(&set.target.serial, slot.sensor);
                let index = usize::from(slot.sensor).saturating_sub(1);
                wiring.fed(id, &slot.source, quadro_chip, index);
            }
        }
        for set in &config.aquaero_feeds {
            for slot in &set.slots {
                let id = aquaero_slot(&set.serial, slot.sensor);
                wiring.fed(id, &slot.source, None, 0);
            }
        }
        if !wiring.slots.is_empty() {
            for sensor in config.play.sensors.iter().filter(|sensor| sensor.active) {
                wiring.sources.insert(
                    format!("host/{}", sensor.host_id()),
                    sensor.graph.sources().map(str::to_owned).collect(),
                );
            }
            for action in config.play.actions.iter().filter(|action| action.active) {
                wiring.sources.insert(
                    format!("host/{}", action.host_id()),
                    action.graph.sources().map(str::to_owned).collect(),
                );
            }
        }
        wiring
    }

    fn fed(&mut self, slot: String, source: &str, chip: Option<&str>, index: usize) {
        if let Some(chip) = chip {
            self.sources.insert(
                format!("host/{chip}/temp{}", index + FIRST_KERNEL_SLOT),
                vec![slot.clone()],
            );
        }
        self.sources
            .insert(slot.clone(), vec![format!("host/{source}")]);
        self.slots.push(slot);
    }

    fn outside_sources(&self, slot: &str) -> Option<Vec<String>> {
        let mut seen = HashSet::new();
        let mut outside = Vec::new();
        let mut next = vec![slot];
        let mut looped = false;
        while let Some(id) = next.pop() {
            for source in self.sources.get(id).into_iter().flatten() {
                looped |= source == slot;
                if !seen.insert(source.as_str()) {
                    continue;
                }
                if self.sources.contains_key(source) {
                    next.push(source);
                } else {
                    outside.push(source.clone());
                }
            }
        }
        looped.then_some(outside)
    }

    fn loops(&self) -> BTreeMap<String, Vec<String>> {
        self.slots
            .iter()
            .filter_map(|slot| Some((slot.clone(), self.outside_sources(slot)?)))
            .collect()
    }
}

impl Session {
    fn loops(&self, config: &Config) -> BTreeMap<String, Vec<String>> {
        let chip = |name: &str| {
            let mut chips: Vec<&str> = self
                .host_sensors
                .iter()
                .filter_map(|sensor| Some(sensor.id.rsplit_once('/')?.0))
                .filter(|chip| chip.starts_with(name))
                .collect();
            chips.dedup();
            match chips[..] {
                [chip] => Some(chip),
                _ => None,
            }
        };
        Wiring::new(config, chip("hwmon/octo"), chip("hwmon/quadro")).loops()
    }

    pub(super) fn check_loops(&self, config: &Config) -> Result<(), String> {
        let next = self.loops(config);
        if next.is_empty() {
            return Ok(());
        }
        let old = self.loops(&self.config);
        match next.keys().find(|slot| !old.contains_key(*slot)) {
            Some(slot) => Err(refused(slot)),
            None => Ok(()),
        }
    }

    pub(super) fn follow_loops(&mut self, status: Option<&Status>, host: &[Option<i64>]) {
        let looped: BTreeSet<String> = self
            .loops(&self.config)
            .into_iter()
            .filter(|(_, outside)| {
                !outside.iter().any(|id| {
                    Source::parse(id, &self.host_sensors, &self.config.software_sensors)
                        .and_then(|source| source.read(status, host))
                        .is_some()
                })
            })
            .map(|(slot, _)| slot)
            .collect();
        for slot in looped.difference(&self.looped) {
            let (device, number) = named(slot);
            // i18n: a line of the event log; {0} is the number of a software sensor, {1} the model of its controller, such as OCTO
            let line = trf(
                "Software sensor {0} of the {1} gets no value: only its own value comes back to it. Choose another source.",
                &[&number, &device],
            );
            self.events.note_as(Category::Warning.name(), &line);
        }
        for slot in self.looped.difference(&looped) {
            let (device, number) = named(slot);
            // i18n: a line of the event log; {0} is the number of a software sensor, {1} the model of its controller, such as OCTO
            let line = trf(
                "Software sensor {0} of the {1} no longer depends on its own value alone.",
                &[&number, &device],
            );
            self.events.note(&line);
        }
        self.looped = looped;
    }
}
