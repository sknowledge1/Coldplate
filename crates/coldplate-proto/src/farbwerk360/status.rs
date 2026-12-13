// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

use super::{STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN};
use crate::octo::{ParseError, Temperature};

pub const TEMP_SENSOR_COUNT: usize = super::TemperatureSensor::COUNT;
pub const SOFTWARE_SENSOR_COUNT: usize = 16;

const SERIAL_OFFSET: usize = 0x03;
const FIRMWARE_OFFSET: usize = 0x0D;
const TEMP_SENSORS_OFFSET: usize = 0x32;
const SOFTWARE_SENSORS_OFFSET: usize = 0x3A;
const SENSOR_ABSENT: [i16; 2] = [0x7FFF, i16::MIN];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub firmware: u16,
    pub temperatures: [Option<Temperature>; TEMP_SENSOR_COUNT],
    pub software_sensors: [Option<Temperature>; SOFTWARE_SENSOR_COUNT],
}

impl Status {
    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        if report.len() < STATUS_REPORT_MIN_LEN {
            return Err(ParseError::TooShort {
                minimum: STATUS_REPORT_MIN_LEN,
                found: report.len(),
            });
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(ParseError::WrongReportId {
                expected: STATUS_REPORT_ID,
                found: report[0],
            });
        }
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let sensor = |offset: usize| {
            let raw = word(offset) as i16;
            (!SENSOR_ABSENT.contains(&raw)).then_some(Temperature(raw))
        };
        Ok(Self {
            serial: (word(SERIAL_OFFSET), word(SERIAL_OFFSET + 2)),
            firmware: word(FIRMWARE_OFFSET),
            temperatures: std::array::from_fn(|n| sensor(TEMP_SENSORS_OFFSET + 2 * n)),
            software_sensors: std::array::from_fn(|n| sensor(SOFTWARE_SENSORS_OFFSET + 2 * n)),
        })
    }
}
