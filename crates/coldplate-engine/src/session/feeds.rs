use coldplate_ipc::aquaero::Feeds as AquaeroFeeds;
use coldplate_ipc::i18n::tr;
use coldplate_ipc::leakshield::{GENERIC_MPS, Input, Sources, Values};
use coldplate_ipc::quadro::{Feed, Feeds, Target, WideChange, WideFeed, WideFeeds};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::aquaero;
use coldplate_proto::octo::Status;
use coldplate_proto::quadro::{SoftwareSensor, SoftwareValues};
use coldplate_proto::{aquastream, aquastream_xt, d5next, devices, highflow, highflow_usb, quadro};

use crate::readings::{Family, Source};

use super::assistant::Reached;
use super::{Outcome, Session, loops};

fn looped() -> String {
    tr(
        "Choose a local reading that does not depend on Home Assistant or on a software or virtual sensor of an aquaero or QUADRO. Temperatures have to be in °C.",
    )
}

impl Session {
    pub(super) fn set_quadro_feeds(
        &mut self,
        target: Target,
        before: Vec<Feed>,
        after: Vec<Feed>,
        wide: Option<WideChange>,
    ) -> Outcome {
        let mut changed = self.config.clone();
        let sets = &mut changed.quadro_feeds;
        let wide_sets = &mut changed.quadro_wide_feeds;
        let previous = sets.iter().find(|s| s.target.serial == target.serial);
        let wide_previous = wide_sets.iter().find(|s| s.target.serial == target.serial);
        let targets = previous.map(|s| &s.target).into_iter();
        let other = targets
            .chain(wide_previous.map(|s| &s.target))
            .any(|saved| !saved.same_device(&target));
        let wide_kept = wide_previous.map_or(&[][..], |s| &s.slots);
        let wide = wide.unwrap_or_else(|| {
            // An older window does not know these. A new source for the same sensor replaces one.
            let added = |slot: &&Feed| !before.contains(slot);
            let replaced = |wide: &WideFeed| {
                let mut added = after.iter().filter(added);
                added.any(|slot| slot.sensor == wide.sensor)
            };
            let kept = wide_kept.iter().filter(|slot| !replaced(slot));
            WideChange {
                before: wide_kept.to_vec(),
                after: kept.cloned().collect(),
            }
        });
        if other || previous.map_or(&[][..], |s| &s.slots) != before || wide_kept != wide.before {
            return Outcome::failed(tr(
                "The QUADRO software sensors changed. Review them again.",
            ));
        }
        if before == after && wide.before == wide.after {
            return Outcome::done(Vec::new());
        }
        let twice = |slot: &Feed| wide.after.iter().any(|wide| wide.sensor == slot.sensor);
        let twice = after.iter().any(twice);
        let added = after.iter().filter(|slot| !before.contains(slot));
        let added = added.map(|slot| &slot.source);
        let wide_added = wide.after.iter().filter(|s| !wide.before.contains(s));
        let added: Vec<_> = added
            .chain(wide_added.map(|slot| &slot.source))
            .cloned()
            .collect();
        let sources = after.iter().map(|slot| &slot.source);
        let problem = sources
            .chain(wide.after.iter().map(|slot| &slot.source))
            .find_map(|source| coldplate_ipc::values::feed_problem(source));
        if let Some(problem) = problem {
            return Outcome::failed(problem);
        }
        sets.retain(|s| s.target.serial != target.serial);
        wide_sets.retain(|s| s.target.serial != target.serial);
        let next = Feeds {
            target: target.clone(),
            slots: after,
        };
        let wide_next = WideFeeds {
            target,
            slots: wide.after,
        };
        if twice
            || !(next.slots.is_empty() || next.valid())
            || !(wide_next.slots.is_empty() || wide_next.valid())
        {
            return Outcome::failed(tr("Check the QUADRO sensor number, multiplier and offset."));
        }
        if !next.slots.is_empty() {
            sets.push(next);
        }
        if !wide_next.slots.is_empty() {
            wide_sets.push(wide_next);
        }
        let blocked = self.blocked_for_quadro();
        for source in added {
            if !self.monitor().quadro || self.config.service.safe_mode {
                return Outcome::failed(crate::quadro::off());
            }
            if !self
                .host_sensors
                .iter()
                .any(|s| s.id == source && Feed::offered(s))
                || blocked.blocks(&format!("host/{source}"))
            {
                return Outcome::failed(tr(
                    "Choose a local reading that does not depend on Home Assistant or a QUADRO software sensor.",
                ));
            }
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.quadro_packets.clear();
        Outcome::done(vec![self.software_sensors_event()])
    }

    pub(super) fn set_aquaero_feeds(
        &mut self,
        serial: String,
        before: Vec<Feed>,
        after: Vec<Feed>,
    ) -> Outcome {
        let mut changed = self.config.clone();
        let sets = &mut changed.aquaero_feeds;
        let previous = sets.iter().find(|s| s.serial == serial);
        if previous.map_or(&[][..], |s| &s.slots) != before {
            return Outcome::failed(tr(
                "The aquaero software sensors changed. Review them again.",
            ));
        }
        if before == after {
            return Outcome::done(Vec::new());
        }
        sets.retain(|s| s.serial != serial);
        if !after.is_empty() {
            let next = AquaeroFeeds {
                serial,
                slots: after,
            };
            if let Some(problem) = next
                .slots
                .iter()
                .find_map(|slot| coldplate_ipc::values::feed_problem(&slot.source))
            {
                return Outcome::failed(problem);
            }
            let added = |slot: &&Feed| !before.contains(slot);
            if next
                .slots
                .iter()
                .filter(added)
                .any(|slot| AquaeroFeeds::loops(&slot.source))
            {
                return Outcome::failed(looped());
            }
            if !next.valid() {
                return Outcome::failed(tr(
                    "Check the aquaero sensor number, multiplier and offset.",
                ));
            }
            let blocked = self.blocked_for_aquaero();
            for slot in next.slots.iter().filter(added) {
                if !self.monitor().aquaero || self.config.service.safe_mode {
                    return Outcome::failed(crate::aquaero::State::Off.text());
                }
                if !self
                    .host_sensors
                    .iter()
                    .any(|s| s.id == slot.source && AquaeroFeeds::offered(s))
                    || blocked.blocks(&format!("host/{}", slot.source))
                {
                    return Outcome::failed(looped());
                }
            }
            sets.push(next);
        }
        if let Err(message) = self.commit(changed) {
            return Outcome::failed(message);
        }
        self.aquaero_packets.clear();
        Outcome::done(vec![self.software_sensors_event()])
    }

    /// The reading of a source in hundredths, unless it depends on what it would feed.
    fn feed_reading(
        &self,
        source: &str,
        offered: fn(&HostSensorInfo) -> bool,
        blocked: &Reached,
        host: &[Option<i64>],
        id: &str,
    ) -> Option<(i64, Unit)> {
        if blocked.blocks(&format!("host/{source}")) || self.looped.contains(id) {
            return None;
        }
        let index = self
            .host_sensors
            .iter()
            .position(|s| s.id == source && offered(s))?;
        Some(((*host.get(index)?)?, self.host_sensors[index].unit))
    }

    pub(super) fn prepare_device_feeds(&mut self, status: Option<&Status>, host: &[Option<i64>]) {
        if !self.asleep && !self.standing_by && !self.config.service.safe_mode {
            self.prepare_quadro_feeds(host);
            self.prepare_quadro_overrides(status, host);
            self.prepare_aquaero_feeds(host);
        }
    }

    fn prepare_aquaero_feeds(&mut self, host: &[Option<i64>]) {
        if self.config.aquaero_feeds.is_empty() || !self.monitor().aquaero {
            return;
        }
        let blocked = self.blocked_for_aquaero();
        let mut packets = Vec::new();
        for set in &self.config.aquaero_feeds {
            let mut values = aquaero::SoftwareValues::default();
            for feed in &set.slots {
                let id = loops::aquaero_slot(&set.serial, feed.sensor);
                let reading =
                    self.feed_reading(&feed.source, AquaeroFeeds::offered, &blocked, host, &id);
                let slot = usize::from(feed.sensor).checked_sub(1);
                if let Some(slot) = slot.and_then(|index| values.get_mut(index)) {
                    *slot = reading.and_then(|(raw, _)| feed.value(raw));
                }
            }
            packets.push((set.serial.clone(), values));
        }
        self.aquaero_packets = packets;
    }

    pub fn aquaero_values(&self, serial: &str) -> Option<&aquaero::SoftwareValues> {
        self.aquaero_packets
            .iter()
            .find_map(|(saved, values)| (saved == serial).then_some(values))
    }

    pub(crate) fn aquaero_feed_gap(&self, serial: &str) -> String {
        let set = self
            .config
            .aquaero_feeds
            .iter()
            .find(|s| s.serial == serial);
        let (Some(set), Some(values)) = (set, self.aquaero_values(serial)) else {
            return String::new();
        };
        let name = Source::aquaero_usb(serial, "aquaero").name;
        set.gap(&name, |slot| {
            usize::from(slot.sensor)
                .checked_sub(1)
                .and_then(|n| *values.get(n)?)
                .is_some()
        })
    }

    fn prepare_quadro_feeds(&mut self, host: &[Option<i64>]) {
        let sources = self.config.quadro_sources();
        if sources.is_empty() || !self.monitor().quadro {
            return;
        }
        let blocked = self.blocked_for_quadro();
        let mut packets = Vec::new();
        for set in sources {
            let mut values = SoftwareValues::default();
            for feed in &set.slots {
                let id = loops::quadro_slot(&set.target.serial, feed.sensor);
                let reading = self.feed_reading(&feed.source, Feed::offered, &blocked, host, &id);
                if let Some(sensor) = SoftwareSensor::from_number(usize::from(feed.sensor)) {
                    values[sensor.index()] = reading.and_then(|(raw, unit)| {
                        feed.sent(
                            raw,
                            coldplate_ipc::values::measured_unit(&feed.source, unit)?,
                        )
                    });
                }
            }
            packets.push((set.target, values));
        }
        self.quadro_packets = packets;
    }

    pub fn quadro_values(&self, target: &Target) -> Option<&SoftwareValues> {
        self.quadro_packets
            .iter()
            .find_map(|(saved, values)| saved.same_device(target).then_some(values))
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
                    None if highflow_usb::is_generic_mps(&device.name) => GENERIC_MPS,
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
                            Family::D5_NEXT.source(serial)
                        } else {
                            Family::AQUASTREAM.source(serial)
                        };
                        usb(&source, "pump/speed", true);
                        usb(&source, "flow", false);
                    }
                    aquastream_xt::USB_PRODUCT_ID => {
                        usb(&Family::AQUASTREAM_XT.source(serial), "pump/speed", true);
                    }
                    highflow_usb::USB_PRODUCT_ID if model != GENERIC_MPS => {
                        usb(&Family::HIGHFLOW_USB.source(serial), "flow", false);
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
