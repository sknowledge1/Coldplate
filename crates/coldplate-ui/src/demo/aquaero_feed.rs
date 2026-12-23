use coldplate_engine::session::Session;
use coldplate_ipc::SeenDevice;
use coldplate_ipc::aquaero::{Sent, Snapshot};
use coldplate_proto::aquaero::{SOFTWARE_SENSOR_COUNT, SoftwareValues};

use super::{AQUAERO_5_SERIAL, AQUAERO_SERIAL};

const SERIALS: [&str; 2] = [AQUAERO_SERIAL, AQUAERO_5_SERIAL];

#[derive(Default)]
pub(super) struct Fed {
    sent: [[Option<(i16, u64)>; SOFTWARE_SENSOR_COUNT]; 2],
    ages: [[Option<Sent>; SOFTWARE_SENSOR_COUNT]; 2],
    listed: [[bool; SOFTWARE_SENSOR_COUNT]; 2],
}

impl Fed {
    pub(super) fn hear(&mut self, session: &Session, time: u64) -> bool {
        for (serial, sent) in SERIALS.iter().zip(&mut self.sent) {
            for (slot, value) in sent
                .iter_mut()
                .zip(session.aquaero_values(serial).into_iter().flatten())
            {
                if let Some(value) = value {
                    *slot = Some((*value, time));
                }
            }
        }
        let ages = self.sent.map(|unit| {
            unit.map(|slot| {
                slot.map(|(_, at)| {
                    if time.saturating_sub(at) < 5 {
                        Sent::Now
                    } else {
                        Sent::At(at)
                    }
                })
            })
        });
        std::mem::replace(&mut self.ages, ages) != ages
    }

    pub(super) fn mark(&self, devices: &mut [SeenDevice]) {
        for (serial, ages) in SERIALS.iter().zip(&self.ages) {
            if let Some(device) = devices.iter_mut().find(|d| d.serial == *serial)
                && ages.iter().any(Option::is_some)
            {
                device.software_sent = ages.to_vec();
            }
        }
    }

    pub(super) fn grew(&mut self) -> bool {
        let listed = self.sent.map(|unit| unit.map(|slot| slot.is_some()));
        let grew = listed != self.listed;
        self.listed = listed;
        grew
    }

    pub(super) fn list(&self, unit: usize, shown: &mut SoftwareValues) {
        for (slot, listed) in shown.iter_mut().zip(self.listed[unit]) {
            if listed {
                slot.get_or_insert(0);
            }
        }
    }

    pub(super) fn show(
        &self,
        unit: usize,
        setup: &Snapshot,
        shown: &mut SoftwareValues,
        time: u64,
    ) {
        let Some(stored) = &setup.controllers else {
            return;
        };
        for ((slot, sent), stored) in shown.iter_mut().zip(self.sent[unit]).zip(&stored.software) {
            if let Some((value, at)) = sent {
                *slot = if time.saturating_sub(at) < u64::from(stored.timeout) {
                    Some(value)
                } else {
                    stored.fallback
                };
            }
        }
    }
}
