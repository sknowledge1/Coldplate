use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf, trn};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OctoChoice {
    pub selected: Option<String>,
    pub fixed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub separate: Vec<String>,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset_unconfirmed: bool,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unfed: Vec<Unfed>,
    pub code: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Unfed {
    pub output: u8,
    pub sensor: u8,
    pub fallback: u16,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pump: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct OctoRemoval {
    pub serial: String,
    pub description: String,
    pub profiles: Vec<String>,
    pub global_profiles: Vec<String>,
    pub hotkeys: Vec<String>,
    pub home_assistant: Vec<String>,
    pub pumps: Vec<u8>,
    pub actions: Vec<String>,
    pub review: String,
}

impl OctoRemoval {
    pub fn is_empty(&self) -> bool {
        self.description.is_empty()
            && self.profiles.is_empty()
            && self.global_profiles.is_empty()
            && self.hotkeys.is_empty()
    }

    pub fn question(&self) -> String {
        // i18n: asked before removing an unplugged OCTO; {0} is its serial number. A list of what is deleted follows
        let mut lines = vec![trf(
            "Remove the OCTO {0} from Coldplate? This is deleted for good:",
            &[&self.serial],
        )];
        if !self.description.is_empty() {
            // i18n: part of a list of what is deleted; {0} is the description of a device
            lines.push(trf("Its description {0}", &[&self.description]));
        }
        for (names, text) in [
            // i18n: part of a list of what is deleted; {0} is a list of names
            (&self.profiles, tr("Its device profiles: {0}")),
            (
                &self.global_profiles,
                // i18n: part of a list of what is deleted; {0} is a list of names of global profiles
                tr("“Load device profile” for it in the global profiles: {0}"),
            ),
            (
                &self.hotkeys,
                // i18n: part of a list of what is deleted; {0} is a list of names of hotkeys
                tr("“Load device profile” for it in the hotkeys: {0}"),
            ),
        ] {
            if !names.is_empty() {
                lines.push(text.replace("{0}", &names.join(", ")));
            }
        }
        let mut needing: Vec<String> = self
            .pumps
            .iter()
            // i18n: something that needs what is about to be deleted; {0} is the number of a fan output
            .map(|output| trf("the pump at output {0}", &[output]))
            .collect();
        needing.extend(
            self.actions
                .iter()
                // i18n: something that needs what is about to be deleted; {0} is its name
                .map(|name| trf("output action {0}", &[name])),
        );
        if !needing.is_empty() {
            // i18n: {0} lists what needs the actions that are about to be deleted
            lines.push(trf(
                "Those actions are still needed by: {0}.",
                &[&needing.join(", ")],
            ));
        }
        if !self.home_assistant.is_empty() {
            // i18n: {0} is a list of names of global profiles
            lines.push(trf(
                "Home Assistant can no longer choose these global profiles until you allow it again: {0}",
                &[&self.home_assistant.join(", ")],
            ));
        }
        lines.join("\n")
    }
}

fn percent(centipercent: u16) -> String {
    format!("{}", f64::from(centipercent) / 100.0)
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

    pub fn warns(&self) -> bool {
        !self.pumps.is_empty() || self.unfed.iter().any(|unfed| unfed.pump)
    }

    pub fn preview(&self) -> Vec<String> {
        let pumps = self.unfed.iter().filter(|unfed| unfed.pump);
        let mut lines: Vec<String> = pumps
            .clone()
            .filter(|unfed| unfed.fallback == 0)
            .map(|unfed| {
                // i18n: {0} is an output number
                trf(
                    "Output {0} drives a pump or gives its settings to one. After the switch it gets no more software sensor values from this computer, and about 15 s later that pump gets its fallback of 0 %. At 0 % some pumps stop and others run at full power.",
                    &[&unfed.output],
                )
            })
            .collect();
        lines.extend(pumps.filter(|unfed| unfed.fallback != 0).map(|unfed| {
            // i18n: {0} is an output number, {1} a percentage
            trf(
                "Output {0} drives a pump or gives its settings to one. After the switch it gets no more software sensor values from this computer, and about 15 s later that pump runs at its fallback of {1} %.",
                &[&unfed.output, &percent(unfed.fallback)],
            )
        }));
        let (pump, reset) = self.reset_preview();
        lines.extend(pump);
        lines.extend(reset);
        if self.unfed.is_empty() {
            return lines;
        }
        let outputs: Vec<u8> = self.unfed.iter().map(|unfed| unfed.output).collect();
        let fallbacks = self
            .unfed
            .iter()
            .map(|unfed| {
                // i18n: one output and its fallback power; {0} is an output number, {1} a percentage
                trf(
                    "output {0} at {1} %",
                    &[&unfed.output, &percent(unfed.fallback)],
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        // i18n: {0} lists the numbers of OCTO outputs, {1} each with its fallback power, {n} how many there are
        lines.push(trn(
            "After the switch, output {0} gets no more software sensor values from this computer. About 15 s later it runs at its fallback: {1}.",
            "After the switch, outputs {0} get no more software sensor values from this computer. About 15 s later they run at their fallback: {1}.",
            outputs.len(),
            &[&numbers(&outputs), &fallbacks],
        ));
        lines
    }

    fn reset_preview(&self) -> (Option<String>, Vec<String>) {
        let octo = &self.octo;
        if self.firmware < coldplate_proto::versions::OCTO_OVERRIDE_FROM {
            return (
                None,
                // i18n: {0} is a USB serial number, {1} the firmware version the OCTO reports, {2} a version number such as 1017
                vec![trf(
                    "OCTO {0} runs firmware {1}. Coldplate sends overrides only from firmware {2} on, so it resets none there. Overrides it holds stay.",
                    &[
                        octo,
                        &self.firmware,
                        &coldplate_proto::versions::OCTO_OVERRIDE_FROM,
                    ],
                )],
            );
        }
        if !self.sends() {
            return (
                None,
                // i18n: {0} is a USB serial number
                vec![trf(
                    "OCTO {0} holds no overrides. The service lets go of it without sending anything.",
                    &[octo],
                )],
            );
        }
        let pump = (!self.pumps.is_empty()).then(|| {
            // i18n: {0} lists the numbers of OCTO outputs, {n} how many there are
            trn(
                "Output {0} drives a pump or gives its settings to one. Resetting its override changes what the pump gets: if the override was raising it, the pump can run slower.",
                "Outputs {0} drive a pump or give their settings to one. Resetting their overrides changes what the pump gets: if an override was raising it, the pump can run slower.",
                self.pumps.len(),
                &[&numbers(&self.pumps)],
            )
        });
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
        lines.push(tr(
            "If the OCTO does not confirm the reset within a few seconds, the service still switches and says so.",
        ));
        (pump, lines)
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
