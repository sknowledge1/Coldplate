use coldplate_ipc::d5next::source::{Inputs, missing_source};
use coldplate_proto::d5next::{Channel, Settings};
use slint::SharedString;

use super::super::Controller;
use crate::FanInput;

impl Controller {
    pub(in crate::controller) fn d5_source_notes(
        &self,
        serial: &str,
        inputs: Inputs,
    ) -> [SharedString; 2] {
        let Some(settings) = self.d5_shown(serial) else {
            return Default::default();
        };
        [Channel::Pump, Channel::Fan].map(|channel| {
            missing_source(&settings, channel, inputs)
                .unwrap_or_default()
                .into()
        })
    }

    pub(in crate::controller) fn d5_inputs(
        &self,
        serial: &str,
        reading: impl Fn(u16) -> Option<f64>,
    ) -> [FanInput; 2] {
        let Some(settings) = self.d5_shown(serial) else {
            return Default::default();
        };
        [Channel::Pump, Channel::Fan].map(|channel| {
            let source = settings.control(channel).source.0;
            let value = reading(source);
            FanInput {
                source: source.into(),
                present: value.is_some(),
                value: value.map_or(0, |degrees| (degrees * 100.0).round() as i32),
                ..Default::default()
            }
        })
    }

    fn d5_shown(&self, serial: &str) -> Option<Settings> {
        let saved = self
            .d5
            .snapshot
            .as_ref()
            .filter(|_| self.d5.serial.as_deref() == Some(serial))?
            .current()?;
        Some(self.d5.draft.clone().unwrap_or(saved))
    }
}
