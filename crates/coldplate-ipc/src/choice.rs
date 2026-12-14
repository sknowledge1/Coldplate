use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf, trn};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OctoChoice {
    pub selected: Option<String>,
    pub fixed: bool,
    pub needs_choice: bool,
    #[serde(default)]
    pub unsaved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fan_overrides: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<OverrideReset>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reset_result: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OverrideReset {
    pub octo: String,
    pub firmware: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fans: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pumps: Vec<u8>,
    pub code: String,
}

fn numbers(list: &[u8]) -> String {
    list.iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl OverrideReset {
    pub fn sends(&self) -> bool {
        self.firmware >= coldplate_proto::versions::OCTO_OVERRIDE_FROM
            && !(self.fans.is_empty() && self.strips.is_empty())
    }

    pub fn preview(&self) -> Vec<String> {
        let octo = &self.octo;
        if self.firmware < coldplate_proto::versions::OCTO_OVERRIDE_FROM {
            // i18n: {0} is a USB serial number, {1} the firmware version the OCTO reports, {2} a version number such as 1017
            return vec![trf(
                "OCTO {0} runs firmware {1}. Coldplate sends overrides only from firmware {2} on, so it resets none there. Overrides it holds stay.",
                &[
                    octo,
                    &self.firmware,
                    &coldplate_proto::versions::OCTO_OVERRIDE_FROM,
                ],
            )];
        }
        if !self.sends() {
            // i18n: {0} is a USB serial number
            return vec![trf(
                "OCTO {0} holds no overrides. The service lets go of it without sending anything.",
                &[octo],
            )];
        }
        // i18n: {0} is a USB serial number; neutral overrides change nothing
        let mut lines = vec![trf(
            "Before it lets go of OCTO {0}, the service sets all its overrides back to neutral: offsets 0 and scale 1.",
            &[octo],
        )];
        if !self.fans.is_empty() {
            // i18n: {0} lists the numbers of OCTO outputs, {n} how many there are
            lines.push(trn(
                "This changes output {0}.",
                "This changes outputs {0}.",
                self.fans.len(),
                &[&numbers(&self.fans)],
            ));
        }
        if !self.strips.is_empty() {
            // i18n: {0} lists the numbers of LED strips, {n} how many there are
            lines.push(trn(
                "This changes the brightness scale of LED strip {0}.",
                "This changes the brightness scale of LED strips {0}.",
                self.strips.len(),
                &[&numbers(&self.strips)],
            ));
        }
        if !self.pumps.is_empty() {
            // i18n: {0} lists the numbers of OCTO outputs, {n} how many there are
            lines.push(trn(
                "Output {0} drives a pump or gives its settings to one. The reset changes what the pump gets: if an override was raising it, the pump can run slower.",
                "Outputs {0} drive a pump or give their settings to one. The reset changes what the pump gets: if an override was raising it, the pump can run slower.",
                self.pumps.len(),
                &[&numbers(&self.pumps)],
            ));
        }
        lines.push(tr(
            "If the OCTO does not confirm the reset within a few seconds, the service still switches and says so.",
        ));
        lines
    }
}

impl OctoChoice {
    pub fn overrides_note(&self) -> String {
        if self.fan_overrides.is_empty() {
            return String::new();
        }
        let outputs = numbers(&self.fan_overrides);
        // i18n: {0} lists the numbers of OCTO outputs that will receive fan overrides
        trf(
            "Check the wiring on outputs {0}. This computer will override their fan settings.",
            &[&outputs],
        )
    }
}
