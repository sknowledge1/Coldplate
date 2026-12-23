use std::ops::RangeInclusive;

use coldplate_proto::aquaero::SOFTWARE_SENSOR_COUNT;
use serde::{Deserialize, Serialize};

use crate::i18n::trf;
use crate::quadro::{Feed, valid_slots};
use crate::{HostSensorInfo, Request, Unit, values};

const KERNEL_COMPUTED: RangeInclusive<usize> = 9..=20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feeds {
    pub serial: String,
    pub slots: Vec<Feed>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sent {
    Now,
    At(u64),
}

impl Feeds {
    pub fn offered(info: &HostSensorInfo) -> bool {
        values::software_sensor_unit(info.unit)
            && !matches!(info.unit, Unit::Fahrenheit | Unit::Kelvin)
            && Self::allowed(&info.id)
    }

    pub fn loops(id: &str) -> bool {
        let Some((device, key)) = id.rsplit_once('/') else {
            return false;
        };
        let number = |prefix| {
            key.strip_prefix(prefix)
                .and_then(|n| n.parse::<usize>().ok())
        };
        let computed = number("soft").or_else(|| number("virtual")).is_some();
        if device.starts_with("hwmon/aquaero") {
            number("temp").is_some_and(|n| KERNEL_COMPUTED.contains(&n))
        } else {
            device.starts_with("hwmon/quadro")
                || computed && (device.starts_with("aquaero") || device.starts_with("quadro/"))
        }
    }

    fn allowed(id: &str) -> bool {
        !id.is_empty()
            && values::can_feed_device(id)
            && !id.starts_with("remote/")
            && !Self::loops(id)
    }

    pub fn valid(&self) -> bool {
        !self.serial.is_empty() && valid_slots(&self.slots, SOFTWARE_SENSOR_COUNT, Self::allowed)
    }

    pub fn gap(&self, name: &str, sent: impl Fn(&Feed) -> bool) -> String {
        let missing: Vec<_> = self
            .slots
            .iter()
            .filter(|slot| !sent(slot))
            .map(|slot| slot.sensor.to_string())
            .collect();
        if missing.is_empty() {
            String::new()
        } else {
            // i18n: {0} is the name of an aquaero, {1} lists the numbers of software sensors, such as "1, 6"
            trf(
                "No value is sent to {0} for software sensors {1}. The source is missing, out of range, switched off or not allowed for an aquaero.",
                &[&name, &missing.join(", ")],
            )
        }
    }

    pub fn change(&self, sensor: u8, replacement: Option<Feed>) -> Request {
        Request::SetAquaeroFeeds {
            serial: self.serial.clone(),
            before: self.slots.clone(),
            after: crate::quadro::with_slot(&self.slots, sensor, replacement),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(sensor: u8, source: &str) -> Feed {
        Feed {
            sensor,
            source: source.into(),
            thousandths: 1000,
            offset_hundredths: 0,
        }
    }

    fn offered(id: &str, unit: Unit) -> bool {
        Feeds::offered(&HostSensorInfo {
            id: id.into(),
            name: String::new(),
            unit,
            folder: Vec::new(),
        })
    }

    #[test]
    fn a_plain_number_a_speed_and_a_signed_temperature_can_feed_an_aquaero() {
        for (id, unit) in [
            ("virtual/1", Unit::Number),
            ("virtual/1", Unit::Celsius),
            ("hwmon/k10temp/temp1", Unit::Celsius),
            ("aquaero/temp1", Unit::Celsius),
            ("aquaero-usb/12345-00001/fan3/speed", Unit::Rpm),
            ("hwmon/aquaero-1/temp8", Unit::Celsius),
        ] {
            assert!(offered(id, unit), "{id}");
        }
        for (id, unit) in [
            ("virtual/1", Unit::Fahrenheit),
            ("virtual/1", Unit::Kelvin),
            ("virtual/1", Unit::Volt),
            ("remote/room", Unit::Celsius),
            ("", Unit::Celsius),
        ] {
            assert!(!offered(id, unit), "{id} {unit:?}");
        }
    }

    #[test]
    fn values_that_can_come_from_a_software_sensor_cannot_feed_one() {
        for id in [
            "aquaero/soft6",
            "aquaero/virtual1",
            "aquaero-usb/12345-00001/soft1",
            "aquaero-usb/12345-00001/virtual4",
            "hwmon/aquaero-1/temp9",
            "hwmon/aquaero-1/temp20",
            "hwmon/quadro-1/temp5",
            "quadro/12345-00001/soft2",
        ] {
            assert!(!offered(id, Unit::Celsius), "{id}");
        }
    }

    #[test]
    fn slots_are_one_to_eight_and_used_once() {
        let valid = |slots| {
            Feeds {
                serial: "12345-00001".into(),
                slots,
            }
            .valid()
        };
        assert!(valid(vec![feed(1, "a"), feed(8, "a")]));
        assert!(!valid(vec![]));
        assert!(!valid(vec![feed(0, "a")]));
        assert!(!valid(vec![feed(9, "a")]));
        assert!(!valid(vec![feed(1, "a"), feed(1, "b")]));
        assert!(!valid(vec![feed(1, "aquaero/soft1")]));
    }
}
