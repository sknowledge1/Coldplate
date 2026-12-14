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
        let settings = self
            .d5
            .snapshot
            .as_ref()
            .filter(|_| self.d5.serial.as_deref() == Some(serial))
            .and_then(|snapshot| snapshot.current());
        [Channel::Pump, Channel::Fan].map(|channel| {
            settings
                .as_ref()
                .map(|settings| missing_source(settings, channel, inputs).join(" "))
                .unwrap_or_default()
                .into()
        })
    }
}
