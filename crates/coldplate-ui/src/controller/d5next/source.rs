use coldplate_ipc::d5next::source::{Inputs, missing_source, source_missing};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::d5next::{Channel, Settings};
use slint::SharedString;

use super::super::Controller;

fn proposed_fallback(draft: &Settings, channel: Channel, inputs: Inputs) -> SharedString {
    let Some(source) = source_missing(draft, channel, inputs) else {
        return SharedString::default();
    };
    let reading = match source {
        0 => tr("The coolant temperature is missing."),
        n => trf(
            "Software sensor {0} (numbering unconfirmed) has no reading. Coldplate does not send software readings to the D5 NEXT.",
            &[&n],
        ),
    };
    let fallback = draft.setup(channel).fallback_centipercent;
    let power = format!("{}.{:02} %", fallback / 100, fallback % 100);
    let expected = match channel {
        Channel::Pump => trf(
            "With these settings, expect the pump to use its fallback power of {0}.",
            &[&power],
        ),
        Channel::Fan => trf(
            "With these settings, expect the fan to use its fallback power of {0}.",
            &[&power],
        ),
    };
    format!("{reading} {expected}").into()
}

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
        [Channel::Pump, Channel::Fan].map(|channel| {
            if let Some(draft) = self.d5.draft.as_ref().filter(|draft| {
                draft.control(channel) != saved.control(channel)
                    || draft.setup(channel) != saved.setup(channel)
            }) {
                proposed_fallback(draft, channel, inputs)
            } else {
                missing_source(&saved, channel, inputs).join(" ").into()
            }
        })
    }
}
