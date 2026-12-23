use coldplate_engine::session::Session;
use coldplate_ipc::aquaero::Snapshot;
use coldplate_proto::aquaero::{SOFTWARE_SENSOR_COUNT, SoftwareValues};

use super::{AQUAERO_5_SERIAL, AQUAERO_SERIAL};

const SERIALS: [&str; 2] = [AQUAERO_SERIAL, AQUAERO_5_SERIAL];

#[derive(Default)]
pub(super) struct Fed {
    sent: [[Option<(i16, u64)>; SOFTWARE_SENSOR_COUNT]; 2],
    listed: [[bool; SOFTWARE_SENSOR_COUNT]; 2],
}

impl Fed {
    pub(super) fn hear(&mut self, session: &Session, time: u64) {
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
