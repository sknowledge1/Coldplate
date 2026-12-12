use coldplate_ipc::i18n::tr;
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
}
