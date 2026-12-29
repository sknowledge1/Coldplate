use coldplate_proto::aquaero::{
    AQUABUS_FAN_COUNT, Controller, Controls, Model, OUTPUT_COUNT, OutputMode, SOURCE_COUNT,
    STRUCTURE_VERSION, Settings, SettingsError, TARGET_MAX, TARGET_MIN, TemperatureSource,
    VIRTUAL_SENSOR_COUNT,
};
use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::AquaeroStatus;
use crate::i18n::{tr, trf};

mod aquabus;
mod feeds;
mod moves;
mod names;
mod software;
mod source;
mod start;

pub use aquabus::{BusFan, Followers, idle};
use aquabus::{Fans, no_slots};

pub use feeds::{Feeds, Sent};
pub use moves::{ControllerChange, ControllerEdit, control_id};
pub use names::{LONGEST_NAME, Names, control_key, source_slot};
pub use software::{SoftwareChange, SoftwareEdit};
pub use source::{SourceChange, SourceEdit};
pub use start::{StartChange, StartEdit, parse_start};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub status: AquaeroStatus,
    pub outputs: [Output; OUTPUT_COUNT],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controllers: Option<Box<Controllers>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<ModeChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_assignment: Option<AssignmentChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_shared_assignment: Option<SharedAssignmentChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_preset: Option<PresetChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_shared_preset: Option<SharedPresetChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_target: Option<TargetChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_shared_target: Option<SharedTargetChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperatures: Option<[Option<i16>; 8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_point: Option<PointChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_point_temperature: Option<PointChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_shared_point: Option<SharedPointChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_shared_point_temperature: Option<SharedPointChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<[Option<i16>; SOURCE_COUNT - VIRTUAL_SENSOR_COUNT]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_controller: Option<ControllerChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_software: Option<SoftwareChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_start: Option<StartChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_source: Option<SourceChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtual_sources: Option<[Option<i16>; VIRTUAL_SENSOR_COUNT]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ModeChange {
    pub output: u8,
    pub pwm: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ModeEdit {
    pub review: u32,
    pub change: ModeChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AssignmentChange {
    pub output: u8,
    pub from: u16,
    pub to: u16,
}

impl AssignmentChange {
    pub fn inverse(self) -> Self {
        Self {
            output: self.output,
            from: self.to,
            to: self.from,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AssignmentEdit {
    pub review: u32,
    pub change: AssignmentChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedAssignmentChange {
    pub output: u8,
    pub from: u16,
    pub to: u16,
    pub from_outputs: [bool; OUTPUT_COUNT],
    pub to_outputs: [bool; OUTPUT_COUNT],
}

impl SharedAssignmentChange {
    pub fn inverse(self) -> Self {
        let mut undo = Self {
            from: self.to,
            to: self.from,
            ..self
        };
        for i in 0..OUTPUT_COUNT {
            if i + 1 != usize::from(self.output) {
                std::mem::swap(&mut undo.from_outputs[i], &mut undo.to_outputs[i]);
            }
        }
        undo
    }

    pub fn outputs(self) -> [bool; OUTPUT_COUNT] {
        std::array::from_fn(|i| self.from_outputs[i] || self.to_outputs[i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedAssignmentEdit {
    pub review: u32,
    pub change: SharedAssignmentChange,
    pub fans_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct PresetChange {
    pub output: u8,
    pub preset: u16,
    pub hundredths: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct PresetEdit {
    pub review: u32,
    pub change: PresetChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedPresetChange {
    pub outputs: [bool; OUTPUT_COUNT],
    pub preset: u16,
    pub hundredths: u16,
    #[serde(default, skip_serializing_if = "no_slots")]
    pub aquabus: [bool; AQUABUS_FAN_COUNT],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedPresetEdit {
    pub review: u32,
    pub change: SharedPresetChange,
    pub fans_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slots_checked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct TargetChange {
    pub output: u8,
    pub pid: u16,
    pub hundredths: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct TargetEdit {
    pub review: u32,
    pub change: TargetChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedTargetChange {
    pub outputs: [bool; OUTPUT_COUNT],
    pub pid: u16,
    pub hundredths: i16,
    #[serde(default, skip_serializing_if = "no_slots")]
    pub aquabus: [bool; AQUABUS_FAN_COUNT],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedTargetEdit {
    pub review: u32,
    pub change: SharedTargetChange,
    pub fans_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slots_checked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct PointChange {
    pub output: u8,
    pub curve: u16,
    pub point: u16,
    pub hundredths: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct PointEdit {
    pub review: u32,
    pub change: PointChange,
    pub fan_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedPointChange {
    pub outputs: [bool; OUTPUT_COUNT],
    pub curve: u16,
    pub point: u16,
    pub hundredths: u16,
    #[serde(default, skip_serializing_if = "no_slots")]
    pub aquabus: [bool; AQUABUS_FAN_COUNT],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SharedPointEdit {
    pub review: u32,
    pub change: SharedPointChange,
    pub fans_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slots_checked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointField {
    Output,
    Temperature,
}

fn hundredths(input: &str) -> Option<u16> {
    let input = input.trim();
    let (whole, fraction) = match input.split_once(['.', ',']) {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (input, ""),
    };
    if whole.is_empty()
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    format!("{whole}{fraction:0<2}").parse().ok()
}

pub fn parse_preset(input: &str) -> Result<u16, String> {
    hundredths(input)
        .filter(|v| (1..=10_000).contains(v))
        .ok_or_else(|| tr("Enter a power from 0.01 to 100 % with at most two decimal places."))
}

fn temperature_hundredths(input: &str, fahrenheit: bool, min: i16, max: i16) -> Option<i16> {
    let value = i32::from(hundredths(input)?);
    let celsius = if fahrenheit {
        let scaled = (value - 3200) * 5;
        if !(i32::from(min) * 9..=i32::from(max) * 9).contains(&scaled) {
            return None;
        }
        (scaled + 4) / 9
    } else {
        value
    };
    i16::try_from(celsius)
        .ok()
        .filter(|c| (min..=max).contains(c))
}

pub fn parse_point_temperature(input: &str, fahrenheit: bool) -> Result<u16, String> {
    temperature_hundredths(input, fahrenheit, 2000, 10000)
        .map(|v| v as u16)
        .ok_or_else(|| {
            if fahrenheit {
                tr("Enter a point temperature from 68 to 212 °F with at most two decimal places.")
            } else {
                tr("Enter a point temperature from 20 to 100 °C with at most two decimal places.")
            }
        })
}

pub fn parse_target(input: &str, fahrenheit: bool) -> Result<i16, String> {
    let invalid = || {
        if fahrenheit {
            tr("Enter a target from 33.8 to 176 °F with at most two decimal places.")
        } else {
            tr("Enter a target from 1 to 80 °C with at most two decimal places.")
        }
    };
    temperature_hundredths(input, fahrenheit, TARGET_MIN, TARGET_MAX).ok_or_else(invalid)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controllers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquabus: Option<[Control; 8]>,
    pub curves: [Curve; 4],
    pub targets: [Target; 8],
    pub two_point: [u16; 16],
    pub presets: [u16; 32],
    pub software: [Software; 8],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software_users: Option<[SoftwareUsers; 8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aquabus_fans: Option<[BusFan; AQUABUS_FAN_COUNT]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Curve {
    pub source: u16,
    pub start: Option<i16>,
    pub points: [Point; 16],
}

impl Curve {
    fn profile(&self) -> coldplate_proto::aquaero::Curve {
        coldplate_proto::aquaero::Curve {
            source: self.source,
            start: self.start,
            points: self.points.map(|p| coldplate_proto::aquaero::Point {
                temperature: p.temperature,
                power: p.power,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub temperature: Option<i16>,
    pub power: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub source: u16,
    pub target: Option<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Software {
    pub state: u8,
    pub fallback: Option<i16>,
    pub timeout: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoftwareUsers {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub virtual_sensors: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controllers: Vec<Control>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unclear: bool,
}

impl From<Controls> for Controllers {
    fn from(controls: Controls) -> Self {
        Self {
            aquabus: Some(controls.aquabus.map(Control::from)),
            curves: controls.curves.map(|curve| Curve {
                source: curve.source,
                start: curve.start,
                points: curve.points.map(|point| Point {
                    temperature: point.temperature,
                    power: point.power,
                }),
            }),
            targets: controls.targets.map(|pid| Target {
                source: pid.source,
                target: pid.target,
            }),
            two_point: controls.two_point,
            presets: controls.presets,
            software: controls.software.map(|sensor| Software {
                state: sensor.state,
                fallback: sensor.fallback,
                timeout: sensor.timeout,
            }),
            software_users: Some(controls.software_users().map(|users| SoftwareUsers {
                virtual_sensors: users.virtual_sensors.iter().map(|&n| n as u8).collect(),
                controllers: users.controllers.into_iter().map(Control::from).collect(),
                slots: users.slots.iter().map(|&n| n as u8).collect(),
                unclear: users.unclear,
            })),
            aquabus_fans: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub mode: Mode,
    pub flags: u8,
    pub min_rpm: u16,
    pub max_rpm: u16,
    pub boost_power: u16,
    pub boost_seconds: u16,
    pub fuse_ma: u16,
    pub min_power: u16,
    pub max_power: u16,
    pub control: Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Power,
    Speed,
    Pwm,
    Unknown(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Control {
    Pid {
        number: u16,
        source: u16,
        target: Option<i16>,
    },
    TwoPoint {
        number: u16,
        source: u16,
    },
    Curve {
        number: u16,
        source: u16,
        start: Option<i16>,
    },
    Preset {
        number: u16,
        hundredths: u16,
    },
    None,
    Unknown(u16),
}

impl From<Controller> for Control {
    fn from(controller: Controller) -> Self {
        match controller {
            Controller::Pid {
                number,
                source,
                target,
            } => Control::Pid {
                number,
                source,
                target,
            },
            Controller::Curve {
                number,
                source,
                start,
            } => Control::Curve {
                number,
                source,
                start,
            },
            Controller::TwoPoint { number, source } => Control::TwoPoint { number, source },
            Controller::Preset { number, hundredths } => Control::Preset { number, hundredths },
            Controller::None => Control::None,
            Controller::Unknown(id) => Control::Unknown(id),
        }
    }
}

pub fn check_status(status: AquaeroStatus) -> Result<(), String> {
    if status.structure != STRUCTURE_VERSION
        || status.firmware < FIRST_RUNNING
        || Model::from_hardware(status.hardware).is_none()
    {
        return Err(tr(
            "Coldplate cannot read output settings from this aquaero version.",
        ));
    }
    Ok(())
}

impl Snapshot {
    pub fn read(status: AquaeroStatus, settings: &Settings) -> Result<Self, String> {
        check_status(status)?;
        let Some(controls) = settings.controls() else {
            return Err(tr(
                "Coldplate does not recognise this aquaero settings layout.",
            ));
        };
        let outputs = std::array::from_fn(|index| {
            let row = controls.outputs[index];
            let mode = match (settings.mode(index), settings.regulates_speed(index)) {
                (Ok(OutputMode::Pwm), _) => Mode::Pwm,
                (_, Ok(true)) => Mode::Speed,
                (Ok(OutputMode::Dc), _) => Mode::Power,
                _ => Mode::Unknown(settings.mode_byte(index).unwrap_or_default()),
            };
            Output {
                mode,
                flags: settings.flags(index).unwrap_or_default(),
                min_power: row.min_power,
                max_power: row.max_power,
                min_rpm: row.min_rpm,
                max_rpm: row.max_rpm,
                boost_power: row.boost_power,
                boost_seconds: row.boost_seconds,
                fuse_ma: row.fuse_ma,
                control: row.controller.into(),
            }
        });
        let mut controllers = Controllers::from(controls);
        controllers.aquabus_fans = Some(settings.aquabus_fans().map(BusFan::from));
        Ok(Self {
            status,
            outputs,
            controllers: Some(Box::new(controllers)),
            writable: false,
            previous: None,
            previous_assignment: None,
            previous_shared_assignment: None,
            previous_preset: None,
            previous_shared_preset: None,
            revision: None,
            previous_target: None,
            previous_shared_target: None,
            previous_point: None,
            previous_point_temperature: None,
            previous_shared_point: None,
            previous_shared_point_temperature: None,
            temperatures: None,
            sources: None,
            previous_controller: None,
            previous_software: None,
            previous_start: None,
            previous_source: None,
            virtual_sources: None,
        })
    }

    pub fn set_sources(&mut self, sources: [Option<i16>; SOURCE_COUNT]) {
        self.temperatures = Some(std::array::from_fn(|i| sources[i]));
        let (listed, on_virtual) = sources.split_at(SOURCE_COUNT - VIRTUAL_SENSOR_COUNT);
        self.sources = listed.try_into().ok();
        self.virtual_sources = on_virtual.try_into().ok();
    }

    pub fn source_reading(&self, source: u16) -> Option<i16> {
        let index = usize::from(source);
        match &self.sources {
            Some(sources) => sources
                .iter()
                .chain(self.virtual_sources.iter().flatten())
                .nth(index)
                .copied()
                .flatten(),
            None => self.temperatures.as_ref()?.get(index).copied().flatten(),
        }
        .filter(|&v| v != i16::MAX)
    }

    pub fn source_note(&self, source: u16, degrees: impl Fn(i16) -> String) -> Option<String> {
        let number = match TemperatureSource::from_raw(source)? {
            TemperatureSource::Software(number) => number,
            TemperatureSource::Virtual(number) => {
                // i18n: {0} is the number of a virtual sensor of an aquaero
                return Some(trf(
                    "The aquaero calculates virtual sensor {0} itself. It is not known what the fans do when this sensor has no value.",
                    &[&number],
                ));
            }
            _ => return None,
        };
        let fallback = self
            .controllers
            .as_ref()?
            .software
            .get(usize::from(number - 1))?
            .fallback?;
        Some(if self.source_reading(source) == Some(fallback) {
            // i18n: {0} is a software sensor's number, {1} a temperature such as 50.00 °C
            trf(
                "Software sensor {0} reads the same as its stored fallback of {1}, so the controller may be acting on that fixed value.",
                &[&number, &degrees(fallback)],
            )
        } else {
            // i18n: {0} is a software sensor's number, {1} a temperature such as 50.00 °C
            trf(
                "The reading of software sensor {0} differs from its stored fallback of {1}.",
                &[&number, &degrees(fallback)],
            )
        })
    }

    fn local_fans(&self, expected: Control, shared: bool) -> Result<[bool; OUTPUT_COUNT], String> {
        Ok(self.group(expected, Fans::of(shared))?.0)
    }

    fn group(&self, expected: Control, fans: Fans) -> Result<Followers, String> {
        let fans = match fans {
            Fans::Auto => self.auto(expected),
            fans => fans,
        };
        if fans == Fans::Bus {
            return self.bus_group(expected);
        }
        if self.aquabus_followers(expected).contains(&true) {
            return Err(if matches!(expected, Control::Preset { .. }) {
                tr("Aquabus fan slots follow this preset too, so no fan can move to or from it.")
            } else {
                tr("Aquabus fan slots follow this controller too. Change it under Controllers.")
            });
        }
        if fans == Fans::Idle && matches!(expected, Control::Curve { .. }) {
            let none = self.assigned_fans(expected, SettingsError::SharedCurveAssignment, 0..=0)?;
            return Ok((none, [false; AQUABUS_FAN_COUNT]));
        }
        let shared = fans != Fans::One;
        let conflict = match (expected, shared) {
            (Control::Pid { .. }, true) => SettingsError::SharedTargetAssignment,
            (Control::Pid { .. }, false) => SettingsError::TargetAssignment,
            (Control::Curve { .. }, true) => SettingsError::SharedCurveAssignment,
            (Control::Curve { .. }, false) => SettingsError::CurveAssignment,
            (_, true) => SettingsError::SharedPresetAssignment,
            (_, false) => SettingsError::PresetAssignment,
        };
        let count = if shared { 2..=OUTPUT_COUNT } else { 1..=1 };
        Ok((
            self.assigned_fans(expected, conflict, count)?,
            [false; AQUABUS_FAN_COUNT],
        ))
    }

    fn assigned_fans(
        &self,
        expected: Control,
        conflict: SettingsError,
        allowed: std::ops::RangeInclusive<usize>,
    ) -> Result<[bool; OUTPUT_COUNT], String> {
        Ok(self.followers_of(expected, conflict, allowed, false)?.0)
    }

    fn followers_of(
        &self,
        expected: Control,
        conflict: SettingsError,
        allowed: std::ops::RangeInclusive<usize>,
        on_bus: bool,
    ) -> Result<Followers, String> {
        check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let bus = self
            .controllers
            .as_ref()
            .and_then(|bank| bank.aquabus)
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let mut selected = [false; OUTPUT_COUNT];
        let mut slots = [false; AQUABUS_FAN_COUNT];
        for (index, control) in self
            .outputs
            .iter()
            .map(|o| o.control)
            .chain(bus)
            .enumerate()
        {
            match (expected, control) {
                (_, Control::Unknown(_)) => {
                    return Err(SettingsError::UnknownAssignment.to_string());
                }
                (Control::Curve { number: a, .. }, Control::Curve { number: b, .. })
                | (Control::Pid { number: a, .. }, Control::Pid { number: b, .. })
                | (Control::Preset { number: a, .. }, Control::Preset { number: b, .. })
                    if a == b => {}
                _ => continue,
            }
            if control != expected || (index >= OUTPUT_COUNT && !on_bus) {
                return Err(conflict.to_string());
            }
            match index.checked_sub(OUTPUT_COUNT) {
                Some(slot) => slots[slot] = true,
                None => selected[index] = true,
            }
        }
        let count = selected.iter().filter(|&&used| used).count();
        if on_bus {
            self.check_slots(slots, conflict)?;
        } else if !allowed.contains(&count) {
            return Err(if count == 0 {
                tr("No fan assigned")
            } else {
                conflict.to_string()
            });
        }
        if self.outputs.iter().enumerate().any(|(i, o)| match o.mode {
            Mode::Speed => selected[i],
            Mode::Pwm => Model::from_hardware(self.status.hardware).is_none_or(|m| !m.can_pwm(i)),
            Mode::Unknown(_) => true,
            _ => false,
        }) {
            return Err(SettingsError::PresetMode.to_string());
        }
        for (fan, used) in self.outputs.iter().zip(selected) {
            if used && (fan.min_power >= fan.max_power || fan.max_power > 10_000) {
                return Err(SettingsError::PresetLimits.to_string());
            }
        }
        if let Control::Preset { hundredths, .. } = expected
            && !(1..=10_000).contains(&hundredths)
        {
            return Err(SettingsError::PresetValue.to_string());
        }
        Ok((selected, slots))
    }

    fn single_fan(&self, expected: Control) -> Result<u8, String> {
        Self::fan_number(self.local_fans(expected, false)?)
    }

    fn fan_number(outputs: [bool; OUTPUT_COUNT]) -> Result<u8, String> {
        outputs
            .iter()
            .position(|&used| used)
            .map(|i| (i + 1) as u8)
            .ok_or_else(|| tr("No fan assigned"))
    }

    fn preset_control(&self, preset: u16) -> Result<Control, String> {
        let bank = self
            .controllers
            .as_ref()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let Some(&value) = usize::from(preset)
            .checked_sub(1)
            .and_then(|i| bank.presets.get(i))
        else {
            return Err(tr("Choose an aquaero preset from 1 to 32."));
        };
        Ok(Control::Preset {
            number: preset,
            hundredths: value,
        })
    }

    pub fn preset_output(&self, preset: u16) -> Result<u8, String> {
        self.single_fan(self.preset_control(preset)?)
    }

    pub fn shared_preset_outputs(&self, preset: u16) -> Result<[bool; OUTPUT_COUNT], String> {
        self.local_fans(self.preset_control(preset)?, true)
    }

    pub fn target_output(&self, pid: u16) -> Result<u8, String> {
        Self::fan_number(self.target_fans(pid, Fans::One)?.0)
    }

    pub fn shared_target_outputs(&self, pid: u16) -> Result<[bool; OUTPUT_COUNT], String> {
        Ok(self.target_fans(pid, Fans::Shared)?.0)
    }

    fn target_fans(&self, pid: u16, fans: Fans) -> Result<Followers, String> {
        let bank = self
            .controllers
            .as_ref()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let Some(&Target { source, target }) = usize::from(pid)
            .checked_sub(1)
            .and_then(|i| bank.targets.get(i))
        else {
            return Err(tr("Choose an aquaero PID controller from 1 to 8."));
        };
        let outputs = self.group(
            Control::Pid {
                number: pid,
                source,
                target,
            },
            fans,
        )?;
        if !target.is_some_and(|v| (TARGET_MIN..=TARGET_MAX).contains(&v)) {
            return Err(SettingsError::TargetValue.to_string());
        }
        if !TemperatureSource::confirmed(source) {
            return Err(SettingsError::TargetSource.to_string());
        }
        self.check_input(source)?;
        Ok(outputs)
    }

    pub fn matches_shared_target(&self, change: SharedTargetChange, source: u16) -> bool {
        let target = Some(change.hundredths);
        let pid = change.pid;
        self.controllers.as_ref().is_some_and(|bank| {
            usize::from(pid)
                .checked_sub(1)
                .and_then(|i| bank.targets.get(i))
                == Some(&Target { source, target })
        }) && self.group(
            Control::Pid {
                number: pid,
                source,
                target,
            },
            Fans::of_change(change.outputs, change.aquabus),
        ) == Ok((change.outputs, change.aquabus))
    }

    pub fn check_input(&self, source: u16) -> Result<(), String> {
        let known = match TemperatureSource::from_raw(source) {
            Some(TemperatureSource::Input(_)) => true,
            Some(TemperatureSource::Virtual(_)) => {
                self.sources.is_some() && self.virtual_sources.is_some()
            }
            _ => self.sources.is_some(),
        };
        if !known {
            return Err(tr(
                "Update the Coldplate service to change a controller that reads an expansion input, a software sensor or a virtual sensor.",
            ));
        }
        if self.source_reading(source).is_none() {
            return Err(SettingsError::TargetMissing.to_string());
        }
        Ok(())
    }

    fn fan_curve(
        &self,
        number: u16,
        fans: Fans,
    ) -> Result<(Followers, coldplate_proto::aquaero::Curve), String> {
        let bank = self
            .controllers
            .as_ref()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let curve = usize::from(number)
            .checked_sub(1)
            .and_then(|i| bank.curves.get(i))
            .ok_or_else(|| tr("Choose an aquaero curve from 1 to 4."))?;
        let expected = Control::Curve {
            number,
            source: curve.source,
            start: curve.start,
        };
        let group = self.group(expected, fans)?;
        let profile = curve.profile();
        if !idle(group) {
            profile.check_source().map_err(|e| e.to_string())?;
        }
        Ok((group, profile))
    }

    fn check_curve_input(&self, group: Followers, source: u16) -> Result<(), String> {
        if idle(group) {
            return Ok(());
        }
        self.check_input(source)
    }

    fn curve_fans(&self, curve: u16, fans: Fans) -> Result<Followers, String> {
        let (group, profile) = self.fan_curve(curve, fans)?;
        profile.check_shape().map_err(|e| e.to_string())?;
        self.check_curve_input(group, profile.source)?;
        Ok(group)
    }

    pub fn curve_output(&self, curve: u16) -> Result<u8, String> {
        Self::fan_number(self.curve_fans(curve, Fans::One)?.0)
    }

    pub fn shared_curve_outputs(&self, curve: u16) -> Result<[bool; OUTPUT_COUNT], String> {
        Ok(self.curve_fans(curve, Fans::Shared)?.0)
    }

    pub fn previous_for(&self, field: PointField) -> Option<PointChange> {
        match field {
            PointField::Output => self.previous_point,
            PointField::Temperature => self.previous_point_temperature,
        }
    }

    pub fn set_previous_point(&mut self, undo: Option<(PointField, PointChange)>) {
        (self.previous_point, self.previous_point_temperature) = match undo {
            Some((PointField::Output, change)) => (Some(change), None),
            Some((PointField::Temperature, change)) => (None, Some(change)),
            None => (None, None),
        };
    }

    pub fn shared_previous_for(&self, field: PointField) -> Option<SharedPointChange> {
        match field {
            PointField::Output => self.previous_shared_point,
            PointField::Temperature => self.previous_shared_point_temperature,
        }
    }

    pub fn set_previous_shared_point(&mut self, undo: Option<(PointField, SharedPointChange)>) {
        (
            self.previous_shared_point,
            self.previous_shared_point_temperature,
        ) = match undo {
            Some((PointField::Output, change)) => (Some(change), None),
            Some((PointField::Temperature, change)) => (None, Some(change)),
            None => (None, None),
        };
    }

    pub fn point_power_range(
        &self,
        curve: u16,
        point: u16,
        shared: bool,
    ) -> Result<(u16, u16), String> {
        let (group, profile) = self.fan_curve(curve, Fans::auto_if(shared))?;
        self.check_curve_input(group, profile.source)?;
        profile.point_power_range(point).map_err(|e| e.to_string())
    }

    pub fn point_temperature_range(&self, curve: u16, point: u16) -> Result<(u16, u16), String> {
        self.temperature_range(curve, point, false)
    }

    pub fn shared_point_temperature_range(
        &self,
        curve: u16,
        point: u16,
    ) -> Result<(u16, u16), String> {
        self.temperature_range(curve, point, true)
    }

    fn temperature_range(
        &self,
        curve: u16,
        point: u16,
        shared: bool,
    ) -> Result<(u16, u16), String> {
        let (group, profile) = self.fan_curve(curve, Fans::auto_if(shared))?;
        self.check_curve_input(group, profile.source)?;
        profile
            .point_temperature_range(point)
            .map_err(|e| e.to_string())
    }

    fn check_coordinate(&self, field: PointField, change: PointChange) -> Result<(), String> {
        let (group, profile) = self.fan_curve(change.curve, Fans::One)?;
        if change.output != Self::fan_number(group.0)? {
            return Err(SettingsError::CurveAssignment.to_string());
        }
        self.check_curve_value(group, &profile, field, change.point, change.hundredths)
    }

    pub fn check_shared_point_change(
        &self,
        field: PointField,
        change: SharedPointChange,
    ) -> Result<(), String> {
        let fans = Fans::of_change(change.outputs, change.aquabus);
        let (group, profile) = self.fan_curve(change.curve, fans)?;
        if group != (change.outputs, change.aquabus) {
            return Err(SettingsError::SharedCurveAssignment.to_string());
        }
        self.check_curve_value(group, &profile, field, change.point, change.hundredths)
    }

    fn check_curve_value(
        &self,
        group: Followers,
        profile: &coldplate_proto::aquaero::Curve,
        field: PointField,
        point: u16,
        hundredths: u16,
    ) -> Result<(), String> {
        match field {
            PointField::Output => profile.check_fan_point(point, hundredths),
            PointField::Temperature => profile.check_fan_point_temperature(point, hundredths),
        }
        .map_err(|e| e.to_string())?;
        self.check_curve_input(group, profile.source)
    }

    pub fn check_shared_point(
        &self,
        field: PointField,
        edit: SharedPointEdit,
    ) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use this curve and that the change is safe for every fan.",
            ));
        }
        aquabus::confirmed(edit.change.aquabus, edit.slots_checked)?;
        self.check_shared_point_change(field, edit.change)
    }

    pub fn matches_shared_point(
        &self,
        field: PointField,
        change: SharedPointChange,
        source: u16,
        start: Option<i16>,
    ) -> bool {
        let fans = Fans::of_change(change.outputs, change.aquabus);
        let Ok((group, profile)) = self.fan_curve(change.curve, fans) else {
            return false;
        };
        let Some(point) = usize::from(change.point)
            .checked_sub(1)
            .and_then(|i| profile.points.get(i))
        else {
            return false;
        };
        group == (change.outputs, change.aquabus)
            && profile.source == source
            && profile.start == start
            && match field {
                PointField::Output => point.power == change.hundredths,
                PointField::Temperature => {
                    point.temperature.and_then(|t| u16::try_from(t).ok()) == Some(change.hundredths)
                }
            }
    }

    pub fn check_point_change(&self, change: PointChange) -> Result<(), String> {
        self.check_coordinate(PointField::Output, change)
    }

    pub fn check_point_temperature_change(&self, change: PointChange) -> Result<(), String> {
        self.check_coordinate(PointField::Temperature, change)
    }

    pub fn check_point_temperature(&self, edit: PointEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that this curve controls only this fan and the new point temperature is safe for it.",
            ));
        }
        self.check_point_temperature_change(edit.change)
    }

    pub fn check_point(&self, edit: PointEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that this curve controls only this fan and the new output is safe for it.",
            ));
        }
        self.check_point_change(edit.change)
    }

    pub fn apply_point_temperature(&mut self, edit: PointEdit) -> Result<PointChange, String> {
        self.check_point_temperature(edit)?;
        self.move_point(PointField::Temperature, edit.change)
    }

    pub fn apply_point(&mut self, edit: PointEdit) -> Result<PointChange, String> {
        self.check_point(edit)?;
        self.move_point(PointField::Output, edit.change)
    }

    fn move_point(
        &mut self,
        field: PointField,
        change: PointChange,
    ) -> Result<PointChange, String> {
        Ok(PointChange {
            hundredths: self.replace_coordinate(
                field,
                change.curve,
                change.point,
                change.hundredths,
            )?,
            ..change
        })
    }

    pub fn apply_shared_point(
        &mut self,
        field: PointField,
        edit: SharedPointEdit,
    ) -> Result<SharedPointChange, String> {
        self.check_shared_point(field, edit)?;
        let change = edit.change;
        Ok(SharedPointChange {
            hundredths: self.replace_coordinate(
                field,
                change.curve,
                change.point,
                change.hundredths,
            )?,
            ..change
        })
    }

    fn replace_coordinate(
        &mut self,
        field: PointField,
        curve: u16,
        number: u16,
        hundredths: u16,
    ) -> Result<u16, String> {
        let bank = self
            .controllers
            .as_mut()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let point = &mut bank.curves[usize::from(curve - 1)].points[usize::from(number - 1)];
        match field {
            PointField::Output => Ok(std::mem::replace(&mut point.power, hundredths)),
            PointField::Temperature => {
                let old = point
                    .temperature
                    .ok_or_else(|| SettingsError::CurveTemperatures.to_string())?;
                point.temperature = Some(hundredths as i16);
                Ok(old as u16)
            }
        }
    }

    pub fn check_target(&self, edit: TargetEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that this PID controller drives only this fan and the target is safe for it.",
            ));
        }
        self.check_target_change(edit.change)
    }

    pub fn check_target_change(&self, change: TargetChange) -> Result<(), String> {
        let output = self.target_output(change.pid)?;
        if change.output != output {
            return Err(SettingsError::TargetAssignment.to_string());
        }
        self.check_target_value(change.pid, change.hundredths)
    }

    pub fn check_shared_target(&self, edit: SharedTargetEdit) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use this PID controller and the target is safe for all of them.",
            ));
        }
        aquabus::confirmed(edit.change.aquabus, edit.slots_checked)?;
        self.check_shared_target_change(edit.change)
    }

    pub fn check_shared_target_change(&self, change: SharedTargetChange) -> Result<(), String> {
        let fans = Fans::of_change(change.outputs, change.aquabus);
        if self.target_fans(change.pid, fans)? != (change.outputs, change.aquabus) {
            return Err(SettingsError::SharedTargetAssignment.to_string());
        }
        self.check_target_value(change.pid, change.hundredths)
    }

    fn check_target_value(&self, pid: u16, hundredths: i16) -> Result<(), String> {
        if !(TARGET_MIN..=TARGET_MAX).contains(&hundredths) {
            return Err(SettingsError::TargetValue.to_string());
        }
        let bank = self
            .controllers
            .as_ref()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        if bank.targets[usize::from(pid - 1)].target == Some(hundredths) {
            return Err(SettingsError::TargetUnchanged.to_string());
        }
        Ok(())
    }

    pub fn apply_target(&mut self, edit: TargetEdit) -> Result<TargetChange, String> {
        self.check_target(edit)?;
        let change = edit.change;
        let outputs = std::array::from_fn(|i| i + 1 == usize::from(change.output));
        Ok(TargetChange {
            hundredths: self.replace_target(
                change.pid,
                change.hundredths,
                (outputs, [false; AQUABUS_FAN_COUNT]),
            )?,
            ..change
        })
    }

    pub fn apply_shared_target(
        &mut self,
        edit: SharedTargetEdit,
    ) -> Result<SharedTargetChange, String> {
        self.check_shared_target(edit)?;
        let change = edit.change;
        let group = (change.outputs, change.aquabus);
        Ok(SharedTargetChange {
            hundredths: self.replace_target(change.pid, change.hundredths, group)?,
            ..change
        })
    }

    fn replace_target(
        &mut self,
        number: u16,
        hundredths: i16,
        (outputs, slots): Followers,
    ) -> Result<i16, String> {
        let bank = self
            .controllers
            .as_mut()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let pid = &mut bank.targets[usize::from(number - 1)];
        let old = pid
            .target
            .ok_or_else(|| SettingsError::TargetValue.to_string())?;
        pid.target = Some(hundredths);
        let control = Control::Pid {
            number,
            source: pid.source,
            target: pid.target,
        };
        self.follow((outputs, slots), control);
        Ok(old)
    }

    fn fan_preset_number(&self, output: u8) -> Result<u16, String> {
        let fan = usize::from(output)
            .checked_sub(1)
            .and_then(|index| self.outputs.get(index))
            .ok_or_else(|| tr("Choose an aquaero output from 1 to 4."))?;
        let Control::Preset { number, .. } = fan.control else {
            return Err(tr("Choose a local fan that already uses a preset."));
        };
        Ok(number)
    }

    pub fn assignment_source(&self, output: u8) -> Result<u16, String> {
        let number = self.fan_preset_number(output)?;
        if self.preset_output(number)? != output {
            return Err(SettingsError::PresetAssignment.to_string());
        }
        Ok(number)
    }

    pub fn check_assignment_change(&self, change: AssignmentChange) -> Result<(), String> {
        if self.assignment_source(change.output)? != change.from {
            return Err(SettingsError::PresetAssignment.to_string());
        }
        self.assigned_fans(
            self.preset_control(change.to)?,
            SettingsError::PresetDestination,
            0..=0,
        )?;
        Ok(())
    }

    pub fn check_assignment(&self, edit: AssignmentEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that only this fan uses either preset and the new power is safe for it.",
            ));
        }
        self.check_assignment_change(edit.change)
    }

    pub fn apply_assignment(&mut self, edit: AssignmentEdit) -> Result<AssignmentChange, String> {
        self.check_assignment(edit)?;
        let change = edit.change;
        self.outputs[usize::from(change.output - 1)].control = self.preset_control(change.to)?;
        Ok(change.inverse())
    }

    pub fn shared_assignment(&self, output: u8, to: u16) -> Result<SharedAssignmentChange, String> {
        let from = self.fan_preset_number(output)?;
        if from == to {
            return Err(tr("Choose a different aquaero preset."));
        }
        let conflict = SettingsError::SharedAssignment;
        let change = SharedAssignmentChange {
            output,
            from,
            to,
            from_outputs: self.assigned_fans(
                self.preset_control(from)?,
                conflict,
                1..=OUTPUT_COUNT,
            )?,
            to_outputs: self.assigned_fans(self.preset_control(to)?, conflict, 0..=OUTPUT_COUNT)?,
        };
        if change.outputs().into_iter().filter(|&used| used).count() < 2 {
            return Err(conflict.to_string());
        }
        Ok(change)
    }

    pub fn check_shared_assignment_change(
        &self,
        change: SharedAssignmentChange,
    ) -> Result<(), String> {
        if self.shared_assignment(change.output, change.to)? != change {
            return Err(SettingsError::SharedAssignment.to_string());
        }
        Ok(())
    }

    pub fn check_shared_assignment(&self, edit: SharedAssignmentEdit) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use these presets and both power settings are safe for the move and its undo.",
            ));
        }
        self.check_shared_assignment_change(edit.change)
    }

    pub fn apply_shared_assignment(
        &mut self,
        edit: SharedAssignmentEdit,
    ) -> Result<SharedAssignmentChange, String> {
        self.check_shared_assignment(edit)?;
        let change = edit.change;
        self.outputs[usize::from(change.output - 1)].control = self.preset_control(change.to)?;
        Ok(change.inverse())
    }

    pub fn check_preset(&self, edit: PresetEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr(
                "Confirm that this preset controls only this fan and the power is safe for it.",
            ));
        }
        self.check_preset_change(edit.change)
    }

    pub fn check_preset_change(&self, change: PresetChange) -> Result<(), String> {
        let output = self.preset_output(change.preset)?;
        if change.output != output {
            return Err(SettingsError::PresetAssignment.to_string());
        }
        if !(1..=10_000).contains(&change.hundredths) {
            return Err(SettingsError::PresetValue.to_string());
        }
        if matches!(self.outputs[usize::from(output - 1)].control,
            Control::Preset { hundredths, .. } if hundredths == change.hundredths)
        {
            return Err(SettingsError::PresetUnchanged.to_string());
        }
        Ok(())
    }

    pub fn check_shared_preset(&self, edit: SharedPresetEdit) -> Result<(), String> {
        if !edit.fans_only {
            return Err(tr(
                "Confirm that only the listed fans use this preset and the power is safe for all of them.",
            ));
        }
        aquabus::confirmed(edit.change.aquabus, edit.slots_checked)?;
        self.check_shared_preset_change(edit.change)
    }

    pub fn check_shared_preset_change(&self, change: SharedPresetChange) -> Result<(), String> {
        let expected = self.preset_control(change.preset)?;
        let fans = Fans::of_change(change.outputs, change.aquabus);
        if self.group(expected, fans)? != (change.outputs, change.aquabus) {
            return Err(SettingsError::SharedPresetAssignment.to_string());
        }
        if !(1..=10_000).contains(&change.hundredths) {
            return Err(SettingsError::PresetValue.to_string());
        }
        if matches!(expected, Control::Preset { hundredths, .. } if hundredths == change.hundredths)
        {
            return Err(SettingsError::PresetUnchanged.to_string());
        }
        Ok(())
    }

    pub fn apply_shared_preset(
        &mut self,
        change: SharedPresetChange,
    ) -> Result<SharedPresetChange, String> {
        self.check_shared_preset_change(change)?;
        let bank = self
            .controllers
            .as_mut()
            .ok_or_else(|| SettingsError::UnknownAssignment.to_string())?;
        let value = &mut bank.presets[usize::from(change.preset - 1)];
        let old = std::mem::replace(value, change.hundredths);
        let control = Control::Preset {
            number: change.preset,
            hundredths: change.hundredths,
        };
        self.follow((change.outputs, change.aquabus), control);
        Ok(SharedPresetChange {
            hundredths: old,
            ..change
        })
    }

    pub fn check_mode(&self, edit: ModeEdit) -> Result<(), String> {
        if !edit.fan_only {
            return Err(tr("Confirm that this aquaero output drives only a fan."));
        }
        if self.other_mode(edit.change.output)? != edit.change {
            return Err(tr("This aquaero output already uses that mode."));
        }
        Ok(())
    }

    pub fn other_mode(&self, output: u8) -> Result<ModeChange, String> {
        check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let Some(index) = usize::from(output)
            .checked_sub(1)
            .filter(|&i| i < OUTPUT_COUNT)
        else {
            return Err(tr("Choose an aquaero output from 1 to 4."));
        };
        if self
            .outputs
            .iter()
            .any(|o| matches!(o.mode, Mode::Unknown(_)))
        {
            return Err(tr(
                "Coldplate does not recognise all four aquaero output modes.",
            ));
        }
        if Model::from_hardware(self.status.hardware).is_none_or(|model| !model.can_pwm(index)) {
            return Err(tr("Only output 4 on an aquaero 5 supports PWM."));
        }
        let mode = self.outputs[index].mode;
        if mode == Mode::Speed {
            return Err(tr(
                "Coldplate cannot change an aquaero output in speed mode.",
            ));
        }
        Ok(ModeChange {
            output,
            pwm: mode == Mode::Power,
        })
    }
}

pub fn source_name(raw: u16) -> String {
    match TemperatureSource::from_raw(raw) {
        Some(TemperatureSource::Input(n)) => trf("Temperature input {0}", &[&n]),
        Some(TemperatureSource::Expansion(n)) => trf("Expansion sensor {0}", &[&n]),
        Some(TemperatureSource::Software(n)) => trf("Software sensor {0}", &[&n]),
        Some(TemperatureSource::Virtual(n)) => trf("Virtual sensor {0}", &[&n]),
        None if raw == 0xffff => tr("No source (0xffff)"),
        None => trf("Unknown source ({0})", &[&format!("{raw:#06x}")]),
    }
}

pub fn software_state_name(state: u8) -> String {
    match state {
        1 => tr("Enabled (0x01)"),
        _ => trf("Unknown state ({0})", &[&format!("{state:#04x}")]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coldplate_proto::aquaero::{SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN};

    fn curve_report() -> [u8; SETTINGS_REPORT_LEN] {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let start = 0x21C + index * 20;
            report[start..start + 2].fill(0xff);
        }
        report[0x21c..0x21e].copy_from_slice(&0x0058u16.to_be_bytes());
        report[0x212..0x214].copy_from_slice(&10_000u16.to_be_bytes());
        report[0x61c..0x620].copy_from_slice(&[0, 7, 0x07, 0xd0]);
        for i in 0..16 {
            let t = 0x620 + 2 * i;
            report[t..t + 2].copy_from_slice(&(2000 + 200 * i as u16).to_be_bytes());
            report[t + 32..t + 34].copy_from_slice(&(600 * i as u16).to_be_bytes());
        }
        report
    }

    #[test]
    fn both_shared_curve_edits_require_the_reviewed_fans_and_recover_one_word() {
        let mut report = curve_report();
        report[0x258..0x25a].copy_from_slice(&0x0058u16.to_be_bytes());
        report[0x24e..0x250].copy_from_slice(&10_000u16.to_be_bytes());
        let outputs = [true, false, false, true];
        let settings = Settings::from_report(&report).unwrap();
        let status = AquaeroStatus {
            hardware: 5600,
            firmware: 2104,
            structure: STRUCTURE_VERSION,
        };
        let mut snapshot = Snapshot::read(status, &settings).unwrap();
        snapshot.temperatures = Some([Some(3100); 8]);
        assert!(snapshot.shared_curve_outputs(1).is_err());
        snapshot.writable = true;
        assert_eq!(snapshot.shared_curve_outputs(1), Ok(outputs));
        assert!(snapshot.curve_output(1).is_err());
        assert!(snapshot.point_temperature_range(1, 2).is_err());
        assert_eq!(
            snapshot.shared_point_temperature_range(1, 2),
            Ok((2040, 2360))
        );
        let original = snapshot.clone();
        for (field, hundredths, old) in [
            (PointField::Output, 615, 600),
            (PointField::Temperature, 2360, 2200),
        ] {
            let change = SharedPointChange {
                outputs,
                curve: 1,
                point: 2,
                hundredths,
                aquabus: Default::default(),
            };
            let edit = SharedPointEdit {
                review: 1,
                change,
                fans_only: true,
                slots_checked: false,
            };
            assert!(
                snapshot
                    .apply_shared_point(
                        field,
                        SharedPointEdit {
                            fans_only: false,
                            ..edit
                        }
                    )
                    .is_err()
            );
            for mask in 0..16 {
                let proposed = std::array::from_fn(|i| (mask & (1 << i)) != 0);
                assert_eq!(
                    snapshot
                        .check_shared_point_change(
                            field,
                            SharedPointChange {
                                outputs: proposed,
                                ..change
                            }
                        )
                        .is_ok(),
                    proposed == outputs
                );
            }
            for (curve, point, value) in [
                (0, 2, hundredths),
                (5, 2, hundredths),
                (1, 0, hundredths),
                (1, 16, hundredths),
                (1, 2, old),
                (1, 2, 2361),
            ] {
                let change = SharedPointChange {
                    curve,
                    point,
                    hundredths: value,
                    ..change
                };
                assert!(
                    snapshot
                        .apply_shared_point(field, SharedPointEdit { change, ..edit })
                        .is_err()
                );
                assert_eq!(snapshot, original);
            }
            let undo = snapshot.apply_shared_point(field, edit).unwrap();
            assert_eq!(undo.hundredths, old);
            let written = match field {
                PointField::Output => {
                    settings.with_shared_point(Model::Aquaero5, outputs, 1, 2, hundredths)
                }
                PointField::Temperature => settings.with_shared_point_temperature(
                    Model::Aquaero5,
                    outputs,
                    1,
                    2,
                    hundredths,
                ),
            }
            .unwrap();
            let read = Snapshot::read(status, &written).unwrap();
            assert_eq!(snapshot.controllers, read.controllers);
            assert_eq!(snapshot.outputs, read.outputs);
            let inverse = SharedPointEdit {
                change: undo,
                ..edit
            };
            snapshot.temperatures = None;
            assert!(snapshot.matches_shared_point(field, change, 7, Some(2000)));
            assert!(!snapshot.matches_shared_point(field, change, 6, Some(2000)));
            assert!(!snapshot.matches_shared_point(field, change, 7, Some(2001)));
            assert!(!snapshot.matches_shared_point(field, undo, 7, Some(2000)));
            assert!(snapshot.apply_shared_point(field, inverse).is_err());
            snapshot.temperatures = original.temperatures;
            assert_eq!(snapshot.apply_shared_point(field, inverse).unwrap(), change);
            assert_eq!(snapshot, original);
            let mut other = snapshot.clone();
            other
                .controllers
                .as_mut()
                .unwrap()
                .aquabus
                .as_mut()
                .unwrap()[7] = other.outputs[0].control;
            assert!(other.check_shared_point(field, edit).is_err());
        }
    }

    #[test]
    fn a_curve_start_needs_its_exact_fans_a_live_input_and_the_confirmation() {
        for (users, slots) in [
            (vec![1], vec![]),
            (vec![1, 4], vec![]),
            (vec![1], vec![6]),
            (vec![], vec![6]),
        ] {
            let mut report = curve_report();
            report[0x21c..0x21e].fill(0xff);
            for number in users.iter().chain(&slots) {
                let at = 0x20c + 20 * (number - 1);
                report[at + 6..at + 8].copy_from_slice(&10_000u16.to_be_bytes());
                report[at + 15] = 2;
                report[at + 16..at + 18].copy_from_slice(&0x0058u16.to_be_bytes());
            }
            report[0x61c..0x61e].copy_from_slice(&[0, 0x15]);
            report[0x190..0x195].copy_from_slice(&[1, 0x07, 0x6c, 0, 30]);
            let status = AquaeroStatus {
                hardware: 6000,
                firmware: 2104,
                structure: STRUCTURE_VERSION,
            };
            let settings = Settings::from_report(&report).unwrap();
            let mut snapshot = Snapshot::read(status, &settings).unwrap();
            snapshot.writable = true;
            let change = StartChange {
                outputs: std::array::from_fn(|i| users.contains(&(i + 1))),
                aquabus: std::array::from_fn(|i| slots.contains(&(i + 5))),
                curve: 1,
                hundredths: 2050,
            };
            assert!(snapshot.check_start_change(change).is_err());
            let mut sources = [None; SOURCE_COUNT];
            sources[0x15] = Some(2100);
            snapshot.set_sources(sources);
            assert_eq!(
                snapshot.start_group(1),
                Ok((change.outputs, change.aquabus))
            );
            assert!(snapshot.start_group(2).is_err());
            assert!(snapshot.start_group(0).is_err());
            for start in [1900, 2000] {
                assert_eq!(snapshot.fallback_not_above(0x15, start), Some((6, 1900)));
            }
            assert_eq!(snapshot.fallback_not_above(0x15, 1899), None);
            assert_eq!(snapshot.fallback_not_above(7, 2000), None);
            let original = snapshot.clone();
            let edit = StartEdit {
                review: 1,
                change,
                fans_only: true,
                slots_checked: true,
            };
            let refused = |edit| {
                assert!(original.clone().apply_start(edit).is_err(), "{edit:?}");
            };
            refused(StartEdit {
                fans_only: false,
                ..edit
            });
            if !slots.is_empty() {
                refused(StartEdit {
                    slots_checked: false,
                    ..edit
                });
            }
            for change in [
                StartChange {
                    hundredths: 2000,
                    ..change
                },
                StartChange {
                    hundredths: -1,
                    ..change
                },
                StartChange {
                    hundredths: 1999,
                    ..change
                },
                StartChange {
                    hundredths: 5001,
                    ..change
                },
                StartChange { curve: 2, ..change },
                StartChange {
                    outputs: change.outputs.map(|used| !used),
                    ..change
                },
                StartChange {
                    aquabus: change.aquabus.map(|used| !used),
                    ..change
                },
            ] {
                refused(StartEdit { change, ..edit });
            }
            let undo = snapshot.apply_start(edit).unwrap();
            assert_eq!(
                undo,
                StartChange {
                    hundredths: 2000,
                    ..change
                }
            );
            assert!(snapshot.matches_start(change, 0x15));
            assert!(!snapshot.matches_start(change, 7));
            assert!(!original.matches_start(change, 0x15));
            snapshot
                .apply_start(StartEdit {
                    change: undo,
                    ..edit
                })
                .unwrap();
            assert_eq!(snapshot, original);
            snapshot.writable = false;
            assert!(snapshot.apply_start(edit).is_err());
        }
    }

    #[test]
    fn a_start_temperature_is_read_exactly_in_both_units() {
        for (input, fahrenheit, stored) in [
            ("0", false, Some(0)),
            ("19.5", false, Some(1950)),
            ("100", false, Some(10_000)),
            ("100.01", false, None),
            ("-0.01", false, None),
            ("19.505", false, None),
            ("", false, None),
            ("32", true, Some(0)),
            ("67.1", true, Some(1950)),
            ("212", true, Some(10_000)),
            ("31.9", true, None),
        ] {
            assert_eq!(parse_start(input, fahrenheit).ok(), stored, "{input}");
        }
    }

    #[test]
    fn curve_edits_bind_one_point_and_a_fresh_local_input_to_one_fan() {
        let report = curve_report();
        let settings = Settings::from_report(&report).unwrap();
        let mut snapshot = Snapshot::read(
            AquaeroStatus {
                structure: STRUCTURE_VERSION,
                firmware: 2104,
                hardware: 5600,
            },
            &settings,
        )
        .unwrap();
        let change = PointChange {
            output: 1,
            curve: 1,
            point: 2,
            hundredths: 601,
        };
        let edit = PointEdit {
            review: 1,
            change,
            fan_only: true,
        };
        snapshot.writable = true;
        assert!(snapshot.check_point(edit).is_err());
        snapshot.temperatures = Some([Some(3000); 8]);
        snapshot.temperatures.as_mut().unwrap()[7] = None;
        assert!(snapshot.check_point(edit).is_err());
        snapshot.temperatures.as_mut().unwrap()[7] = Some(3100);
        assert!(
            snapshot
                .check_point(PointEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, curve, point, hundredths) in [
            (0, 1, 2, 601),
            (2, 1, 2, 601),
            (1, 0, 2, 601),
            (1, 5, 2, 601),
            (1, 1, 0, 601),
            (1, 1, 1, 601),
            (1, 1, 16, 601),
            (1, 1, 2, 0),
            (1, 1, 2, 600),
            (1, 1, 2, 1201),
        ] {
            assert!(
                snapshot
                    .check_point_change(PointChange {
                        output,
                        curve,
                        point,
                        hundredths
                    })
                    .is_err()
            );
        }
        let before = snapshot.clone();
        let undo = snapshot.apply_point(edit).unwrap();
        let after = settings
            .with_fan_point(Model::Aquaero5, 0, 1, 2, change.hundredths)
            .unwrap();
        let expected = Snapshot::read(snapshot.status, &after).unwrap();
        assert_eq!(snapshot.outputs, expected.outputs);
        assert_eq!(snapshot.controllers, expected.controllers);
        assert_eq!(undo.hundredths, 600);
        snapshot
            .apply_point(PointEdit {
                change: undo,
                ..edit
            })
            .unwrap();
        assert_eq!(snapshot, before);
        let temperature = PointEdit {
            change: PointChange {
                hundredths: parse_point_temperature("72,95", true).unwrap(),
                ..change
            },
            ..edit
        };
        assert_eq!(temperature.change.hundredths, 2275);
        assert_eq!(snapshot.point_temperature_range(1, 2), Ok((2040, 2360)));
        assert!(
            snapshot
                .check_point_temperature(PointEdit {
                    fan_only: false,
                    ..temperature
                })
                .is_err()
        );
        for raw in [0, 2039, 2200, 2361, u16::MAX] {
            assert!(
                snapshot
                    .check_point_temperature_change(PointChange {
                        hundredths: raw,
                        ..change
                    })
                    .is_err()
            );
        }
        let inverse = snapshot.apply_point_temperature(temperature).unwrap();
        let after = settings
            .with_fan_point_temperature(Model::Aquaero5, 0, 1, 2, 2275)
            .unwrap();
        assert_eq!(
            snapshot.controllers,
            Snapshot::read(snapshot.status, &after).unwrap().controllers
        );
        assert_eq!(inverse.hundredths, 2200);
        snapshot
            .apply_point_temperature(PointEdit {
                change: inverse,
                ..temperature
            })
            .unwrap();
        assert_eq!(snapshot, before);
        for (text, unit, expected) in [
            ("68", true, 2000),
            ("212", true, 10000),
            ("90.51", true, 3251),
            ("99,99", false, 9999),
        ] {
            assert_eq!(parse_point_temperature(text, unit), Ok(expected));
        }
        for (text, unit) in [
            ("67.99", true),
            ("212.01", true),
            ("19.99", false),
            ("100.01", false),
            ("20.001", false),
        ] {
            assert!(parse_point_temperature(text, unit).is_err());
        }
        snapshot.temperatures = None;
        assert!(snapshot.check_point_temperature(temperature).is_err());
        snapshot.temperatures = before.temperatures;
        snapshot
            .controllers
            .as_mut()
            .unwrap()
            .aquabus
            .as_mut()
            .unwrap()[7] = snapshot.outputs[0].control;
        assert!(snapshot.check_point(edit).is_err());
        assert!(snapshot.check_point_temperature(temperature).is_err());
    }

    #[test]
    fn target_changes_bind_the_sensor_pid_and_fan_and_preserve_the_undo_temperature() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let start = 0x21C + index * 20;
            report[start..start + 2].fill(0xff);
        }
        report[0x21c..0x21e].copy_from_slice(&0x0040u16.to_be_bytes());
        report[0x212..0x214].copy_from_slice(&10_000u16.to_be_bytes());
        report[0x59c..0x5a0].copy_from_slice(&[0, 7, 0x0d, 0xac]);
        report[0x5bc..0x5c0].copy_from_slice(&[0, 7, 0x0d, 0xac]);
        let settings = Settings::from_report(&report).unwrap();
        let mut snapshot = Snapshot::read(
            AquaeroStatus {
                structure: STRUCTURE_VERSION,
                firmware: 2104,
                hardware: 5600,
            },
            &settings,
        )
        .unwrap();
        let change = TargetChange {
            output: 1,
            pid: 1,
            hundredths: parse_target("90.5", true).unwrap(),
        };
        assert_eq!(change.hundredths, 3250);
        let edit = TargetEdit {
            review: 1,
            change,
            fan_only: true,
        };
        snapshot.writable = true;
        assert!(snapshot.check_target(edit).is_err());
        snapshot.temperatures = Some([Some(3000); 8]);
        snapshot.temperatures.as_mut().unwrap()[7] = None;
        assert!(snapshot.check_target(edit).is_err());
        snapshot.temperatures.as_mut().unwrap()[7] = Some(3100);
        assert!(
            snapshot
                .check_target(TargetEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, pid, hundredths) in [
            (0, 1, 3250),
            (2, 1, 3250),
            (1, 0, 3250),
            (1, 3, 3250),
            (1, 9, 3250),
            (1, 1, 3500),
            (1, 1, 99),
            (1, 1, 8001),
        ] {
            assert!(
                snapshot
                    .check_target_change(TargetChange {
                        output,
                        pid,
                        hundredths
                    })
                    .is_err()
            );
        }
        let before = snapshot.clone();
        let undo = snapshot.apply_target(edit).unwrap();
        let after = settings
            .with_fan_target(Model::Aquaero5, 0, 1, change.hundredths)
            .unwrap();
        let expected = Snapshot::read(snapshot.status, &after).unwrap();
        assert_eq!(snapshot.outputs, expected.outputs);
        assert_eq!(snapshot.controllers, expected.controllers);
        assert_eq!(undo.hundredths, 3500);
        snapshot
            .apply_target(TargetEdit {
                change: undo,
                ..edit
            })
            .unwrap();
        assert_eq!(snapshot, before);
        let bank = snapshot.controllers.as_mut().unwrap();
        bank.aquabus.as_mut().unwrap()[7] = snapshot.outputs[0].control;
        assert!(snapshot.check_target(edit).is_err());
        for (text, unit, raw) in [
            ("1", false, 100),
            ("33.8", true, 100),
            ("176.00", true, 8000),
            ("80,00", false, 8000),
            ("90.51", true, 3251),
            ("35,01", false, 3501),
        ] {
            assert_eq!(parse_target(text, unit), Ok(raw));
        }
        for (text, unit) in [
            ("0.99", false),
            ("80.01", false),
            ("33.79", true),
            ("176.01", true),
            ("25.001", false),
            ("-1", false),
            ("NaN", false),
            ("1000", true),
        ] {
            assert!(parse_target(text, unit).is_err());
        }
    }

    #[test]
    fn a_target_needs_a_confirmed_source_and_its_reading() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let start = 0x21C + index * 20;
            report[start..start + 2].fill(0xff);
        }
        report[0x21c..0x21e].copy_from_slice(&0x0040u16.to_be_bytes());
        report[0x212..0x214].copy_from_slice(&10_000u16.to_be_bytes());
        report[0x178..0x17a].copy_from_slice(&5000u16.to_be_bytes());
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 6000,
        };
        let change = TargetChange {
            output: 1,
            pid: 1,
            hundredths: 3600,
        };
        for source in 0u16..0x20 {
            report[0x59c..0x5a0].copy_from_slice(&[0, source as u8, 0x0d, 0xac]);
            let settings = Settings::from_report(&report).unwrap();
            let mut snapshot = Snapshot::read(status, &settings).unwrap();
            snapshot.writable = true;
            let confirmed = TemperatureSource::confirmed(source);
            snapshot.temperatures = Some([Some(3000); 8]);
            assert_eq!(
                snapshot.check_target_change(change).is_ok(),
                source < 8,
                "{source:#x}"
            );
            for missing in 0..SOURCE_COUNT {
                let mut sources = [Some(3000); SOURCE_COUNT];
                sources[missing] = if missing % 2 == 0 {
                    None
                } else {
                    Some(i16::MAX)
                };
                snapshot.set_sources(sources);
                let expected = confirmed && usize::from(source) != missing;
                assert_eq!(snapshot.check_target_change(change).is_ok(), expected);
                assert_eq!(
                    snapshot.check_input(source).is_ok(),
                    usize::from(source) != missing && usize::from(source) < SOURCE_COUNT
                );
            }
            let note = snapshot.source_note(source, |v| v.to_string());
            assert_eq!(note.is_some(), (0x10..=0x1B).contains(&source));
            snapshot.set_sources([Some(3000); SOURCE_COUNT]);
            let mut answer = serde_json::to_value(&snapshot).unwrap();
            assert_eq!(answer["sources"].as_array().unwrap().len(), 24);
            assert_eq!(answer["virtual_sources"].as_array().unwrap().len(), 4);
            answer.as_object_mut().unwrap().remove("virtual_sources");
            let mut snapshot: Snapshot = serde_json::from_value(answer).unwrap();
            assert_eq!(
                snapshot.check_target_change(change).is_ok(),
                confirmed && source < 0x18
            );
            if source == 0x10 {
                let mut sources = [Some(3000); SOURCE_COUNT];
                sources[0x10] = Some(5000);
                snapshot.set_sources(sources);
                let fed = snapshot.source_note(source, |v| v.to_string()).unwrap();
                assert!(fed.contains("same") && !fed.contains("Coldplate"));
                assert_ne!(note.as_deref(), Some(fed.as_str()));
            }
        }
    }

    #[test]
    fn a_curve_on_virtual_sensor_1_or_2_changes_its_points_but_not_start_while_a_fan_uses_it() {
        let mut report = curve_report();
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 6000,
        };
        let change = |point, hundredths| PointChange {
            output: 1,
            curve: 1,
            point,
            hundredths,
        };
        for source in 0x18u8..=0x1B {
            report[0x61d] = source;
            let settings = Settings::from_report(&report).unwrap();
            let mut snapshot = Snapshot::read(status, &settings).unwrap();
            snapshot.writable = true;
            snapshot.set_sources([Some(300); SOURCE_COUNT]);
            let confirmed = source < 0x1A;
            for (result, name) in [
                (snapshot.check_point_change(change(2, 601)), "output"),
                (
                    snapshot.check_point_temperature_change(change(2, 2201)),
                    "temperature",
                ),
                (snapshot.curve_output(1).map(|_| ()), "curve"),
            ] {
                assert_eq!(result.is_ok(), confirmed, "{source:#x} {name}");
            }
            let start = StartChange {
                outputs: [true, false, false, false],
                curve: 1,
                hundredths: 2100,
                aquabus: Default::default(),
            };
            let refused = if confirmed {
                SettingsError::StartVirtual
            } else {
                SettingsError::CurveSource
            }
            .to_string();
            assert_eq!(snapshot.check_start_change(start), Err(refused.clone()));
            assert_eq!(snapshot.start_group(1), Err(refused.clone()));
            let curve = &snapshot.controllers.as_ref().unwrap().curves[0];
            assert_eq!(curve.start_locked(), confirmed.then_some(refused));
            assert_eq!(snapshot.destination_source(0x58).is_ok(), confirmed);
            for missing in [None, Some(i16::MAX)] {
                let mut sources = [Some(300); SOURCE_COUNT];
                sources[usize::from(source)] = missing;
                snapshot.set_sources(sources);
                assert!(snapshot.check_point_change(change(2, 601)).is_err());
                assert!(
                    snapshot
                        .check_point_temperature_change(change(2, 2201))
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn a_shared_target_binds_the_input_and_every_fan_before_apply_and_undo() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        let outputs = [true, false, false, true];
        for i in 0..12 {
            let start = 0x21C + i * 20;
            report[start..start + 2].fill(0xff);
            if outputs.get(i) == Some(&true) {
                report[start..start + 2].copy_from_slice(&0x0047u16.to_be_bytes());
                report[start - 10..start - 8].copy_from_slice(&10000u16.to_be_bytes());
            }
        }
        for start in [0x59c, 0x60c] {
            report[start..start + 4].copy_from_slice(&[0, 7, 0x0d, 0xac]);
        }
        let settings = Settings::from_report(&report).unwrap();
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 5600,
        };
        let mut state = Snapshot::read(status, &settings).unwrap();
        let change = SharedTargetChange {
            outputs,
            pid: 8,
            hundredths: parse_target("90.51", true).unwrap(),
            aquabus: Default::default(),
        };
        let edit = SharedTargetEdit {
            review: 1,
            change,
            fans_only: true,
            slots_checked: false,
        };
        state.temperatures = Some([Some(3100); 8]);
        assert!(state.check_shared_target(edit).is_err());
        state.writable = true;
        assert!(state.target_output(8).is_err());
        assert_eq!(state.shared_target_outputs(8), Ok(outputs));
        assert!(
            state
                .check_shared_target(SharedTargetEdit {
                    fans_only: false,
                    ..edit
                })
                .is_err()
        );
        for mask in 0..16 {
            let outputs = std::array::from_fn(|i| (mask & (1 << i)) != 0);
            let proposed = SharedTargetChange { outputs, ..change };
            assert_eq!(
                state.check_shared_target_change(proposed).is_ok(),
                proposed == change
            );
        }
        let original = state.clone();
        for (pid, hundredths) in [(0, 500), (1, 500), (9, 500), (8, 99), (8, 3500), (8, 8001)] {
            let change = SharedTargetChange {
                pid,
                hundredths,
                ..change
            };
            assert!(
                state
                    .apply_shared_target(SharedTargetEdit { change, ..edit })
                    .is_err()
            );
            assert_eq!(state, original);
        }
        let undo = state.apply_shared_target(edit).unwrap();
        let written = settings
            .with_shared_target(Model::Aquaero5, outputs, 8, 3251)
            .unwrap();
        let expected = Snapshot::read(status, &written).unwrap();
        assert_eq!(state.outputs, expected.outputs);
        assert_eq!(state.controllers, expected.controllers);
        assert_eq!(undo.hundredths, 3500);
        let restore = SharedTargetEdit {
            change: undo,
            ..edit
        };
        for missing in [None, Some(i16::MAX)] {
            state.temperatures.as_mut().unwrap()[7] = missing;
            assert!(state.matches_shared_target(change, 7));
            assert!(!state.matches_shared_target(change, 6));
            assert!(!state.matches_shared_target(undo, 7));
            assert!(!state.matches_shared_target(
                SharedTargetChange {
                    outputs: [true; 4],
                    ..change
                },
                7
            ));
            let before = state.clone();
            assert!(state.apply_shared_target(restore).is_err());
            assert_eq!(state, before);
        }
        state.temperatures = original.temperatures;
        assert_eq!(state.apply_shared_target(restore).unwrap(), change);
        assert_eq!(state, original);
        let mut mismatch = state.clone();
        mismatch.controllers.as_mut().unwrap().targets[7].source = 0;
        assert!(mismatch.check_shared_target(edit).is_err());
        state
            .controllers
            .as_mut()
            .unwrap()
            .aquabus
            .as_mut()
            .unwrap()[7] = state.outputs[0].control;
        assert!(state.check_shared_target(edit).is_err());
    }

    #[test]
    fn reassigning_a_fan_requires_both_presets_and_keeps_their_powers() {
        let mut bytes = curve_report();
        bytes[0x21c..0x21e].copy_from_slice(&0x005Cu16.to_be_bytes());
        for at in [0x55C, 0x55E, 0x59A] {
            bytes[at..at + 2].copy_from_slice(&3000u16.to_be_bytes());
        }
        let status = AquaeroStatus {
            hardware: 5600,
            firmware: 2009,
            structure: STRUCTURE_VERSION,
        };
        let settings = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::read(status, &settings).unwrap();
        let change = AssignmentChange {
            output: 1,
            from: 1,
            to: 32,
        };
        let edit = AssignmentEdit {
            review: 7,
            change,
            fan_only: true,
        };
        assert!(state.apply_assignment(edit).is_err());
        state.writable = true;
        let original = state.clone();
        assert!(
            state
                .apply_assignment(AssignmentEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, from, to) in [
            (0, 1, 32),
            (5, 1, 32),
            (2, 1, 32),
            (1, 2, 32),
            (1, 1, 0),
            (1, 1, 1),
            (1, 1, 33),
        ] {
            let change = AssignmentChange { output, from, to };
            assert!(
                state
                    .apply_assignment(AssignmentEdit { change, ..edit })
                    .is_err()
            );
        }
        assert_eq!(state, original);
        let undo = state.apply_assignment(edit).unwrap();
        let written = settings
            .with_fan_assignment(Model::Aquaero5, 0, 1, 32)
            .unwrap();
        let actual = Snapshot::read(status, &written).unwrap();
        assert_eq!(actual.outputs, state.outputs);
        assert_eq!(actual.controllers, original.controllers);
        assert_eq!(state.controllers, original.controllers);
        assert!(state.apply_assignment(edit).is_err());
        assert_eq!(
            state
                .apply_assignment(AssignmentEdit {
                    change: undo,
                    ..edit
                })
                .unwrap(),
            change
        );
        assert_eq!(state, original);

        for control in [
            Control::Preset {
                number: 1,
                hundredths: 3000,
            },
            Control::Preset {
                number: 32,
                hundredths: 5000,
            },
            Control::Unknown(42),
        ] {
            let mut other = original.clone();
            other.outputs[3].control = control;
            assert!(other.check_assignment(edit).is_err());
            let mut other = original.clone();
            other
                .controllers
                .as_mut()
                .unwrap()
                .aquabus
                .as_mut()
                .unwrap()[7] = control;
            assert!(other.check_assignment(edit).is_err());
        }
        for power in [0, 10001] {
            let mut other = original.clone();
            other.controllers.as_mut().unwrap().presets[31] = power;
            assert!(other.check_assignment(edit).is_err());
        }
        state.controllers.as_mut().unwrap().aquabus = None;
        assert!(state.check_assignment(edit).is_err());
    }

    #[test]
    fn a_shared_assignment_checks_every_fan_and_undo_uses_the_new_groups() {
        let mut bytes = curve_report();
        for (offset, id) in [(0x21C, 0x5C), (0x230, 0x7B), (0x258, 0x5C)] {
            bytes[offset..offset + 2].copy_from_slice(&[0, id]);
            bytes[offset - 10..offset - 8].copy_from_slice(&10_000u16.to_be_bytes());
        }
        bytes[0x55C..0x55E].copy_from_slice(&3000u16.to_be_bytes());
        bytes[0x59A..0x59C].copy_from_slice(&4000u16.to_be_bytes());
        let status = AquaeroStatus {
            hardware: 5600,
            firmware: 2009,
            structure: STRUCTURE_VERSION,
        };
        let settings = Settings::from_report(&bytes).unwrap();
        let mut state = Snapshot::read(status, &settings).unwrap();
        assert!(state.shared_assignment(4, 32).is_err());
        state.writable = true;
        let original = state.clone();
        let change = state.shared_assignment(4, 32).unwrap();
        assert_eq!(change.from, 1);
        assert_eq!(change.from_outputs, [true, false, false, true]);
        assert_eq!(change.to_outputs, [false, true, false, false]);
        assert_eq!(change.outputs(), [true, true, false, true]);
        let edit = SharedAssignmentEdit {
            review: 7,
            change,
            fans_only: true,
        };
        assert!(
            state
                .apply_shared_assignment(SharedAssignmentEdit {
                    fans_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, to) in [(0, 32), (3, 32), (5, 32), (4, 0), (4, 1), (4, 33)] {
            assert!(state.shared_assignment(output, to).is_err());
        }
        for mask in 0..256 {
            let proposed = SharedAssignmentChange {
                from_outputs: std::array::from_fn(|i| mask & (1 << i) != 0),
                to_outputs: std::array::from_fn(|i| mask & (16 << i) != 0),
                ..change
            };
            assert_eq!(
                state.check_shared_assignment_change(proposed).is_ok(),
                proposed == change
            );
        }
        assert!(
            state
                .check_shared_assignment_change(SharedAssignmentChange { from: 2, ..change })
                .is_err()
        );
        for index in [0, 1, 3] {
            let mut other = state.clone();
            other.outputs[index].mode = Mode::Speed;
            assert!(other.check_shared_assignment(edit).is_err());
            let mut other = state.clone();
            other.outputs[index].min_power = 10_000;
            assert!(other.check_shared_assignment(edit).is_err());
        }
        for index in [0, 31] {
            let mut other = state.clone();
            other.controllers.as_mut().unwrap().presets[index] += 1;
            assert!(other.check_shared_assignment(edit).is_err());
        }
        for control in [
            state.outputs[0].control,
            state.outputs[1].control,
            Control::Unknown(42),
        ] {
            let mut other = state.clone();
            other
                .controllers
                .as_mut()
                .unwrap()
                .aquabus
                .as_mut()
                .unwrap()[7] = control;
            assert!(other.check_shared_assignment(edit).is_err());
        }
        assert_eq!(state, original);
        let undo = state.apply_shared_assignment(edit).unwrap();
        assert_eq!(undo, state.shared_assignment(4, 1).unwrap());
        assert_eq!(undo.from_outputs, [false, true, false, true]);
        assert_eq!(undo.to_outputs, [true, false, false, false]);
        assert_eq!(state.controllers, original.controllers);
        assert!(state.apply_shared_assignment(edit).is_err());
        assert_eq!(
            state.apply_shared_assignment(SharedAssignmentEdit {
                change: undo,
                ..edit
            }),
            Ok(change)
        );
        assert_eq!(state, original);

        state.outputs[1].control = Control::None;
        assert_eq!(
            state.shared_assignment(4, 32).unwrap().to_outputs,
            [false; 4]
        );
        let mut other = state.clone();
        other.outputs[0].control = Control::None;
        assert!(other.shared_assignment(4, 32).is_err());
        state.controllers.as_mut().unwrap().aquabus = None;
        assert!(state.shared_assignment(4, 32).is_err());
    }

    #[test]
    fn shared_preset_review_binds_all_and_only_the_affected_local_fans() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for i in 0..12 {
            let start = 0x21C + i * 20;
            report[start..start + 2].fill(0xff);
            if i == 1 || i == 3 {
                report[start..start + 2].copy_from_slice(&0x005eu16.to_be_bytes());
                report[start - 10..start - 8].copy_from_slice(&10000u16.to_be_bytes());
            }
        }
        report[0x560..0x562].copy_from_slice(&5000u16.to_be_bytes());
        let settings = Settings::from_report(&report).unwrap();
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 5600,
        };
        let mut state = Snapshot::read(status, &settings).unwrap();
        let outputs = [false, true, false, true];
        let change = SharedPresetChange {
            outputs,
            preset: 3,
            hundredths: 6178,
            aquabus: Default::default(),
        };
        let edit = SharedPresetEdit {
            review: 1,
            change,
            fans_only: true,
            slots_checked: false,
        };
        assert!(state.check_shared_preset(edit).is_err());
        state.writable = true;
        assert_eq!(state.shared_preset_outputs(3), Ok(outputs));
        assert!(state.preset_output(3).is_err());
        assert!(
            state
                .check_shared_preset(SharedPresetEdit {
                    fans_only: false,
                    ..edit
                })
                .is_err()
        );
        let original = state.clone();
        for mask in 0..16 {
            let outputs = std::array::from_fn(|i| (mask & (1 << i)) != 0);
            let proposed = SharedPresetChange { outputs, ..change };
            assert_eq!(
                state.check_shared_preset_change(proposed).is_ok(),
                proposed == change
            );
        }
        for (preset, hundredths) in [(0, 1), (33, 1), (3, 0), (3, 5000), (3, 10001)] {
            assert!(
                state
                    .apply_shared_preset(SharedPresetChange {
                        preset,
                        hundredths,
                        ..change
                    })
                    .is_err()
            );
            assert_eq!(state, original);
        }
        let undo = state.apply_shared_preset(change).unwrap();
        let written = settings
            .with_shared_preset(Model::Aquaero5, outputs, 3, 6178)
            .unwrap();
        let read_back = Snapshot::read(status, &written).unwrap();
        assert_eq!(state.outputs, read_back.outputs);
        assert_eq!(state.controllers, read_back.controllers);
        assert_eq!(state.apply_shared_preset(undo).unwrap(), change);
        assert_eq!(state, original);
        for i in [1, 3] {
            for mode in [Mode::Speed, Mode::Unknown(77)] {
                let mut invalid = original.clone();
                invalid.outputs[i].mode = mode;
                assert!(invalid.check_shared_preset(edit).is_err());
            }
            let mut invalid = original.clone();
            invalid.outputs[i].min_power = 10000;
            assert!(invalid.check_shared_preset(edit).is_err());
            let mut invalid = original.clone();
            invalid.outputs[i].control = Control::Preset {
                number: 3,
                hundredths: 50,
            };
            assert!(invalid.check_shared_preset(edit).is_err());
        }
        let bank = state.controllers.as_mut().unwrap();
        bank.aquabus.as_mut().unwrap()[7] = state.outputs[1].control;
        assert!(state.check_shared_preset(edit).is_err());
        state.controllers.as_mut().unwrap().aquabus = None;
        assert!(state.check_shared_preset(edit).is_err());
    }

    #[test]
    fn a_preset_write_needs_the_exact_fan_value_and_confirmation() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        for index in 0..12 {
            let start = 0x21C + index * 20;
            report[start..start + 2].fill(0xFF);
        }
        report[0x21C..0x21E].copy_from_slice(&0x005Eu16.to_be_bytes());
        report[0x212..0x214].copy_from_slice(&10_000u16.to_be_bytes());
        report[0x560..0x562].copy_from_slice(&5000u16.to_be_bytes());
        let settings = Settings::from_report(&report).unwrap();
        let mut snapshot = Snapshot::read(
            AquaeroStatus {
                structure: STRUCTURE_VERSION,
                firmware: 2104,
                hardware: 5600,
            },
            &settings,
        )
        .unwrap();
        let change = PresetChange {
            output: 1,
            preset: 3,
            hundredths: parse_preset("34.56").unwrap(),
        };
        let edit = PresetEdit {
            review: 7,
            change,
            fan_only: true,
        };
        assert!(snapshot.check_preset(edit).is_err());
        snapshot.writable = true;
        assert!(snapshot.check_preset(edit).is_ok());
        let changed = settings
            .with_fan_preset(Model::Aquaero5, 0, change.preset, change.hundredths)
            .unwrap();
        assert_eq!(&changed.as_report()[0x560..0x562], &3456u16.to_be_bytes());
        for (text, expected) in [("0,01", 1), ("3.7", 370), ("100", 10000)] {
            assert_eq!(parse_preset(text), Ok(expected));
        }
        for text in [
            "0", "-1", "1.001", "1e1", "nan", "100.01", "2.", "2.3.4", "65536",
        ] {
            assert!(parse_preset(text).is_err());
        }
        assert!(
            snapshot
                .check_preset(PresetEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for (output, preset, hundredths) in [
            (0, 3, 1),
            (2, 3, 1),
            (1, 0, 1),
            (1, u16::MAX, 1),
            (1, 3, 0),
            (1, 3, 5000),
            (1, 3, 10001),
        ] {
            assert!(
                snapshot
                    .check_preset(PresetEdit {
                        change: PresetChange {
                            output,
                            preset,
                            hundredths
                        },
                        ..edit
                    })
                    .is_err()
            );
        }
        snapshot
            .controllers
            .as_mut()
            .unwrap()
            .aquabus
            .as_mut()
            .unwrap()[7] = snapshot.outputs[0].control;
        assert!(snapshot.check_preset(edit).is_err());
        snapshot.controllers.as_mut().unwrap().aquabus = None;
        assert!(snapshot.check_preset(edit).is_err());
    }

    #[test]
    fn a_mode_write_requires_an_eligible_output_and_confirmation_for_a_fan_alone() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[1..3].copy_from_slice(&STRUCTURE_VERSION.to_be_bytes());
        let settings = Settings::from_report(&report).unwrap();
        let status = AquaeroStatus {
            structure: STRUCTURE_VERSION,
            firmware: 2104,
            hardware: 5600,
        };
        let mut snapshot = Snapshot::read(status, &settings).unwrap();
        let mut edit = ModeEdit {
            review: 1,
            change: ModeChange {
                output: 4,
                pwm: true,
            },
            fan_only: true,
        };
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.writable = true;
        assert!(snapshot.check_mode(edit).is_ok());
        assert!(
            snapshot
                .check_mode(ModeEdit {
                    fan_only: false,
                    ..edit
                })
                .is_err()
        );
        for output in [0, 1, 2, 3, 5, u8::MAX] {
            edit.change.output = output;
            assert!(snapshot.check_mode(edit).is_err());
        }
        edit.change = ModeChange {
            output: 1,
            pwm: false,
        };
        snapshot.outputs[0].mode = Mode::Pwm;
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.status.hardware = 6000;
        assert!(snapshot.check_mode(edit).is_ok());
        snapshot.outputs[1].mode = Mode::Unknown(3);
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.outputs[1].mode = Mode::Power;
        snapshot.outputs[0].mode = Mode::Speed;
        assert!(snapshot.check_mode(edit).is_err());
        edit.change.pwm = true;
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.outputs[0].mode = Mode::Pwm;
        assert!(snapshot.check_mode(edit).is_err());
        snapshot.outputs[0].mode = Mode::Power;
        assert!(snapshot.check_mode(edit).is_ok());
        snapshot.status.firmware = 1;
        assert!(snapshot.check_mode(edit).is_err());
    }
}
