use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::leakshield::{Input, Sources, Values};
use coldplate_ipc::quadro::{Feed, Feeds, Target};
use coldplate_proto::quadro::{SoftwareSensor, SoftwareValues, Temperature};

use super::{Outcome, Session};

impl Session {
    pub(super) fn set_quadro_feeds(
        &mut self,
        target: Target,
        before: Vec<Feed>,
        after: Vec<Feed>,
    ) -> Outcome {
        let mut changed = self.config.clone();
        let sets = &mut changed.quadro_feeds;
        let previous = sets.iter().find(|s| s.target.serial == target.serial);
        if previous.is_some_and(|s| s.target != target)
            || previous.map_or(&[][..], |s| &s.slots) != before
        {
            return Outcome::failed(tr(
                "The QUADRO software sensors changed. Review them again.",
            ));
        }
        if before == after {
            return Outcome::done(Vec::new());
        }
        sets.retain(|s| s.target != target);
        if !after.is_empty() {
            let next = Feeds {
                target,
                slots: after,
            };
            if next
                .slots
                .iter()
                .any(|slot| !coldplate_ipc::values::can_feed_device(&slot.source))
            {
                return Outcome::failed(tr(
                    "A farbwerk USB reading cannot feed a software sensor.",
                ));
            }
            if !next.valid() {
                return Outcome::failed(tr(
                    "Check the QUADRO sensor number, multiplier and offset.",
                ));
            }
            let blocked = self.blocked_for_quadro();
            for slot in next.slots.iter().filter(|s| !before.contains(s)) {
                if !self.monitor().quadro || self.config.service.safe_mode {
                    return Outcome::failed(crate::quadro::off());
                }
                if !self
                    .host_sensors
                    .iter()
                    .any(|s| s.id == slot.source && Feed::offered(s))
                    || blocked.blocks(&format!("host/{}", slot.source))
                {
                    return Outcome::failed(tr(
                        "Choose a local temperature in °C that does not depend on Home Assistant or a QUADRO software sensor.",
                    ));
                }
            }
            sets.push(next);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.quadro_packets.clear();
        Outcome::done(vec![self.software_sensors_event()])
    }

    pub(super) fn prepare_quadro_feeds(&mut self, host: &[Option<i64>]) {
        if self.config.quadro_feeds.is_empty()
            || self.asleep
            || self.standing_by
            || !self.monitor().quadro
            || self.config.service.safe_mode
        {
            return;
        }
        let blocked = self.blocked_for_quadro();
        for set in &self.config.quadro_feeds {
            let mut values = SoftwareValues::default();
            for slot in &set.slots {
                let Some(sensor) = SoftwareSensor::from_number(usize::from(slot.sensor)) else {
                    continue;
                };
                if blocked.blocks(&format!("host/{}", slot.source)) {
                    continue;
                }
                values[sensor.index()] = self
                    .host_sensors
                    .iter()
                    .position(|s| s.id == slot.source && Feed::offered(s))
                    .and_then(|index| *host.get(index)?)
                    .and_then(|raw| slot.value(raw))
                    .map(Temperature);
            }
            self.quadro_packets.push((set.target.clone(), values));
        }
    }

    pub fn quadro_values(&self, target: &Target) -> Option<&SoftwareValues> {
        self.quadro_packets
            .iter()
            .find_map(|(saved, values)| (saved == target).then_some(values))
    }

    pub(crate) fn leak_enabled(&self) -> bool {
        self.monitor().boards && !self.config.service.safe_mode && !self.asleep && !self.standing_by
    }

    pub(crate) fn leak_inputs(
        &self,
        fresh_quadro: impl Fn(&str) -> bool,
        fresh_d5: impl Fn(&str) -> bool,
    ) -> Vec<Input> {
        let mut inputs = Vec::new();
        if let (Some(device), Some(status)) = (&self.device, &self.reading.0)
            && status.serial_text() == device.info.serial
            && status.firmware == device.info.firmware
            && status.firmware >= 1000
        {
            let serial = &device.info.serial;
            inputs.push(Input {
                id: "octo/flow".into(),
                serial: serial.clone(),
                pump: false,
            });
            if let Some(marks) = self.config.pump_marks.get(serial) {
                for (&number, &marked) in marks {
                    if marked {
                        inputs.push(Input {
                            id: format!("octo/fan{number}/speed"),
                            serial: serial.clone(),
                            pump: true,
                        });
                    }
                }
            }
        }
        for device in &self.seen {
            if device.serial.is_empty() {
                continue;
            }
            if device.product == coldplate_proto::quadro::USB_PRODUCT_ID
                && self.monitor().quadro
                && fresh_quadro(&device.serial)
            {
                let source = crate::readings::Source::quadro(&device.serial);
                inputs.push(Input {
                    id: format!("host/{}flow1", source.prefix),
                    serial: device.serial.clone(),
                    pump: false,
                });
                continue;
            }
            if device.product == coldplate_proto::d5next::USB_PRODUCT_ID && fresh_d5(&device.serial)
            {
                let source = crate::readings::Source::d5next(&device.serial);
                for (key, pump) in [("pump/speed", true), ("flow", false)] {
                    inputs.push(Input {
                        id: format!("host/{}{key}", source.prefix),
                        serial: device.serial.clone(),
                        pump,
                    });
                }
            }
            let Some(chip) = device
                .hwmon
                .as_ref()
                .map(|s| &s.chip)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let pump = match device.product {
                coldplate_proto::d5next::USB_PRODUCT_ID | 0xf0b6 => "fan1",
                0xf00b => "fan2",
                coldplate_proto::highflow::USB_PRODUCT_ID | 0xf003 => "",
                _ => continue,
            };
            for sensor in &self.hardware {
                let Some((prefix, slot)) = sensor.id.rsplit_once('/') else {
                    continue;
                };
                if prefix != chip {
                    continue;
                }
                let speed = sensor.unit == Unit::Rpm && slot == pump;
                if speed || (sensor.unit == Unit::LitrePerHour && slot.starts_with("flow")) {
                    inputs.push(Input {
                        id: format!("host/{}", sensor.id),
                        serial: device.serial.clone(),
                        pump: speed,
                    });
                }
            }
        }
        inputs.sort_by(|a, b| a.id.cmp(&b.id));
        inputs
    }

    pub(crate) fn leak_values(
        &self,
        sources: &Sources,
        inputs: &[Input],
    ) -> Result<Values, String> {
        sources.values(inputs, |id| {
            super::Source::parse(id, &self.host_sensors, &[])?
                .read(self.reading.0.as_ref(), &self.reading.1)
        })
    }
}
