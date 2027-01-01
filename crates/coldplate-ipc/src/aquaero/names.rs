use std::collections::BTreeMap;

use coldplate_proto::aquaero::{
    AQUABUS_SENSOR_COUNT, FAN_COUNT, FLOW_COUNT, PUMP_COUNT, SOFTWARE_SENSOR_COUNT,
    TEMPERATURE_COUNT, TemperatureSource, VIRTUAL_SENSOR_COUNT,
};
use serde::{Deserialize, Serialize};

use super::{Control, source_name};
use crate::i18n::{tr, trf};

pub const LONGEST_NAME: usize = 60;

const KINDS: [(&str, usize); 11] = [
    ("temp", 2 * TEMPERATURE_COUNT),
    ("soft", SOFTWARE_SENSOR_COUNT),
    ("virtual", VIRTUAL_SENSOR_COUNT),
    ("aquabus", AQUABUS_SENSOR_COUNT),
    ("flow", FLOW_COUNT),
    ("fan", FAN_COUNT),
    ("pump", PUMP_COUNT),
    ("curve", 4),
    ("pid", 8),
    ("two-point", 16),
    ("preset", 32),
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Names(BTreeMap<String, String>);

fn labelled(own: Option<&str>, original: String) -> String {
    match own {
        Some(own) if own != original => format!("{own} ({original})"),
        _ => original,
    }
}

impl Names {
    pub fn tidied(self) -> Self {
        let mut tidy = Self::default();
        for (key, name) in self.0 {
            let _ = tidy.set(&key, &name);
        }
        tidy
    }

    pub fn takes(key: &str) -> bool {
        Self::place(key).is_some()
    }

    pub fn place(key: &str) -> Option<(usize, usize)> {
        KINDS.iter().enumerate().find_map(|(at, &(kind, count))| {
            let number = key.strip_prefix(kind)?;
            let number = Some(number)
                .filter(|number| !number.starts_with(['0', '+']))
                .and_then(|number| number.parse().ok())?;
            (1..=count).contains(&number).then_some((at, number))
        })
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, key: &str, name: &str) -> Result<(), String> {
        if !Self::takes(key) {
            return Err(tr(
                "This aquaero sensor or output cannot have its own name.",
            ));
        }
        let name = name.trim();
        if name.chars().any(char::is_control) || name.chars().count() > LONGEST_NAME {
            return Err(trf(
                "A name can have up to {0} characters on one line.",
                &[&LONGEST_NAME],
            ));
        }
        if name.is_empty() {
            self.0.remove(key);
        } else {
            self.0.insert(key.to_owned(), name.to_owned());
        }
        Ok(())
    }

    pub fn own(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn reading(&self, slot: &str, original: String) -> String {
        let part = slot.split_once('/').map_or(slot, |(part, _)| part);
        let own = match part.strip_prefix("amplifier") {
            Some(number) => self.own(&format!("fan{number}")),
            None => self.own(part),
        };
        labelled(own, original)
    }

    pub fn fan(&self, number: impl std::fmt::Display) -> String {
        labelled(
            self.own(&format!("fan{number}")),
            trf("Fan {0}", &[&number]),
        )
    }

    pub fn source(&self, raw: u16) -> String {
        let original = source_name(raw);
        match source_slot(raw) {
            Some(slot) => self.reading(&slot, original),
            None => original,
        }
    }

    pub fn control(&self, control: Control, original: String) -> String {
        let own = control_key(control).and_then(|key| self.0.get(&key));
        labelled(own.map(String::as_str), original)
    }
}

pub fn source_slot(raw: u16) -> Option<String> {
    Some(match TemperatureSource::from_raw(raw)? {
        TemperatureSource::Input(n) | TemperatureSource::Expansion(n) => format!("temp{n}"),
        TemperatureSource::Software(n) => format!("soft{n}"),
        TemperatureSource::Virtual(n) => format!("virtual{n}"),
        TemperatureSource::Amplifier(n) => format!("amplifier{n}"),
    })
}

pub fn control_key(control: Control) -> Option<String> {
    Some(match control {
        Control::Curve { number, .. } => format!("curve{number}"),
        Control::Pid { number, .. } => format!("pid{number}"),
        Control::TwoPoint { number, .. } => format!("two-point{number}"),
        Control::Preset { number, .. } => format!("preset{number}"),
        Control::None | Control::Unknown(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stands_before_the_original_and_goes_again() {
        let mut names = Names::default();
        names.set("temp1", "  CPU Radiator Temperature ").unwrap();
        names.set("fan8", "GPU Radiator Fans").unwrap();
        assert_eq!(
            names.reading("temp1", "Temperature input 1".into()),
            "CPU Radiator Temperature (Temperature input 1)"
        );
        assert_eq!(
            names.source(0),
            "CPU Radiator Temperature (Temperature input 1)"
        );
        for slot in ["fan8/speed", "fan8/output", "amplifier8"] {
            assert_eq!(
                names.reading(slot, "Fan 8".into()),
                "GPU Radiator Fans (Fan 8)"
            );
        }
        assert_eq!(names.reading("fan1/speed", "Fan 1".into()), "Fan 1");
        names.set("temp1", " ").unwrap();
        assert_eq!(names.source(0), "Temperature input 1");
        names.set("fan8", "Fan 8").unwrap();
        assert_eq!(names.fan(8), "Fan 8");
    }

    #[test]
    fn only_items_of_an_aquaero_take_a_short_name() {
        let mut names = Names::default();
        for key in ["temp16", "soft8", "virtual4", "flow14", "two-point16"] {
            assert_eq!(names.set(key, "A"), Ok(()));
        }
        for key in [
            "temp0",
            "temp01",
            "temp17",
            "fan13",
            "fan1/speed",
            "relay",
            "",
        ] {
            assert!(names.set(key, "A").is_err());
        }
        assert!(names.set("fan1", &"ä".repeat(LONGEST_NAME)).is_ok());
        assert!(names.set("fan1", &"ä".repeat(LONGEST_NAME + 1)).is_err());
        assert!(names.set("fan1", "A\nB").is_err());
    }
}
