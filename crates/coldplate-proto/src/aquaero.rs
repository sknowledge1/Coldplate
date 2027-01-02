pub use crate::catalogue::aquaero::{
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID,
    STATUS_REPORT_MIN_LEN as STATUS_MIN_LEN, USB_PRODUCT_ID,
};

mod aquabus;
mod controllers;
mod errors;
mod fans;
mod moves;
mod names;
mod readings;
mod sensors;
mod setting;
mod software;
mod source;
mod start;
mod system;

pub use aquabus::{AQUABUS_FAN_COUNT, BusFan, Group};
pub use moves::{is_curve, is_preset, movable};
pub use names::{
    LONGEST_STORED_NAME, NAME_BLOCKS, NAME_PAGES, NAME_REPORT_LEN, NAMES_REPORT_ID, NameError,
    NamePages, NamePlace, StoredName, StoredNames, names_request,
};
pub use start::START_LIMITS;

pub use crate::devices::USB_VENDOR_ID;

use controllers::CurveFans;
pub use controllers::{Controller, Curve, Point, Target, shared_controllers};
pub use errors::SettingsError;
pub use fans::{OutputControl, OutputMode};
pub use readings::{FanReading, PumpReading, Readings};
use sensors::{LedController, VirtualSensor};
pub use sensors::{
    Software, SoftwareUsers, SoftwareValues, TemperatureSource, software_sensor_report,
    takes_software_sensors,
};
pub use setting::Setting;
pub use system::{
    LedColour, Model, SoftwareLimits, Status, check_commands, check_writable, described_length,
    load_profile, save_profile, set_clock,
};

pub const USB_INTERFACE: u8 = 2;

pub const COMMAND_REPORT_ID: u8 = 0x06;
pub const COMMAND_REPORT_LEN: usize = 7;
pub const SAVE_SETTINGS: [u8; COMMAND_REPORT_LEN] = [COMMAND_REPORT_ID, 0, 2, 0, 0, 0, 0];
pub const PROFILE_COUNT: u8 = 4;
pub const SOFTWARE_REPORT_ID: u8 = 0x07;
pub const SOFTWARE_REPORT_LEN: usize = 17;

const STRUCTURE_OFFSET: usize = 0x05;
pub const FIRMWARE_OFFSET: usize = 0x0B;
const HARDWARE_OFFSET: usize = 0x0F;
pub const STRUCTURE_VERSION: u16 = 1200;
const HARDWARE_AQUAERO_5: u16 = 5600;
const HARDWARE_AQUAERO_6: u16 = 6000;
pub const READINGS_STATUS_LENS: [usize; 2] = [871, 903];
const LONG_STATUS_FIRMWARE: u16 = 2100;
pub const TEMPERATURE_COUNT: usize = 8;
pub const SOFTWARE_SENSOR_COUNT: usize = 8;
pub const VIRTUAL_SENSOR_COUNT: usize = 4;
pub const AQUABUS_SENSOR_COUNT: usize = 16;
pub const AMPLIFIER_COUNT: usize = 12;
pub const FLOW_COUNT: usize = 14;
pub const FAN_COUNT: usize = 12;
pub const PUMP_COUNT: usize = 6;
pub const SOURCE_COUNT: usize = 0x30;
pub const FIRST_AMPLIFIER_SOURCE: usize = 0x2C;
const TEMPERATURE_START: usize = 0x65;
const EXPANSION_TEMPERATURE_START: usize = 0x75;
const SOFTWARE_SENSOR_START: usize = 0x85;
const VIRTUAL_SENSOR_START: usize = 0x95;
const AQUABUS_SENSOR_START: usize = 0x9D;
const AMPLIFIER_START: usize = 0xBD;
const FLOW_START: usize = 0xF9;
const FAN_RECORD_START: usize = 0x167;
const FAN_RECORD_LEN: usize = 12;
const PUMP_RECORD_START: usize = 0x1F7;
const PUMP_RECORD_LEN: usize = 8;
const PUMP_OFFLINE: u16 = 0x02FF;
const LED_CHANNEL_START: usize = 0x23F;
const RELAY_OFFSET: usize = 0x245;
const PROFILE_OFFSET: usize = 0x38;
const ALARM_OFFSET: usize = 0x37;
const POWER_OUTPUT_START: usize = 0x247;
const NO_PUMP_VALUE: u16 = 0xFFFF;
const NO_SENSOR: u16 = 0x7FFF;
const NO_FAN: u16 = 0xFFFF;

pub const OUTPUT_COUNT: usize = 4;
pub const TARGET_MIN: i16 = 100;
pub const TARGET_MAX: i16 = 8000;

const OUTPUT_MODE_OFFSETS: [usize; OUTPUT_COUNT] = [539, 559, 579, 599];
const MODE_POWER: u8 = 0x00;
const MODE_SPEED: u8 = 0x01;
const MODE_PWM: u8 = 0x02;
pub const FLAG_HOLD_MINIMUM_POWER: u8 = 0x01;
pub const FLAG_FUSE: u8 = 0x02;
pub const FLAG_START_BOOST: u8 = 0x04;

const SETTINGS_STRUCTURE_OFFSET: usize = 0x01;
const SETTINGS_OPEN_BYTES: std::ops::RangeInclusive<usize> = 0x03..=0x06;
const SOFTWARE_SETTINGS_START: usize = 0x177;
const SOFTWARE_SETTINGS_LEN: usize = 5;
const VIRTUAL_SETTINGS_START: usize = 0x15B;
const VIRTUAL_SETTINGS_LEN: usize = 7;
const LED_SETTINGS_START: usize = 0x72C;
const LED_MODE_OFFSET: usize = 6;
pub const NO_SOURCE: u16 = 0xFFFF;
const FAN_BLOCK_START: usize = 0x20C;
const FAN_BLOCK_LEN: usize = 20;
const MIN_POWER_OFFSET: usize = 0x04;
const MAX_POWER_OFFSET: usize = 0x06;
const CONTROLLER_OFFSET: usize = 0x10;
const TWO_POINT_START: usize = 0x4FC;
const TWO_POINT_LEN: usize = 6;
const PRESET_START: usize = 0x55C;
const PID_START: usize = 0x59C;
const PID_LEN: usize = 16;
const CURVE_START: usize = 0x61C;
const CURVE_LEN: usize = 68;
const CURVE_TEMPERATURE_OFFSET: usize = 4;
const CURVE_POWER_OFFSET: usize = 36;
const POINT_GAP: i16 = 40;
pub const CONTROLLER_PID: u16 = 0x40;
pub const CONTROLLER_TWO_POINT: u16 = 0x48;
pub const CONTROLLER_CURVE: u16 = 0x58;
pub const CONTROLLER_PRESET: u16 = 0x5C;
pub const CONTROLLER_END: u16 = 0x7C;
const CONTROLLER_LED_1: std::ops::RangeInclusive<u16> = 0x7C..=0x7E;
pub const CONTROLLER_NONE: u16 = 0xFFFF;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

impl Settings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        if report.len() != SETTINGS_REPORT_LEN {
            return Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != SETTINGS_REPORT_ID {
            return Err(SettingsError::WrongReportId {
                expected: SETTINGS_REPORT_ID,
                found: report[0],
            });
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn open_bytes(&self) -> &[u8] {
        &self.report[SETTINGS_OPEN_BYTES]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Controls {
    pub outputs: [OutputControl; OUTPUT_COUNT],
    pub aquabus: [Controller; 8],
    pub curves: [Curve; 4],
    pub targets: [Target; 8],
    pub two_point: [u16; 16],
    pub presets: [u16; 32],
    pub software: [Software; SOFTWARE_SENSOR_COUNT],
    virtual_sensors: [VirtualSensor; VIRTUAL_SENSOR_COUNT],
    led: LedController,
}

impl Settings {
    fn word(&self, offset: usize) -> u16 {
        u16::from_be_bytes([self.report[offset], self.report[offset + 1]])
    }

    pub fn controls(&self) -> Option<Controls> {
        if self.word(SETTINGS_STRUCTURE_OFFSET) != STRUCTURE_VERSION {
            return None;
        }
        let temperature = |at| {
            let word = self.word(at);
            (word != NO_SENSOR).then_some(word as i16)
        };
        let curves = std::array::from_fn(|n| {
            let block = CURVE_START + n * CURVE_LEN;
            Curve {
                source: self.word(block),
                start: temperature(block + 2),
                points: std::array::from_fn(|i| Point {
                    temperature: temperature(block + CURVE_TEMPERATURE_OFFSET + 2 * i),
                    power: self.word(block + CURVE_POWER_OFFSET + 2 * i),
                }),
            }
        });
        let targets = std::array::from_fn(|n| {
            let block = PID_START + n * PID_LEN;
            Target {
                source: self.word(block),
                target: temperature(block + 2),
            }
        });
        let two_point = std::array::from_fn(|n| self.word(TWO_POINT_START + n * TWO_POINT_LEN));
        let presets = std::array::from_fn(|n| self.word(PRESET_START + 2 * n));
        let software = std::array::from_fn(|n| {
            let block = SOFTWARE_SETTINGS_START + n * SOFTWARE_SETTINGS_LEN;
            Software {
                state: self.report[block],
                fallback: temperature(block + 1),
                timeout: self.word(block + 3),
            }
        });
        let fan_block = |index: usize| FAN_BLOCK_START + index * FAN_BLOCK_LEN;
        let controller = |id: u16| match id {
            CONTROLLER_PID..CONTROLLER_TWO_POINT => {
                let slot = id - CONTROLLER_PID;
                let pid = targets[usize::from(slot)];
                Controller::Pid {
                    number: slot + 1,
                    source: pid.source,
                    target: pid.target,
                }
            }
            CONTROLLER_TWO_POINT..CONTROLLER_CURVE => {
                let slot = id - CONTROLLER_TWO_POINT;
                Controller::TwoPoint {
                    number: slot + 1,
                    source: two_point[usize::from(slot)],
                }
            }
            CONTROLLER_CURVE..CONTROLLER_PRESET => {
                let slot = id - CONTROLLER_CURVE;
                let curve = &curves[usize::from(slot)];
                Controller::Curve {
                    number: slot + 1,
                    source: curve.source,
                    start: curve.start,
                }
            }
            CONTROLLER_PRESET..CONTROLLER_END => {
                let slot = id - CONTROLLER_PRESET;
                Controller::Preset {
                    number: slot + 1,
                    hundredths: presets[usize::from(slot)],
                }
            }
            CONTROLLER_NONE => Controller::None,
            _ => Controller::Unknown(id),
        };
        let outputs = std::array::from_fn(|index| {
            let block = fan_block(index);
            let id = self.word(block + CONTROLLER_OFFSET);
            OutputControl {
                min_rpm: self.word(block),
                max_rpm: self.word(block + 2),
                boost_power: self.word(block + 8),
                boost_seconds: self.word(block + 10),
                fuse_ma: self.word(block + 18),
                min_power: self.word(block + MIN_POWER_OFFSET),
                max_power: self.word(block + MAX_POWER_OFFSET),
                id,
                controller: controller(id),
            }
        });
        let aquabus = std::array::from_fn(|index| {
            let block = fan_block(OUTPUT_COUNT + index);
            controller(self.word(block + CONTROLLER_OFFSET))
        });
        let virtual_sensors = std::array::from_fn(|n| {
            let block = VIRTUAL_SETTINGS_START + n * VIRTUAL_SETTINGS_LEN;
            VirtualSensor {
                sources: std::array::from_fn(|i| self.word(block + 2 * i)),
            }
        });
        Some(Controls {
            outputs,
            aquabus,
            curves,
            targets,
            two_point,
            presets,
            software,
            virtual_sensors,
            led: LedController {
                source: self.word(LED_SETTINGS_START),
                mode: self.report[LED_SETTINGS_START + LED_MODE_OFFSET],
            },
        })
    }
}

#[cfg(test)]
mod tests;
