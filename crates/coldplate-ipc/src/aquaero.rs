use coldplate_proto::aquaero::{
    AQUABUS_FAN_COUNT, Controls, FIRST_AMPLIFIER_SOURCE, Model, NO_SOURCE, OUTPUT_COUNT,
    OutputMode, SOURCE_COUNT, STRUCTURE_VERSION, Settings, SettingsError, TemperatureSource,
    VIRTUAL_SENSOR_COUNT,
};

const LISTED_SOURCES: usize = 24;
const AMPLIFIER_SOURCES: usize = SOURCE_COUNT - FIRST_AMPLIFIER_SOURCE;

use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::i18n::{tr, trf};
use crate::{AquaeroStatus, SettingChange, hex};

mod actions;
mod alarms;
mod aquabus;
mod changes;
mod controllers;
mod fans;
mod feeds;
mod moves;
mod names;
mod page;
mod software;
mod source;
mod start;
mod stored;
mod timers;

pub use actions::{
    ACTION_COUNT, ALARM_LEVEL_COUNT, NO_ACTION, action_text, alarm_delay, free_place, level_led,
    stored_actions,
};
pub use alarms::{AlarmKind, next_alarm, stored_alarms};
pub use aquabus::{BusFan, Followers, idle};
use aquabus::{Fans, no_slots};

pub use changes::{GATHER, Outbox};
pub use feeds::{Feeds, Sent};
pub use moves::{ControllerChange, ControllerEdit, control_id};
pub use names::{LONGEST_NAME, Names, control_key, source_slot};
pub use page::{Answer, Page, Undo, Unit};
pub use software::{SoftwareChange, SoftwareEdit};
pub use source::{SourceChange, SourceEdit};
pub use start::{StartChange, StartEdit, parse_start};
pub use stored::{DeviceName, DeviceNames, NameDifferences, placed};
pub use timers::{TIMER_COUNT, next_timer, stored_timers, timer_field, timer_removal};

use controllers::temperature_hundredths;
pub use controllers::{
    Control, Curve, Point, PointChange, PointEdit, PointField, PresetChange, PresetEdit,
    SharedPointChange, SharedPointEdit, SharedPresetChange, SharedPresetEdit, SharedTargetChange,
    SharedTargetEdit, Target, TargetChange, TargetEdit, parse_point_temperature, parse_preset,
    parse_target,
};
pub use fans::{
    AssignmentChange, AssignmentEdit, Mode, ModeChange, ModeEdit, Output, SharedAssignmentChange,
    SharedAssignmentEdit,
};
pub use software::{Software, SoftwareUsers, led_controller_name, software_state_name};
pub use source::source_name;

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
    pub sources: Option<[Option<i16>; LISTED_SOURCES]>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amplifier_sources: Option<[Option<i16>; AMPLIFIER_SOURCES]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_report: Option<String>,
    /// The active profile, counted from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<u8>,
    /// Only after a request for the names on the aquaero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<Box<DeviceNames>>,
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

impl Controllers {
    fn read(controls: Controls, model: Model) -> Self {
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
            software_users: Some(controls.software_users(model).map(|users| SoftwareUsers {
                virtual_sensors: users.virtual_sensors.iter().map(|&n| n as u8).collect(),
                controllers: users.controllers.into_iter().map(Control::from).collect(),
                slots: users.slots.iter().map(|&n| n as u8).collect(),
                unclear: users.unclear,
            })),
            aquabus_fans: None,
        }
    }
}

fn whole(report: &str) -> Option<Settings> {
    Settings::from_report(&hex::decode(report)?).ok()
}

pub fn check_status(status: AquaeroStatus) -> Result<Model, String> {
    Model::from_hardware(status.hardware)
        .filter(|_| status.structure == STRUCTURE_VERSION && status.firmware >= FIRST_RUNNING)
        .ok_or_else(|| tr("Coldplate cannot read output settings from this aquaero version."))
}

impl Snapshot {
    pub fn read(status: AquaeroStatus, settings: &Settings) -> Result<Self, String> {
        let model = check_status(status)?;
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
        let mut controllers = Controllers::read(controls, model);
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
            amplifier_sources: None,
            report: Some(hex::encode(settings.as_report())),
            previous_report: None,
            profile: None,
            names: None,
        })
    }

    pub fn set_sources(&mut self, sources: [Option<i16>; SOURCE_COUNT]) {
        self.temperatures = Some(std::array::from_fn(|i| sources[i]));
        let (listed, rest) = sources.split_at(LISTED_SOURCES);
        self.sources = listed.try_into().ok();
        self.virtual_sources = rest[..VIRTUAL_SENSOR_COUNT].try_into().ok();
        self.amplifier_sources = sources[FIRST_AMPLIFIER_SOURCE..].try_into().ok();
    }

    /// Every setting of the aquaero, if the service sends them.
    pub fn settings(&self) -> Option<Settings> {
        whole(self.report.as_deref()?)
    }

    /// The settings from before everything since the last save.
    pub fn previous_settings(&self) -> Option<Settings> {
        whole(self.previous_report.as_deref()?)
    }

    /// The same aquaero with other settings, as a page shows a change that is still on its way.
    pub fn with_settings(&self, settings: &Settings) -> Result<Self, String> {
        let Self {
            outputs,
            controllers,
            report,
            ..
        } = Self::read(self.status, settings)?;
        Ok(Self {
            outputs,
            controllers,
            report,
            ..self.clone()
        })
    }

    /// What takes back everything since the last save.
    pub fn undo(&self) -> Option<Vec<SettingChange>> {
        let changes = self.settings()?.differences(&self.previous_settings()?);
        Some(
            changes
                .into_iter()
                .map(|(setting, value)| SettingChange {
                    name: setting.to_string(),
                    value,
                })
                .collect(),
        )
    }

    pub fn model(&self) -> Option<Model> {
        Model::from_hardware(self.status.hardware)
    }

    pub fn takes_source(&self, raw: u16) -> bool {
        self.model().is_some_and(|model| model.takes_source(raw))
    }

    /// Whether a controller may have this source. It may also have none.
    fn may_follow(&self, raw: u16) -> bool {
        self.model().is_some_and(|model| model.may_follow(raw))
    }

    fn knows_controller(&self, id: u16) -> bool {
        self.model().is_some_and(|model| model.knows_controller(id))
    }

    pub fn source_reading(&self, source: u16) -> Option<i16> {
        let index = usize::from(source);
        match &self.sources {
            _ if index >= FIRST_AMPLIFIER_SOURCE => self
                .amplifier_sources
                .as_ref()?
                .get(index - FIRST_AMPLIFIER_SOURCE)
                .copied()
                .flatten(),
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
        if source == NO_SOURCE {
            return Some(tr(
                "This controller has no temperature source. What its outputs do then is not known.",
            ));
        }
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
                (_, Control::Unknown(id)) if !self.knows_controller(id) => {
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

    /// Whether a controller with this source, if it has one, gets a reading.
    pub fn check_input(&self, source: u16) -> Result<(), String> {
        if source == NO_SOURCE {
            return Ok(());
        }
        let known = match TemperatureSource::from_raw(source) {
            Some(TemperatureSource::Input(_)) => true,
            Some(TemperatureSource::Virtual(_)) => {
                self.sources.is_some() && self.virtual_sources.is_some()
            }
            Some(TemperatureSource::Amplifier(_)) => self.amplifier_sources.is_some(),
            _ => self.sources.is_some(),
        };
        if !known {
            return Err(tr(
                "Update the Coldplate service to change a controller that reads this sensor.",
            ));
        }
        if self.source_reading(source).is_none() {
            return Err(SettingsError::TargetMissing.to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
