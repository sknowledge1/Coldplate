use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Unit;
use crate::graph::Graph;
use crate::i18n::{tr, tr_later, tr_static, trf};

fn yes() -> bool {
    true
}

fn hundred() -> f64 {
    100.0
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

pub fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 32
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The serial number of the QUADRO a [`Deed::DeviceProfile`] names. An OCTO's stands alone,
/// so older versions look for an OCTO that does not exist.
pub fn quadro_of(target: &str) -> Option<&str> {
    let half = |part: &str| {
        part.len() == 5
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && part.parse::<u16>().is_ok()
    };
    target.strip_prefix("quadro/").filter(|serial| {
        serial
            .split_once('-')
            .is_some_and(|(first, second)| half(first) && half(second))
    })
}

pub fn quadro_target(serial: &str) -> String {
    format!("quadro/{serial}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ControlKind {
    #[default]
    Slider,
    Dial,
    Number,
    Button,
    Action,
}

impl ControlKind {
    pub const ALL: [Self; 5] = [
        Self::Slider,
        Self::Dial,
        Self::Number,
        Self::Button,
        Self::Action,
    ];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: a kind of control an input value is set with
            Self::Slider => tr_static("Slider"),
            // i18n: a kind of control an input value is set with: a knob to turn
            Self::Dial => tr_static("Control dial"),
            // i18n: a kind of control an input value is set with: a field to type a number into
            Self::Number => tr_static("Numeric input"),
            // i18n: a kind of control an input value is set with
            Self::Button => tr_static("Button"),
            // i18n: a kind of control an input value is set with: something to press that
            // i18n: has no face of its own, for hotkeys, output actions and global profiles
            Self::Action => tr_static("Action"),
        }
    }

    pub fn presses(self) -> bool {
        matches!(self, Self::Button | Self::Action)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Press {
    #[default]
    Absolute,
    Relative,
    Reset,
    Loop,
}

impl Press {
    pub const ALL: [Self; 4] = [Self::Absolute, Self::Relative, Self::Reset, Self::Loop];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: what a press of a button does to a value: it becomes the button's number
            Self::Absolute => tr_static("Absolute"),
            // i18n: what a press of a button does to a value: the button's number is added
            Self::Relative => tr_static("Relative"),
            // i18n: what a press of a button does to a value: it becomes what it starts with
            Self::Reset => tr_static("Reset"),
            // i18n: what a press of a button does to a value: the button's number is added,
            // i18n: and past one end of its range the value comes back in at the other
            Self::Loop => tr_static("Relative (loop)"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct InputControl {
    pub id: String,
    #[serde(default)]
    pub kind: ControlKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub press: Press,
    #[serde(default, skip_serializing_if = "is_default")]
    pub value: f64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub tray: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

impl InputControl {
    pub fn slider() -> Self {
        Self {
            id: "slider".to_string(),
            kind: ControlKind::Slider,
            // i18n: the name of the control a new input value starts with
            name: tr("Slider"),
            press: Press::Absolute,
            value: 0.0,
            tray: false,
            icon: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "InputFile")]
pub struct InputValue {
    pub id: String,
    pub name: String,
    pub active: bool,
    #[serde(flatten, with = "crate::unit_field")]
    pub unit: Unit,
    pub decimals: u8,
    pub minimum: f64,
    pub maximum: f64,
    pub startup: f64,
    pub restore: bool,
    pub controls: Vec<InputControl>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct InputFile {
    id: String,
    name: String,
    #[serde(default = "yes")]
    active: bool,
    #[serde(flatten, with = "crate::unit_field")]
    unit: Unit,
    #[serde(default)]
    decimals: u8,
    #[serde(default)]
    minimum: f64,
    #[serde(default = "hundred")]
    maximum: f64,
    #[serde(default)]
    startup: f64,
    #[serde(default)]
    restore: bool,
    #[serde(default)]
    tray: bool,
    controls: Option<Vec<InputControl>>,
    #[serde(default)]
    icon: String,
}

impl From<InputFile> for InputValue {
    fn from(file: InputFile) -> Self {
        let controls = file.controls.unwrap_or_else(|| {
            vec![InputControl {
                tray: file.tray,
                ..InputControl::slider()
            }]
        });
        Self {
            id: file.id,
            name: file.name,
            active: file.active,
            unit: file.unit,
            decimals: file.decimals,
            minimum: file.minimum,
            maximum: file.maximum,
            startup: file.startup,
            restore: file.restore,
            controls,
            icon: file.icon,
        }
    }
}

impl InputValue {
    pub fn host_id(&self) -> String {
        format!("input/{}", self.id)
    }

    pub fn step(&self) -> f64 {
        10f64.powi(-i32::from(self.decimals.min(MOST_DECIMALS)))
    }

    fn range(&self) -> (f64, f64) {
        if self.minimum <= self.maximum {
            (self.minimum, self.maximum)
        } else {
            (self.maximum, self.minimum)
        }
    }

    pub fn fitted(&self, value: f64) -> f64 {
        let (low, high) = self.range();
        let parts = 10f64.powi(i32::from(self.decimals.min(MOST_DECIMALS)));
        ((value.clamp(low, high) * parts).round() / parts).clamp(low, high)
    }

    pub fn control(&self, id: &str) -> Option<&InputControl> {
        self.controls.iter().find(|control| control.id == id)
    }

    pub fn pressed(&self, control: &InputControl, now: f64) -> f64 {
        let (low, high) = self.range();
        let value = match control.press {
            Press::Absolute => control.value,
            Press::Relative => now + control.value,
            Press::Reset => self.startup,
            Press::Loop => {
                let stepped = now + control.value;
                if stepped > high {
                    stepped - (high - low)
                } else if stepped < low {
                    stepped + (high - low)
                } else {
                    stepped
                }
            }
        };
        self.fitted(value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct VirtualSensor {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(flatten, with = "crate::unit_field")]
    pub unit: Unit,
    #[serde(default)]
    pub keep: bool,
    #[serde(default = "Graph::empty")]
    pub graph: Graph,
}

impl VirtualSensor {
    pub fn host_id(&self) -> String {
        format!("virtual/{}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct FanOverride {
    pub linked: bool,
    pub input_offset: f64,
    pub output_offset: f64,
    pub output_scale: f64,
    pub input_source: String,
    pub output_source: String,
    pub scale_source: String,
}

impl Default for FanOverride {
    fn default() -> Self {
        Self {
            linked: false,
            input_offset: 0.0,
            output_offset: 0.0,
            output_scale: 1.0,
            input_source: String::new(),
            output_source: String::new(),
            scale_source: String::new(),
        }
    }
}

impl FanOverride {
    pub fn is_none(&self) -> bool {
        if self.linked {
            self.input_source.is_empty()
                && self.output_source.is_empty()
                && self.scale_source.is_empty()
        } else {
            self.input_offset == 0.0 && self.output_offset == 0.0 && self.output_scale == 1.0
        }
    }

    pub fn input_id(fan: u8, part: usize) -> String {
        let part = ["input-offset", "output-offset", "output-scale"][part];
        format!("fan{fan}-{part}")
    }

    pub fn linked_to_inputs(&self, fan: u8, parts: [bool; 3]) -> Self {
        let mut linked = if self.linked {
            self.clone()
        } else {
            Self {
                input_source: String::new(),
                output_source: String::new(),
                scale_source: String::new(),
                ..self.clone()
            }
        };
        linked.linked = true;
        let sources = [
            &mut linked.input_source,
            &mut linked.output_source,
            &mut linked.scale_source,
        ];
        for (part, source) in sources.into_iter().enumerate() {
            if parts[part] {
                *source = format!("host/input/{}", Self::input_id(fan, part));
            }
        }
        linked
    }

    pub fn now(
        &self,
        read: &dyn Fn(&str) -> Option<f64>,
        unit: &dyn Fn(&str) -> Option<Unit>,
    ) -> (f64, f64, f64) {
        if !self.linked {
            return (self.input_offset, self.output_offset, self.output_scale);
        }
        let from = |id: &str, neutral: f64, convert: &dyn Fn(f64, Unit) -> f64| {
            if id.is_empty() || !crate::values::can_drive_override(id) {
                return neutral;
            }
            match (read(id), unit(id)) {
                (Some(value), Some(unit)) => convert(value, unit),
                (Some(value), None) => value,
                (None, _) => neutral,
            }
        };
        (
            from(
                &self.input_source,
                0.0,
                &crate::values::difference_in_held_unit,
            ),
            from(&self.output_source, 0.0, &|value, _| value),
            from(&self.scale_source, 1.0, &|value, unit| {
                if unit == Unit::Percent {
                    value / 100.0
                } else {
                    value
                }
            }),
        )
    }

    pub fn takes(part: usize, unit: Unit) -> bool {
        let plain = matches!(
            unit,
            Unit::Percent | Unit::Number | Unit::Rational | Unit::Times
        );
        plain || (part == 0 && crate::values::is_temperature(unit))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Power {
    #[default]
    ShutDown,
    Restart,
    Suspend,
    Hibernate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    #[default]
    Information,
    Success,
    Warning,
    Error,
}

impl Category {
    pub const ALL: [Self; 4] = [Self::Information, Self::Success, Self::Warning, Self::Error];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: the category of an output action, and the level of a line in the logs
            Self::Information => tr_static("Information"),
            // i18n: the category of an output action, and the level of a line in the logs
            Self::Success => tr_static("Success"),
            // i18n: the category of an output action, and the level of a line in the logs
            Self::Warning => tr_static("Warning"),
            // i18n: the category of an output action, and the level of a line in the logs
            Self::Error => tr_static("Error"),
        }
    }

    pub fn priority(self) -> u8 {
        match self {
            Self::Information => 6,
            Self::Success => 5,
            Self::Warning => 4,
            Self::Error => 3,
        }
    }

    pub fn urgency(self) -> u8 {
        match self {
            Self::Information | Self::Success | Self::Warning => 1,
            Self::Error => 2,
        }
    }
}

pub const DISPLAY_SECONDS: u32 = 15;

fn display_seconds() -> u32 {
    DISPLAY_SECONDS
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Action {
    #[default]
    None,
    Sound {
        sound: String,
    },
    Popup {
        title: String,
        text: String,
        #[serde(default)]
        seconds: u32,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        sound: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
    },
    Notification {
        title: String,
        text: String,
        #[serde(default = "display_seconds")]
        seconds: u32,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        sound: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
    },
    Log {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
    },
    Journal {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
    },
    SwitchProfile {
        profile: u8,
    },
    SetInput {
        input: String,
        value: f64,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        control: String,
    },
    RunCommand {
        command: String,
    },
    StartUnit {
        unit: String,
    },
    Computer {
        what: Power,
    },
    Email {
        account: String,
        to: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        to_name: String,
        subject: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
    },
    Mqtt {
        account: String,
        topic: String,
        payload: String,
        #[serde(default)]
        retain: bool,
        #[serde(default)]
        form: Payload,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        data: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Payload {
    #[default]
    Text,
    Json,
}

pub const MOST_DATA: usize = 32;
pub const MOST_DECIMALS: u8 = 5;
const FINEST: f64 = 100_000.0;

pub fn finely(value: f64) -> i64 {
    (value * FINEST).round() as i64
}

pub fn from_fine(fine: i64) -> f64 {
    fine as f64 / FINEST
}

pub fn new_mail_subject() -> String {
    // i18n: the subject a new e-mail action starts with; keep {name} as it is: it stands for the title of the action
    tr("Coldplate notification, {name}")
}

impl Action {
    pub const KINDS: [&'static str; 13] = [
        // i18n: what an output action does: nothing
        tr_later("None"),
        tr_later("Play a sound"),
        tr_later("Message that stays"),
        tr_later("Notification"),
        tr_later("Event log"),
        // i18n: what an output action does: write a line into the system's log, the journal
        tr_later("System log"),
        tr_later("Load a global profile"),
        tr_later("Set or step an input value"),
        tr_later("Run a command"),
        // i18n: what an output action does; systemd keeps the name, a unit is a service or a timer of it
        tr_later("Start a systemd unit"),
        tr_later("Shut down or suspend"),
        tr_later("Send an e-mail"),
        tr_later("Publish over MQTT"),
    ];

    pub fn data(&self) -> &[String] {
        match self {
            Self::Popup { data, .. }
            | Self::Notification { data, .. }
            | Self::Log { data, .. }
            | Self::Journal { data, .. }
            | Self::Email { data, .. }
            | Self::Mqtt { data, .. } => data,
            _ => &[],
        }
    }

    pub fn data_mut(&mut self) -> Option<&mut Vec<String>> {
        match self {
            Self::Popup { data, .. }
            | Self::Notification { data, .. }
            | Self::Log { data, .. }
            | Self::Journal { data, .. }
            | Self::Email { data, .. }
            | Self::Mqtt { data, .. } => Some(data),
            _ => None,
        }
    }

    pub fn kind(&self) -> usize {
        match self {
            Self::None => 0,
            Self::Sound { .. } => 1,
            Self::Popup { .. } => 2,
            Self::Notification { .. } => 3,
            Self::Log { .. } => 4,
            Self::Journal { .. } => 5,
            Self::SwitchProfile { .. } => 6,
            Self::SetInput { .. } => 7,
            Self::RunCommand { .. } => 8,
            Self::StartUnit { .. } => 9,
            Self::Computer { .. } => 10,
            Self::Email { .. } => 11,
            Self::Mqtt { .. } => 12,
        }
    }

    pub fn of_kind(kind: usize) -> Self {
        match kind {
            1 => Self::Sound {
                sound: String::new(),
            },
            2 => Self::Popup {
                title: "Coldplate".to_string(),
                text: String::new(),
                seconds: DISPLAY_SECONDS,
                sound: String::new(),
                data: Vec::new(),
            },
            3 => Self::Notification {
                title: "Coldplate".to_string(),
                text: String::new(),
                seconds: DISPLAY_SECONDS,
                sound: String::new(),
                data: Vec::new(),
            },
            4 => Self::Log {
                text: String::new(),
                data: Vec::new(),
            },
            5 => Self::Journal {
                text: String::new(),
                data: Vec::new(),
            },
            6 => Self::SwitchProfile { profile: 1 },
            7 => Self::SetInput {
                input: String::new(),
                value: 0.0,
                control: String::new(),
            },
            8 => Self::RunCommand {
                command: String::new(),
            },
            9 => Self::StartUnit {
                unit: String::new(),
            },
            10 => Self::Computer {
                what: Power::ShutDown,
            },
            11 => Self::Email {
                account: String::new(),
                to: String::new(),
                to_name: String::new(),
                subject: new_mail_subject(),
                text: String::new(),
                data: Vec::new(),
            },
            12 => Self::Mqtt {
                account: String::new(),
                topic: String::new(),
                payload: "{value}".to_string(),
                retain: false,
                form: Payload::Json,
                data: Vec::new(),
            },
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OutputAction {
    /// Names its reading in logs, charts and rules. The service gives it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub active: bool,
    #[serde(default = "Graph::empty")]
    pub graph: Graph,
    #[serde(default)]
    pub action: Action,
    /// The message of an action that has no text of its own, only for the event log.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub category: Category,
    #[serde(default, skip_serializing_if = "is_default")]
    pub delay: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub limit: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub repeat: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub log: bool,
}

impl OutputAction {
    pub fn host_id(&self) -> String {
        format!("output/{}", self.id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Compare {
    Less,
    LessOrEqual,
    Equal,
    NotEqual,
    GreaterOrEqual,
    #[default]
    Greater,
    Range,
}

impl Compare {
    pub const ALL: [Self; 7] = [
        Self::Less,
        Self::LessOrEqual,
        Self::Equal,
        Self::GreaterOrEqual,
        Self::Greater,
        Self::NotEqual,
        Self::Range,
    ];

    pub fn sign(self) -> &'static str {
        match self {
            Self::Less => "<",
            Self::LessOrEqual => "≤",
            Self::Equal => "=",
            Self::NotEqual => "≠",
            Self::GreaterOrEqual => "≥",
            Self::Greater => ">",
            // i18n: how a value is compared: it lies between two numbers
            Self::Range => tr_static("in the range of"),
        }
    }

    pub fn holds(self, value: f64, than: f64, to: f64) -> bool {
        match self {
            Self::Less => value < than,
            Self::LessOrEqual => value <= than,
            Self::Equal => (value - than).abs() < 1e-9,
            Self::NotEqual => (value - than).abs() >= 1e-9,
            Self::GreaterOrEqual => value >= than,
            Self::Greater => value > than,
            Self::Range => (than.min(to)..=than.max(to)).contains(&value),
        }
    }

    pub fn holds_within(self, value: f64, than: f64, to: f64, band: f64) -> bool {
        let band = if band.is_finite() { band.max(0.0) } else { 0.0 };
        match self {
            Self::Less | Self::LessOrEqual => self.holds(value, than + band, to),
            Self::GreaterOrEqual | Self::Greater => self.holds(value, than - band, to),
            Self::Range => (than.min(to) - band..=than.max(to) + band).contains(&value),
            Self::Equal | Self::NotEqual => self.holds(value, than, to),
        }
    }

    pub fn has_band(self) -> bool {
        !matches!(self, Self::Equal | Self::NotEqual)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "when", rename_all = "kebab-case")]
pub enum RuleCondition {
    Compare {
        value: String,
        #[serde(default)]
        test: Compare,
        #[serde(default)]
        than: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        to: f64,
        #[serde(default)]
        delay: u32,
        #[serde(default, skip_serializing_if = "is_default")]
        band: f64,
        #[serde(default, skip_serializing_if = "is_default")]
        release: u32,
    },
    Process {
        name: String,
        #[serde(default, skip_serializing_if = "is_default")]
        need: ProcessNeed,
    },
    Time {
        from: u32,
        to: u32,
        days: u8,
    },
    Interval {
        #[serde(default)]
        total: u32,
        #[serde(default)]
        start: u32,
        #[serde(default)]
        active: u32,
    },
}

impl RuleCondition {
    pub const DAY: u32 = 86_400;

    pub fn time_holds(from: u32, to: u32, days: u8, now: u32, weekday: u8) -> bool {
        if days & (1 << weekday) == 0 {
            return false;
        }
        match from.cmp(&to) {
            std::cmp::Ordering::Less => (from..to).contains(&now),
            std::cmp::Ordering::Greater => now >= from || now < to,
            std::cmp::Ordering::Equal => true,
        }
    }

    pub const LONGEST_INTERVAL: u32 = 1000 * 86_400;

    pub const INTERVAL_TOTALS: [u32; 5] = [5, 30, 60, 900, 3600];
    pub const INTERVAL_STARTS: [u32; 6] = [0, 5, 30, 60, 900, 3600];
    pub const INTERVAL_ACTIVES: [u32; 5] = [5, 30, 60, 900, 3600];

    pub fn interval_holds(total: u32, start: u32, active: u32, elapsed: u64) -> bool {
        if total == 0 || active == 0 || start >= total {
            return false;
        }
        let into = elapsed % u64::from(total);
        let end = (u64::from(start) + u64::from(active)).min(u64::from(total));
        (u64::from(start)..end).contains(&into)
    }
}

pub fn duration_text(seconds: u64) -> String {
    if seconds == 0 {
        return "0s".to_string();
    }
    let parts = [
        (seconds / 86_400, "d"),
        (seconds / 3600 % 24, "h"),
        (seconds / 60 % 60, "m"),
        (seconds % 60, "s"),
    ];
    parts
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count}{unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn duration_of(text: &str) -> Option<u64> {
    let text = text.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    if let Ok(seconds) = text.parse::<u64>() {
        return Some(seconds);
    }
    let mut total = 0.0;
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let digits = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .unwrap_or(rest.len());
        let number: f64 = rest[..digits].replace(',', ".").parse().ok()?;
        rest = rest[digits..].trim_start();
        let letters = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let unit = match &rest[..letters] {
            "d" => 86_400.0,
            "h" => 3600.0,
            "m" | "min" => 60.0,
            "s" => 1.0,
            _ => return None,
        };
        rest = rest[letters..].trim_start();
        total += number * unit;
    }
    (total.is_finite() && total < u64::MAX as f64).then(|| total.round() as u64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProcessNeed {
    #[default]
    One,
    All,
    None,
}

impl ProcessNeed {
    pub const ALL: [Self; 3] = [Self::One, Self::All, Self::None];

    pub fn name(self) -> &'static str {
        match self {
            // i18n: how many of the programs a condition names have to run
            Self::One => tr_static("One of them runs"),
            Self::All => tr_static("All of them run"),
            Self::None => tr_static("None of them runs"),
        }
    }

    pub fn holds(self, names: &str, runs: impl Fn(&str) -> bool) -> bool {
        let mut names = names
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .peekable();
        if names.peek().is_none() {
            return false;
        }
        match self {
            Self::One => names.any(runs),
            Self::All => names.all(runs),
            Self::None => !names.any(runs),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoRule {
    pub profile: u8,
    pub conditions: Vec<RuleCondition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Deed {
    GlobalProfile {
        profile: u8,
    },
    DeviceProfile {
        profile: u8,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        serial: String,
    },
    Press {
        input: String,
        control: String,
    },
    DesktopPage {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        page: String,
    },
    ShowPage {
        page: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskedPage {
    Close,
    At(usize),
    Missing,
}

impl AskedPage {
    pub fn of(page: &str, pages: &[String]) -> Self {
        if page.is_empty() {
            return Self::Close;
        }
        pages
            .iter()
            .position(|known| known == page)
            .map_or(Self::Missing, Self::At)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "ProfileFile")]
pub struct GlobalProfile {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Deed>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case", default)]
struct ProfileFile {
    name: String,
    colour: Option<u32>,
    actions: Vec<Deed>,
    icon: String,
    octo: Option<u8>,
    page: String,
}

impl From<ProfileFile> for GlobalProfile {
    fn from(file: ProfileFile) -> Self {
        let mut actions = file.actions;
        if let Some(profile) = file.octo {
            actions.insert(
                0,
                Deed::DeviceProfile {
                    profile,
                    serial: String::new(),
                },
            );
        }
        if !file.page.is_empty() {
            actions.push(Deed::ShowPage { page: file.page });
        }
        Self {
            name: file.name,
            colour: file.colour,
            actions,
            icon: file.icon,
        }
    }
}

impl GlobalProfile {
    pub const COLOURS: [u32; 6] = [0x2D7DA8, 0xB4513E, 0x4C9A5A, 0xA9822F, 0x7A62B8, 0x3F8F8A];

    pub fn colour_at(&self, index: usize) -> u32 {
        self.colour
            .unwrap_or(Self::COLOURS[index % Self::COLOURS.len()])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhenNone {
    #[default]
    Default,
    Keep,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct GlobalProfileStatus {
    pub choosing: bool,
    pub waiting_for_octo: bool,
    pub waiting_for_quadro: bool,
    pub disabled: bool,
}

impl GlobalProfileStatus {
    pub fn notice(self, active: u8) -> Option<String> {
        match active {
            0 if self.choosing => Some(tr("No global profile is active yet.")),
            0 => Some(tr("No global profile is active.")),
            // i18n: {0} is the number of the active global profile
            _ if self.waiting_for_octo && self.waiting_for_quadro => Some(trf(
                "Global profile {0} is waiting for its OCTO and its QUADRO before loading their device profiles.",
                &[&active],
            )),
            // i18n: {0} is the number of the active global profile
            _ if self.waiting_for_quadro => Some(trf(
                "Global profile {0} is waiting for its QUADRO before loading a device profile.",
                &[&active],
            )),
            // i18n: {0} is the number of the active global profile
            _ if self.waiting_for_octo => Some(trf(
                "Global profile {0} is waiting for its OCTO before loading a device profile.",
                &[&active],
            )),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct GlobalProfiles {
    pub automatic: bool,
    #[serde(alias = "fallback")]
    pub default_profile: u8,
    #[serde(skip_serializing_if = "is_default")]
    pub when_none: WhenNone,
    pub restore: bool,
    pub tray: bool,
    pub profiles: Vec<GlobalProfile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<AutoRule>,
}

impl GlobalProfiles {
    pub const COUNT: usize = 4;
    pub const MOST: usize = 16;

    pub fn has(&self, profile: u8) -> bool {
        (1..=self.profiles.len()).contains(&usize::from(profile))
    }

    pub fn remove(&mut self, profile: u8) {
        if !self.has(profile) || usize::from(profile) <= Self::COUNT {
            return;
        }
        self.profiles.remove(usize::from(profile) - 1);
        self.rules.retain(|rule| rule.profile != profile);
        for rule in &mut self.rules {
            rule.profile = Self::renumbered(rule.profile, profile).unwrap_or(0);
        }
        self.default_profile = Self::renumbered(self.default_profile, profile).unwrap_or(1);
    }

    pub fn default_or_first(&self) -> u8 {
        if self.has(self.default_profile) {
            self.default_profile
        } else {
            1
        }
    }

    pub fn default_leaves_settings(&self, octo: Option<&str>) -> bool {
        let loads = |profile: u8| {
            let place = usize::from(profile).checked_sub(1);
            let profile = place.and_then(|place| self.profiles.get(place));
            profile.is_some_and(|profile| {
                profile.actions.iter().any(|deed| match deed {
                    Deed::DeviceProfile { serial, .. } => {
                        serial.is_empty() || octo.is_none_or(|octo| octo == serial)
                    }
                    _ => false,
                })
            })
        };
        self.when_none == WhenNone::Default
            && !loads(self.default_or_first())
            && self.rules.iter().any(|rule| loads(rule.profile))
    }

    pub fn renumbered(profile: u8, removed: u8) -> Option<u8> {
        match profile.cmp(&removed) {
            std::cmp::Ordering::Less => Some(profile),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(profile - 1),
        }
    }
}

impl Default for GlobalProfiles {
    fn default() -> Self {
        Self {
            automatic: false,
            default_profile: 1,
            when_none: WhenNone::Default,
            restore: false,
            tray: true,
            profiles: (1..=Self::COUNT)
                .map(|number| GlobalProfile {
                    // i18n: the name a global profile has until it is given one
                    name: trf("Profile {0}", &[&number]),
                    colour: None,
                    actions: Vec::new(),
                    icon: String::new(),
                })
                .collect(),
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "HotkeyFile")]
pub struct Hotkey {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Names its reading in logs, charts and rules. Unlike the ID it stays
    /// when the keys or the name change.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reading: String,
    pub name: String,
    pub keys: String,
    pub actions: Vec<Deed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct HotkeyFile {
    #[serde(default)]
    id: String,
    #[serde(default)]
    reading: String,
    name: String,
    #[serde(default)]
    keys: String,
    #[serde(default)]
    actions: Vec<Deed>,
    profile: Option<u8>,
}

impl From<HotkeyFile> for Hotkey {
    fn from(file: HotkeyFile) -> Self {
        let mut actions = file.actions;
        if let Some(profile) = file.profile {
            actions.insert(0, Deed::GlobalProfile { profile });
        }
        Self {
            id: file.id,
            reading: file.reading,
            name: file.name,
            keys: file.keys,
            actions,
        }
    }
}

impl Hotkey {
    pub fn host_id(&self) -> String {
        format!("hotkey/{}", self.reading)
    }

    pub const MODIFIERS: [&'static str; 4] = ["SUPER", "ALT", "SHIFT", "CTRL"];

    /// The same hotkey, whatever its reading is called.
    pub fn does_as(&self, other: &Self) -> bool {
        (&self.id, &self.name, &self.keys, &self.actions)
            == (&other.id, &other.name, &other.keys, &other.actions)
    }

    pub fn loads_device_profile(&self) -> bool {
        self.actions
            .iter()
            .any(|deed| matches!(deed, Deed::DeviceProfile { .. }))
    }

    pub fn parts(&self) -> ([bool; 4], String) {
        let mut held = [false; 4];
        let mut key = String::new();
        for part in self.keys.split('+').map(str::trim) {
            let written = part.to_uppercase();
            let modifier = match written.as_str() {
                "SUPER" | "META" | "WIN" | "LOGO" => Some(0),
                "ALT" => Some(1),
                "SHIFT" => Some(2),
                "CTRL" | "CONTROL" | "STRG" => Some(3),
                _ => None,
            };
            match modifier {
                Some(modifier) => held[modifier] = true,
                None if !written.is_empty() => key = written,
                None => {}
            }
        }
        (held, key)
    }

    pub fn keys_of(held: [bool; 4], key: &str) -> String {
        let mut parts: Vec<&str> = Self::MODIFIERS
            .iter()
            .zip(held)
            .filter_map(|(name, held)| held.then_some(*name))
            .collect();
        if !key.is_empty() {
            parts.push(key);
        }
        parts.join("+")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Security {
    #[default]
    Automatic,
    Tls,
    StartTls,
    None,
}

impl Security {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::Tls, Self::StartTls, Self::None];
}

pub const MAIL_PORT: u16 = 465;
pub const MQTT_PORT: u16 = 1883;
pub const MQTT_TEST_TOPIC: &str = "coldplate/test";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccountKind {
    Mail,
    Mqtt,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MailAccount {
    pub name: String,
    pub server: String,
    pub port: u16,
    pub security: Security,
    pub user: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub password_forgotten: bool,
    pub from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sender_name: String,
}

impl MailAccount {
    pub fn address(&self) -> &str {
        split_address(&self.from).1
    }

    pub fn name_shown(&self) -> &str {
        match self.sender_name.trim() {
            "" => split_address(&self.from).0,
            name => name,
        }
    }
}

pub fn split_address(text: &str) -> (&str, &str) {
    let text = text.trim();
    match (text.rfind('<'), text.rfind('>')) {
        (Some(open), Some(close)) if open < close => (
            text[..open].trim().trim_matches('"').trim(),
            text[open + 1..close].trim(),
        ),
        _ => ("", text),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct MqttAccount {
    pub name: String,
    pub server: String,
    pub port: u16,
    pub tls: bool,
    pub user: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub password: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub password_forgotten: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct Accounts {
    pub mail: Vec<MailAccount>,
    pub mqtt: Vec<MqttAccount>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub web_password: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub home_assistant: BTreeMap<String, HomeAssistant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
pub struct HomeAssistant {
    pub access: crate::assistant::Access,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instance: String,
    pub on: bool,
    pub other_networks: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_made: Option<u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<String, String>,
}

fn renamed<T: Clone + PartialEq>(
    held: &[T],
    now: &[T],
    name: fn(&mut T) -> &mut String,
) -> Vec<(String, String)> {
    if held.len() != now.len() {
        return Vec::new();
    }
    let name_of = |account: &T| name(&mut account.clone()).clone();
    let known = |list: &[T], wanted: &str| list.iter().any(|account| name_of(account) == wanted);
    held.iter()
        .zip(now)
        .filter_map(|(old, new)| {
            let (before, after) = (name_of(old), name_of(new));
            let mut same = old.clone();
            name(&mut same).clone_from(&after);
            (same == *new && !known(now, &before) && !known(held, &after))
                .then_some((before, after))
        })
        .collect()
}

struct Login<'a> {
    server: &'a str,
    user: &'a str,
    password: &'a str,
    forgotten: bool,
}

impl Login<'_> {
    fn password_kept(&self, held: Option<&Login<'_>>) -> (String, bool) {
        let Some(held) = held.filter(|_| self.password.is_empty()) else {
            return (self.password.to_string(), false);
        };
        let same = |before: &str, now: &str| before.is_empty() || before == now;
        if same(held.server, self.server) && same(held.user, self.user) {
            (held.password.to_string(), held.forgotten)
        } else {
            (String::new(), held.forgotten || !held.password.is_empty())
        }
    }
}

impl MailAccount {
    fn login(&self) -> Login<'_> {
        Login {
            server: &self.server,
            user: &self.user,
            password: &self.password,
            forgotten: self.password_forgotten,
        }
    }
}

impl MqttAccount {
    fn login(&self) -> Login<'_> {
        Login {
            server: &self.server,
            user: &self.user,
            password: &self.password,
            forgotten: self.password_forgotten,
        }
    }
}

impl Accounts {
    pub fn renamed_since(&self, held: &Self) -> Vec<(AccountKind, String, String)> {
        let bare = |accounts: &Self| {
            let mut bare = accounts.without_passwords();
            for account in &mut bare.mail {
                account.password_forgotten = false;
            }
            for account in &mut bare.mqtt {
                account.password_forgotten = false;
            }
            bare
        };
        let (held, now) = (bare(held), bare(self));
        let mail = renamed(&held.mail, &now.mail, |account| &mut account.name);
        let mqtt = renamed(&held.mqtt, &now.mqtt, |account| &mut account.name);
        let of = |kind, names: Vec<(String, String)>| {
            names
                .into_iter()
                .map(move |(before, after)| (kind, before, after))
        };
        of(AccountKind::Mail, mail)
            .chain(of(AccountKind::Mqtt, mqtt))
            .collect()
    }

    pub fn unused_name(&self, kind: AccountKind, actions: &[OutputAction]) -> String {
        let (stem, names): (_, Vec<&String>) = match kind {
            AccountKind::Mail => ("mail", self.mail.iter().map(|a| &a.name).collect()),
            AccountKind::Mqtt => ("mqtt", self.mqtt.iter().map(|a| &a.name).collect()),
        };
        let used = |name: &String| {
            actions.iter().any(|action| match &action.action {
                Action::Email { account, .. } => kind == AccountKind::Mail && account == name,
                Action::Mqtt { account, .. } => kind == AccountKind::Mqtt && account == name,
                _ => false,
            })
        };
        let mut name = stem.to_string();
        let mut number = 1;
        while names.contains(&&name) || used(&name) {
            number += 1;
            name = format!("{stem}-{number}");
        }
        name
    }

    pub fn without_passwords(&self) -> Self {
        let mut shown = self.clone();
        for account in &mut shown.mail {
            account.password.clear();
        }
        for account in &mut shown.mqtt {
            account.password.clear();
        }
        shown.web_password.clear();
        shown.home_assistant.clear();
        shown
    }

    pub fn keeping_passwords_of(mut self, held: &Self) -> Self {
        let renamed = self.renamed_since(held);
        let held_as = |kind: AccountKind, name: &str| {
            renamed
                .iter()
                .find(|(of, _, after)| *of == kind && after == name)
                .map_or_else(|| name.to_string(), |(_, before, _)| before.clone())
        };
        for account in &mut self.mail {
            let name = held_as(AccountKind::Mail, &account.name);
            let known = held.mail.iter().find(|known| known.name == name);
            let kept = account
                .login()
                .password_kept(known.map(MailAccount::login).as_ref());
            (account.password, account.password_forgotten) = kept;
        }
        for account in &mut self.mqtt {
            let name = held_as(AccountKind::Mqtt, &account.name);
            let known = held.mqtt.iter().find(|known| known.name == name);
            let kept = account
                .login()
                .password_kept(known.map(MqttAccount::login).as_ref());
            (account.password, account.password_forgotten) = kept;
        }
        self.web_password.clone_from(&held.web_password);
        self.home_assistant.clone_from(&held.home_assistant);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_names_every_device_a_global_profile_waits_for() {
        let told = |octo, quadro| {
            GlobalProfileStatus {
                waiting_for_octo: octo,
                waiting_for_quadro: quadro,
                ..GlobalProfileStatus::default()
            }
            .notice(2)
        };
        for (octo, quadro) in [(true, false), (false, true), (true, true)] {
            let text = told(octo, quadro).unwrap();
            assert_eq!(
                (text.contains("OCTO"), text.contains("QUADRO")),
                (octo, quadro)
            );
        }
        assert_eq!(told(false, false), None);
        let older: GlobalProfileStatus =
            serde_json::from_str(r#"{"waiting-for-octo":true}"#).unwrap();
        assert!(older.waiting_for_octo && !older.waiting_for_quadro);
    }

    #[test]
    fn an_override_takes_its_values_by_their_unit() {
        let over = FanOverride {
            linked: true,
            input_source: "in".into(),
            output_source: "out".into(),
            scale_source: "scale".into(),
            ..FanOverride::default()
        };
        let now = |value: Option<f64>, unit: Unit| over.now(&|_| value, &|_| Some(unit));
        assert_eq!(now(Some(2.0), Unit::Number).2, 2.0);
        for (value, unit) in [(5.0, Unit::Kelvin), (9.0, Unit::Fahrenheit)] {
            let (input, ..) = now(Some(value), unit);
            assert!((input - 5.0).abs() < 1e-9, "{value} {unit:?} gave {input}");
        }
        assert_eq!(now(None, Unit::Percent), (0.0, 0.0, 1.0));
    }

    #[test]
    fn the_note_about_left_settings_goes_by_the_connected_octo() {
        let on = |serial: &str| Deed::DeviceProfile {
            profile: 1,
            serial: serial.into(),
        };
        let mut profiles = GlobalProfiles {
            rules: vec![AutoRule {
                profile: 2,
                ..AutoRule::default()
            }],
            ..GlobalProfiles::default()
        };
        assert!(!profiles.default_leaves_settings(None));
        profiles.profiles[0].actions = vec![on("12345-00001")];
        profiles.profiles[1].actions = vec![on("12345-00002")];
        assert!(!profiles.default_leaves_settings(Some("12345-00001")));
        assert!(profiles.default_leaves_settings(Some("12345-00002")));
        assert!(!profiles.default_leaves_settings(None));
        profiles.profiles[0].actions.clear();
        assert!(!profiles.default_leaves_settings(Some("12345-00001")));
        assert!(profiles.default_leaves_settings(None));
        profiles.when_none = WhenNone::Keep;
        assert!(!profiles.default_leaves_settings(Some("12345-00002")));
    }

    #[test]
    fn a_deleted_page_is_missing_and_never_another_page() {
        let pages = ["Page", "Loop", "Page (2)"].map(String::from);
        assert_eq!(AskedPage::of("Loop", &pages), AskedPage::At(1));
        assert_eq!(AskedPage::of("Page (2)", &pages), AskedPage::At(2));
        for gone in ["Fans", "loop", "Loop ", "Page (3)"] {
            assert_eq!(AskedPage::of(gone, &pages), AskedPage::Missing, "{gone}");
        }
        assert_eq!(AskedPage::of("Page", &[]), AskedPage::Missing);
        assert_eq!(AskedPage::of("", &pages), AskedPage::Close);
    }

    #[test]
    fn a_typed_time_becomes_seconds_or_is_refused() {
        for (text, seconds) in [
            ("90", 90),
            ("1h 30m", 5400),
            (" 1H30M ", 5400),
            ("1,5h", 5400),
            ("0.5 min", 30),
            ("1d 1h 1m 1s", 90_061),
        ] {
            assert_eq!(duration_of(text), Some(seconds), "{text:?}");
        }
        for seconds in [0, 59, 5400, 90_061] {
            assert_eq!(duration_of(&duration_text(seconds)), Some(seconds));
        }
        for text in [
            "",
            "soon",
            "h",
            "5x",
            "1h 30",
            "-5m",
            "1.2.3h",
            "99999999999999999999",
            "999999999999999d",
        ] {
            assert_eq!(duration_of(text), None, "{text:?}");
        }
    }
}
