use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::leakshield::{Input, Sources, Values};
use coldplate_ipc::quadro::{Feed, Feeds, Target};
use coldplate_proto::quadro::{SoftwareSensor, SoftwareValues, Temperature};
use coldplate_proto::{aquastream, aquastream_xt, d5next, devices, highflow, highflow_usb, quadro};

use crate::readings::Source;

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

    pub(crate) fn leak_inputs(&self, fresh: impl Fn(u16, &str) -> bool) -> Vec<Input> {
        let mut inputs = Vec::new();
        if let (Some(device), Some(status)) = (&self.device, &self.reading.0)
            && status.serial_text() == device.info.serial
            && status.firmware == device.info.firmware
            && status.firmware >= 1000
        {
            let serial = &device.info.serial;
            inputs.push(Input {
                id: "octo/flow".into(),
                model: "OCTO".into(),
                serial: serial.clone(),
                pump: false,
            });
            if let Some(marks) = self.config.pump_marks.get(serial) {
                for (&number, &marked) in marks {
                    if marked {
                        inputs.push(Input {
                            id: format!("octo/fan{number}/speed"),
                            model: "OCTO".into(),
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
            let product = device.product;
            let serial = &device.serial;
            let model = if product == highflow_usb::USB_PRODUCT_ID {
                match highflow_usb::flow_meter_name(&device.name) {
                    Some(meter) => meter,
                    None if highflow_usb::is_generic_mps(&device.name) => "MPS",
                    None => continue,
                }
            } else if let Some(known) = devices::lookup(product) {
                known.name
            } else {
                continue;
            };
            let mut add = |id, pump| {
                inputs.push(Input {
                    id,
                    model: model.into(),
                    serial: serial.clone(),
                    pump,
                })
            };
            if fresh(product, serial) {
                let mut usb = |source: &Source, key: &str, pump| {
                    add(format!("host/{}{key}", source.prefix), pump);
                };
                match product {
                    quadro::USB_PRODUCT_ID if self.monitor().quadro => {
                        usb(&Source::quadro(serial), "flow1", false);
                    }
                    d5next::USB_PRODUCT_ID | aquastream::USB_PRODUCT_ID => {
                        let source = if product == d5next::USB_PRODUCT_ID {
                            Source::d5next(serial)
                        } else {
                            Source::aquastream(serial)
                        };
                        usb(&source, "pump/speed", true);
                        usb(&source, "flow", false);
                    }
                    aquastream_xt::USB_PRODUCT_ID => {
                        usb(&Source::aquastream_xt(serial), "pump/speed", true);
                    }
                    highflow_usb::USB_PRODUCT_ID if model != "MPS" => {
                        usb(&Source::highflow_usb(serial), "flow", false);
                    }
                    _ => {}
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
            let pump = match product {
                d5next::USB_PRODUCT_ID | aquastream_xt::USB_PRODUCT_ID => "fan1",
                aquastream::USB_PRODUCT_ID => "fan2",
                highflow::USB_PRODUCT_ID | highflow_usb::USB_PRODUCT_ID => "",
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
                let flow = product != aquastream_xt::USB_PRODUCT_ID
                    && sensor.unit == Unit::LitrePerHour
                    && slot.starts_with("flow");
                if speed || flow {
                    add(format!("host/{}", sensor.id), speed);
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
