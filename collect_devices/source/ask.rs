use std::collections::BTreeMap;

use coldplate_i18n::{tr, trf, trn};
use coldplate_proto::octo::FlowSensorType;
use coldplate_proto::{aquastream, aquastream_xt, d5next};

use crate::families::{self, Family, NAME, name_slots};
use crate::record::Recording;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Output {
    #[default]
    Unsure,
    Fan,
    Pump,
    Shared,
    Empty,
}

impl Output {
    const ALL: [Self; 5] = [
        Self::Unsure,
        Self::Fan,
        Self::Pump,
        Self::Shared,
        Self::Empty,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Unsure => "unsure",
            Self::Fan => "fan",
            Self::Pump => "pump",
            Self::Shared => "shared",
            Self::Empty => "empty",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Said {
    #[default]
    Unsure,
    Yes,
    No,
}

impl Said {
    pub fn key(self) -> &'static str {
        match self {
            Self::Unsure => "unsure",
            Self::Yes => "yes",
            Self::No => "no",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Topic {
    Output(usize),
    Aquabus(u8),
    Alarms,
    Display,
    Light,
    Sensors,
    Flow,
    Coolant,
    Strips,
    Signal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Choice(Vec<String>),
    Text,
}

#[derive(Clone, Debug)]
pub(crate) struct Question {
    pub place: u8,
    pub topic: Topic,
    pub device: String,
    pub text: String,
    pub help: String,
    pub form: Form,
}

impl Question {
    pub fn optional(&self) -> bool {
        !matches!(
            self.topic,
            Topic::Output(_) | Topic::Aquabus(_) | Topic::Alarms
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Choice(usize),
    Text(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Device {
    pub outputs: Vec<Output>,
    pub alarms: Said,
    pub display: String,
    pub light: String,
    pub sensors: String,
    pub flow: Option<usize>,
    pub coolant: Option<usize>,
    pub strips: String,
    pub signal: String,
}

impl Device {
    pub fn typed(&self) -> impl Iterator<Item = &str> {
        [
            &self.display,
            &self.light,
            &self.sensors,
            &self.strips,
            &self.signal,
        ]
        .into_iter()
        .map(String::as_str)
        .filter(|text| !text.is_empty())
    }

    pub fn said(&self) -> Vec<(&'static str, String)> {
        let flow = [
            self.flow
                .and_then(|n| Some(FlowSensorType::ALL.get(n)?.name().to_owned())),
            self.coolant
                .and_then(|n| Some((*COOLANTS.get(n)?).to_owned())),
        ];
        let flow: Vec<String> = flow.into_iter().flatten().collect();
        let alarms = match self.alarms {
            Said::Unsure => String::new(),
            said => said.key().to_owned(),
        };
        [
            ("alarms", alarms),
            ("display", self.display.clone()),
            ("light", self.light.clone()),
            ("sensors", self.sensors.clone()),
            ("flow", flow.join(", ")),
            ("strips", self.strips.clone()),
            ("signal", self.signal.clone()),
        ]
        .into_iter()
        .filter(|(_, text)| !text.is_empty())
        .collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answers {
    pub devices: BTreeMap<u8, Device>,
    pub aquabus: BTreeMap<(u8, u8), Said>,
}

const COOLANTS: [&str; 4] = [
    "DP Ultra, fittings over 7 mm",
    "DP Ultra, fittings up to 7 mm",
    "water, fittings over 7 mm",
    "water, fittings up to 7 mm",
];

impl Answers {
    pub fn typed(&self) -> bool {
        self.devices
            .values()
            .any(|device| device.typed().next().is_some())
    }

    pub fn forget_typed(&mut self) {
        for device in self.devices.values_mut() {
            *device = Device {
                outputs: std::mem::take(&mut device.outputs),
                alarms: device.alarms,
                flow: device.flow,
                coolant: device.coolant,
                ..Device::default()
            };
        }
    }

    pub fn expect(&mut self, questions: &[Question]) {
        for question in questions {
            match question.topic {
                Topic::Output(n) => {
                    let device = self.devices.entry(question.place).or_default();
                    device
                        .outputs
                        .resize(device.outputs.len().max(n + 1), Output::Unsure);
                }
                Topic::Aquabus(to) => {
                    self.aquabus.entry((question.place, to)).or_default();
                }
                _ => {}
            }
        }
    }

    pub fn give(&mut self, question: &Question, reply: &Reply) {
        let device = self.devices.entry(question.place).or_default();
        let text = match reply {
            Reply::Text(text) => text.split_whitespace().collect::<Vec<_>>().join(" "),
            Reply::Choice(_) => String::new(),
        };
        let choice = match reply {
            Reply::Choice(n) => *n,
            Reply::Text(_) => 0,
        };
        let said = [Said::Unsure, Said::Yes, Said::No]
            .get(choice)
            .copied()
            .unwrap_or_default();
        match question.topic {
            Topic::Output(n) => {
                device
                    .outputs
                    .resize(device.outputs.len().max(n + 1), Output::Unsure);
                device.outputs[n] = Output::ALL.get(choice).copied().unwrap_or_default();
            }
            Topic::Aquabus(to) => {
                self.aquabus.insert((question.place, to), said);
            }
            Topic::Alarms => device.alarms = said,
            Topic::Display => device.display = text,
            Topic::Light => device.light = text,
            Topic::Sensors => device.sensors = text,
            Topic::Flow => device.flow = choice.checked_sub(1),
            Topic::Coolant => device.coolant = choice.checked_sub(1),
            Topic::Strips => device.strips = text,
            Topic::Signal => device.signal = text,
        }
    }
}

fn topics(key: &str) -> &'static [Topic] {
    use Topic::{Coolant, Display, Flow, Light, Sensors, Signal, Strips};
    match key {
        "octo" | "quadro" => &[Light, Sensors, Flow, Coolant, Strips, Signal],
        "d5next" => &[Display, Light, Sensors, Flow, Coolant, Strips, Signal],
        "highflow" => &[Display, Light, Sensors, Coolant, Strips, Signal],
        "aquaero4" | "aquaero5" | "aquaero6" | "aquaduct_ii_iii" | "aquaduct_iv_v" => {
            &[Display, Sensors, Flow, Coolant]
        }
        "highflow_usb" | "mps" => &[Sensors, Coolant],
        "farbwerk360" | "farbwerk_usb" => &[Light, Sensors, Strips],
        "vision" | "leakshield" => &[Display, Sensors],
        "aquastream" => &[Light, Sensors, Flow, Coolant, Strips],
        "aquastream_xt" | "poweradjust3" => &[Sensors, Flow, Coolant],
        _ => &[Display, Light, Sensors],
    }
}

fn wording(topic: Topic) -> (String, String, Form) {
    let or_unsure = |choices: Vec<String>| {
        let mut all = vec![tr("Not sure")];
        all.extend(choices);
        Form::Choice(all)
    };
    match topic {
        Topic::Output(_) => (
            String::new(),
            String::new(),
            or_unsure(vec![
                tr("Fan"),
                tr("Pump"),
                // i18n: a pump and fans on one output
                tr("Pump and fans"),
                tr("Nothing"),
            ]),
        ),
        Topic::Aquabus(_) => (
            String::new(),
            String::new(),
            or_unsure(vec![tr("Yes"), tr("No")]),
        ),
        Topic::Alarms => (
            tr("Are alarms switched on for the QUADRO?"),
            tr("Coldplate cannot read them. Not sure counts as yes."),
            or_unsure(vec![tr("Yes"), tr("No")]),
        ),
        Topic::Display => (
            tr("What does its display show right now?"),
            tr("For example: coolant 31 °C and flow 120 l/h"),
            Form::Text,
        ),
        Topic::Light => (
            tr("Which colours do its lights show right now?"),
            tr("For example: all blue, slowly pulsing"),
            Form::Text,
        ),
        Topic::Sensors => (
            tr("Which sensors are connected, and what do they measure?"),
            tr("For example: sensor 1 in the coolant, sensor 2 in the case"),
            Form::Text,
        ),
        Topic::Flow => (
            tr("Which flow meter is connected?"),
            String::new(),
            or_unsure(
                FlowSensorType::ALL
                    .iter()
                    .map(|sensor| sensor.name().to_owned())
                    .collect(),
            ),
        ),
        Topic::Coolant => (
            tr("Coolant and fitting diameter"),
            String::new(),
            or_unsure(vec![
                tr("DP Ultra · over 7 mm"),
                tr("DP Ultra · up to 7 mm"),
                tr("Water · over 7 mm"),
                tr("Water · up to 7 mm"),
            ]),
        ),
        Topic::Strips => (
            tr("Which LED strips are connected?"),
            tr("For example: two strips with 30 LEDs each"),
            Form::Text,
        ),
        Topic::Signal => (
            tr("Is a cable plugged into its signal output? Where does it go?"),
            tr("For example: to the power switch pins of the mainboard"),
            Form::Text,
        ),
    }
}

pub(crate) fn names(recording: &Recording, family: &Family) -> Vec<String> {
    let Some((names, first)) = family.names.and_then(|n| Some((n, n.outputs?))) else {
        return Vec::new();
    };
    let Some(report) = recording
        .files
        .get(&format!("feature-{:02x}.bin", names.report))
    else {
        return Vec::new();
    };
    let Some(slots) = name_slots(report.len()) else {
        return Vec::new();
    };
    (first..first + family.outputs)
        .map(|slot| {
            let at = slots.first + slot * NAME;
            let text: Vec<u8> = report[at..at + NAME]
                .iter()
                .copied()
                .take_while(|&b| b != 0)
                .collect();
            String::from_utf8(text)
                .unwrap_or_else(|text| text.as_bytes().iter().map(|&b| char::from(b)).collect())
        })
        .collect()
}

fn speeds(recording: &Recording, family: &Family) -> Vec<Option<u16>> {
    recording
        .stream
        .iter()
        .rev()
        .find(|(_, report)| {
            family
                .status
                .is_some_and(|(_, id)| report.first() == Some(&id))
        })
        .map_or_else(Vec::new, |(_, report)| family.speeds(report))
}

#[derive(Debug, PartialEq, Eq)]
struct Match {
    first: usize,
    same: usize,
    turning: usize,
}

fn compare(outputs: &[Option<u16>], slots: &[Option<u16>], first: &[usize]) -> Option<Match> {
    let near = |a: u16, b: u16| a.abs_diff(b) <= (a.max(b) / 100).max(10);
    let turning = outputs
        .iter()
        .filter(|rpm| rpm.is_some_and(|rpm| rpm > 0))
        .count();
    first
        .iter()
        .filter_map(|&first| {
            let slots = slots.get(first..first + outputs.len())?;
            let same = outputs
                .iter()
                .zip(slots)
                .filter(|pair| matches!(pair, (Some(a), Some(b)) if *a > 0 && near(*a, *b)))
                .count();
            Some(Match {
                first,
                same,
                turning,
            })
        })
        .max_by_key(|found| (found.same, std::cmp::Reverse(found.first)))
}

fn comparison(found: Option<&Match>, outputs: usize) -> String {
    match found {
        Some(found) if found.turning > 0 => trn(
            "{0} of {n} turning fan has the speed of an aquaero output from {1} to {2}.",
            "{0} of {n} turning fans have the speed of an aquaero output from {1} to {2}.",
            found.turning,
            &[&found.same, &(found.first + 1), &(found.first + outputs)],
        ),
        _ => tr("No fan turns right now, so the speeds do not show it."),
    }
}

pub(crate) fn output(product: u16, n: usize) -> String {
    match (product, n) {
        (
            d5next::USB_PRODUCT_ID | aquastream::USB_PRODUCT_ID | aquastream_xt::USB_PRODUCT_ID,
            0,
        ) => tr("Fan output"),
        (d5next::USB_PRODUCT_ID, _) => tr("Pump"),
        _ => trf("Output {0}", &[&(n + 1)]),
    }
}

pub(crate) fn about_outputs(asked: &[Question]) -> Vec<String> {
    let mut lines = Vec::new();
    if asked.iter().any(|q| matches!(q.topic, Topic::Output(_))) {
        // i18n: Pump and fans is one of the answers
        lines.push(tr(
            "If a pump shares an output with fans, choose Pump and fans.",
        ));
        if cfg!(target_os = "linux") {
            // i18n: Not sure is one of the answers
            lines.push(tr("An output left at Not sure is treated like a pump."));
        }
    }
    lines
}

pub(crate) fn label(recordings: &[Recording], recording: &Recording) -> String {
    let same = recordings
        .iter()
        .filter(|other| other.product_name == recording.product_name)
        .count();
    if same > 1 {
        // i18n: {0} is a device model, {1} its number among the connected devices
        trf(
            "{0} (device {1})",
            &[&recording.product_name, &recording.place],
        )
    } else {
        recording.product_name.clone()
    }
}

pub(crate) fn questions(recordings: &[Recording]) -> Vec<Question> {
    let mut needed = Vec::new();
    let mut optional = Vec::new();
    let families: Vec<_> = recordings.iter().map(families::of).collect();
    let label = |recording: &Recording| label(recordings, recording);
    for (recording, family) in recordings.iter().zip(&families) {
        let (names, speeds) = (names(recording, family), speeds(recording, family));
        for n in 0..family.outputs {
            let (_, _, form) = wording(Topic::Output(n));
            let mut text = output(recording.product, n);
            if let Some(name) = names.get(n).filter(|name| !name.is_empty()) {
                text.push_str(&format!(" · {name}"));
            }
            needed.push(Question {
                place: recording.place,
                topic: Topic::Output(n),
                device: label(recording),
                text,
                help: speeds
                    .get(n)
                    .copied()
                    .flatten()
                    .map_or_else(String::new, |rpm| {
                        // i18n: {0} is a fan speed in revolutions per minute
                        trf("{0} rpm now", &[&rpm])
                    }),
                form,
            });
        }
        for &topic in topics(family.key) {
            let (text, help, form) = wording(topic);
            optional.push(Question {
                place: recording.place,
                topic,
                device: label(recording),
                text,
                help,
                form,
            });
        }
    }
    for (hub, hub_family) in recordings.iter().zip(&families) {
        let starts: &[usize] = match hub_family.key {
            "quadro" => &[4, 8],
            "octo" => &[4],
            _ => continue,
        };
        for (aquaero, family) in recordings.iter().zip(&families) {
            if !matches!(family.key, "aquaero5" | "aquaero6") {
                continue;
            }
            let found = compare(&speeds(hub, hub_family), &speeds(aquaero, family), starts);
            let (_, _, form) = wording(Topic::Aquabus(aquaero.place));
            needed.push(Question {
                place: hub.place,
                topic: Topic::Aquabus(aquaero.place),
                device: label(hub),
                // i18n: {0} is an aquaero; aquabus is a product name
                text: trf(
                    "Does an aquabus cable connect it to the {0}?",
                    &[&label(aquaero)],
                ),
                help: comparison(found.as_ref(), hub_family.outputs),
                form,
            });
        }
    }
    if cfg!(target_os = "linux") {
        for (recording, _) in recordings
            .iter()
            .zip(&families)
            .filter(|(_, family)| family.key == "quadro")
        {
            let (text, help, form) = wording(Topic::Alarms);
            needed.push(Question {
                place: recording.place,
                topic: Topic::Alarms,
                device: label(recording),
                text,
                help,
                form,
            });
        }
    }
    needed.extend(optional);
    needed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn aquaero(speeds: &[(usize, u16)]) -> Recording {
        let mut status = vec![0; 903];
        status[0] = 1;
        for &(slot, rpm) in speeds {
            let at = 0x167 + slot * 12;
            status[at..at + 2].copy_from_slice(&rpm.to_be_bytes());
        }
        Recording {
            place: 3,
            product: 0xf001,
            product_name: "aquaero 6".into(),
            stream: vec![(0, status)],
            ..Recording::default()
        }
    }

    #[test]
    fn every_output_is_asked_with_its_name_and_speed_and_defaults_to_unsure() {
        let recordings = demo::recordings();
        let asked = questions(&recordings);
        let outputs: Vec<_> = asked
            .iter()
            .filter(|q| matches!(q.topic, Topic::Output(_)))
            .collect();
        assert_eq!(outputs.len(), 12);
        assert!(outputs[0].text.contains("Front fan"), "{}", outputs[0].text);
        assert!(outputs[0].help.contains("813"), "{}", outputs[0].help);
        let mut answers = Answers::default();
        answers.expect(&asked);
        assert_eq!(answers.devices[&1].outputs.len(), 4);
        answers.give(outputs[1], &Reply::Choice(2));
        assert_eq!(
            answers.devices[&1].outputs[..2],
            [Output::Unsure, Output::Pump]
        );
    }

    #[test]
    fn a_pump_with_a_fan_connector_is_asked_about_its_fan_output() {
        for (product, text) in [
            (0xf00e, "Fan output"),
            (0xf00b, "Fan output"),
            (0xf0b6, "Fan output"),
            (0xf0bd, "Output 1"),
        ] {
            let recording = Recording {
                product,
                ..Recording::default()
            };
            assert_eq!(questions(&[recording])[0].text, text, "{product:04x}");
        }
    }

    #[test]
    fn aquabus_is_asked_only_with_an_aquaero_and_the_speeds_help() {
        let mut recordings = demo::recordings();
        assert!(
            !questions(&recordings)
                .iter()
                .any(|q| matches!(q.topic, Topic::Aquabus(_)))
        );
        let quadro = families::of(&recordings[0]);
        let speeds = speeds(&recordings[0], quadro);
        assert_eq!(speeds.len(), 4);
        let slots: Vec<_> = speeds
            .iter()
            .flatten()
            .zip(8..)
            .map(|(&rpm, slot)| (slot, rpm + 6))
            .collect();
        recordings.push(aquaero(&slots));
        let asked = questions(&recordings);
        let bus: Vec<_> = asked
            .iter()
            .filter(|q| matches!(q.topic, Topic::Aquabus(3)))
            .collect();
        assert_eq!(bus.len(), 2);
        let turning = speeds
            .iter()
            .filter(|rpm| rpm.is_some_and(|rpm| rpm > 0))
            .count();
        assert!(
            bus[0].help.contains(&format!("{turning} of {turning}")),
            "{}",
            bus[0].help
        );
        assert!(bus[0].help.contains("9 to 12"), "{}", bus[0].help);
        let mut answers = Answers::default();
        answers.expect(&asked);
        assert_eq!(answers.aquabus[&(1, 3)], Said::Unsure);
        answers.give(bus[0], &Reply::Choice(1));
        assert_eq!(answers.aquabus[&(1, 3)], Said::Yes);
    }

    #[test]
    fn only_a_quadro_is_asked_about_its_alarms_and_the_answer_is_kept() {
        let asked = questions(&demo::recordings());
        let alarms: Vec<_> = asked.iter().filter(|q| q.topic == Topic::Alarms).collect();
        assert_eq!(alarms.len(), 1);
        assert_eq!((alarms[0].place, alarms[0].optional()), (1, false));
        let mut answers = Answers::default();
        answers.expect(&asked);
        assert!(answers.devices[&1].said().is_empty());
        for (choice, said) in [(1, "yes"), (2, "no")] {
            answers.give(alarms[0], &Reply::Choice(choice));
            answers.forget_typed();
            assert_eq!(answers.devices[&1].said(), [("alarms", said.to_owned())]);
        }
    }

    #[test]
    fn empty_answers_are_left_out() {
        let asked = questions(&demo::recordings());
        let mut answers = Answers::default();
        for question in asked.iter().filter(|q| q.place == 2 && q.optional()) {
            answers.give(
                question,
                &match (&question.form, question.topic) {
                    (_, Topic::Flow) => Reply::Choice(1),
                    (Form::Choice(_), _) => Reply::Choice(0),
                    (Form::Text, Topic::Light) => Reply::Text("  all\nblue ".into()),
                    _ => Reply::Text(" ".into()),
                },
            );
        }
        let said = answers.devices[&2].said();
        assert_eq!(said.len(), 2);
        assert_eq!(said[0], ("light", "all blue".to_owned()));
        assert_eq!(said[1].0, "flow");
    }
}
