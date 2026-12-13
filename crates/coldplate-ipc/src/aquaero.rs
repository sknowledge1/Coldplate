use coldplate_proto::aquaero::{
    Controller, Controls, Model, OUTPUT_COUNT, OutputMode, STRUCTURE_VERSION, Settings,
    TemperatureSource,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controllers {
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
            let control = match row.controller {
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
                Controller::Unknown => Control::Unknown(row.id),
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
                control,
            }
        });
        Ok(Self {
            status,
            outputs,
            controllers: Some(Box::new(Controllers::from(controls))),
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
