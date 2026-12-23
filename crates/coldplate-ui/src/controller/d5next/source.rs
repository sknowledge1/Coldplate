use coldplate_ipc::d5next::source::{Inputs, missing_source};
use coldplate_proto::d5next::Channel;
use slint::SharedString;

use super::super::Controller;

impl Controller {
    pub(in crate::controller) fn d5_source_notes(
        &self,
        serial: &str,
        inputs: Inputs,
    ) -> [SharedString; 2] {
        let Some(saved) = self
            .d5
            .snapshot
            .as_ref()
            .filter(|_| self.d5.serial.as_deref() == Some(serial))
            .and_then(|snapshot| snapshot.current())
        else {
            return Default::default();
        };
        let settings = self.d5.draft.as_ref().unwrap_or(&saved);
        [Channel::Pump, Channel::Fan].map(|channel| {
            missing_source(settings, channel, inputs)
                .unwrap_or_default()
                .into()
        })
    }
}
