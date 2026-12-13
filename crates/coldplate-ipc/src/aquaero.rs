use coldplate_proto::aquaero::{
    Controller, Controls, Model, OUTPUT_COUNT, OutputMode, STRUCTURE_VERSION, Settings,
    SettingsError, TemperatureSource,
};
use coldplate_proto::versions::FIRST_RUNNING;
use serde::{Deserialize, Serialize};

use crate::AquaeroStatus;
use crate::i18n::{tr, trf};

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
    pub previous_preset: Option<PresetChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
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

pub fn parse_preset(input: &str) -> Result<u16, String> {
    let invalid = || tr("Enter a power from 0.01 to 100 % with at most two decimal places.");
    let input = input.trim();
    let (whole, fraction) = match input.split_once(['.', ',']) {
        Some((_, "")) => return Err(invalid()),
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
        return Err(invalid());
    }
    let value = format!("{whole}{fraction:0<2}")
        .parse::<u16>()
        .map_err(|_| invalid())?;
    (1..=10_000)
        .contains(&value)
        .then_some(value)
        .ok_or_else(invalid)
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Curve {
    pub source: u16,
    pub start: Option<i16>,
    pub points: [Point; 16],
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
        Ok(Self {
            status,
            outputs,
            controllers: Some(Box::new(Controllers::from(controls))),
            writable: false,
            previous: None,
            previous_preset: None,
            revision: None,
        })
    }

    pub fn preset_output(&self, preset: u16) -> Result<u8, String> {
        check_status(self.status)?;
        if !self.writable {
            return Err(tr("Coldplate can only read these aquaero settings."));
        }
        let assignments = || SettingsError::UnknownAssignment.to_string();
        let bank = self.controllers.as_ref().ok_or_else(assignments)?;
        let bus = bank.aquabus.as_ref().ok_or_else(assignments)?;
        let Some(&value) = usize::from(preset)
            .checked_sub(1)
            .and_then(|i| bank.presets.get(i))
        else {
            return Err(tr("Choose an aquaero preset from 1 to 32."));
        };
        let mut selected = None;
        for (index, control) in self
            .outputs
            .iter()
            .map(|o| o.control)
            .chain(*bus)
            .enumerate()
        {
            match control {
                Control::Unknown(_) => return Err(assignments()),
                Control::Preset { number, hundredths } if number == preset => {
                    if index >= OUTPUT_COUNT || selected.is_some() || value != hundredths {
                        return Err(SettingsError::PresetAssignment.to_string());
                    }
                    selected = Some(index);
                }
                _ => {}
            }
        }
        let Some(index) = selected else {
            return Err(tr("No fan assigned"));
        };
        let fan = self.outputs[index];
        if fan.mode == Mode::Speed
            || self.outputs.iter().enumerate().any(|(i, o)| match o.mode {
                Mode::Pwm => {
                    Model::from_hardware(self.status.hardware).is_none_or(|m| !m.can_pwm(i))
                }
                Mode::Unknown(_) => true,
                _ => false,
            })
        {
            return Err(SettingsError::PresetMode.to_string());
        }
        if fan.min_power >= fan.max_power || fan.max_power > 10_000 {
            return Err(SettingsError::PresetLimits.to_string());
        }
        if !(1..=10_000).contains(&value) {
            return Err(SettingsError::PresetValue.to_string());
        }
        Ok((index + 1) as u8)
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
