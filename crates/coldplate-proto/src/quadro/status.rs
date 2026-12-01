// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

use super::{
    Fan, ParseError, STATUS_REPORT_ID, STATUS_REPORT_LEN, SoftwareSensor, Temperature,
    TemperatureSensor,
};

const FIRMWARE_OFFSET: usize = 0x0D;
const TEMP_SENSORS_OFFSET: usize = 0x34;
const SOFTWARE_SENSORS_OFFSET: usize = 0x3C;
const FLOW_OFFSET: usize = 0x6E;
const FANS_OFFSET: usize = 0x70;
const FAN_LEN: usize = 13;

const SENSOR_ABSENT: i16 = 0x7FFF;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FanStatus {
    pub power_centipercent: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
    pub rpm: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub firmware: u16,
    pub flow_decilitres_per_hour: u16,
    pub temperatures: [Option<Temperature>; TemperatureSensor::COUNT],
    pub software_sensors: [Option<Temperature>; SoftwareSensor::COUNT],
    pub fans: [FanStatus; Fan::COUNT],
}

impl Status {
    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        if report.len() != STATUS_REPORT_LEN {
            return Err(ParseError::WrongLength {
                expected: STATUS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != STATUS_REPORT_ID {
            return Err(ParseError::WrongReportId {
                expected: STATUS_REPORT_ID,
                found: report[0],
            });
        }
        let u16_at = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let sensor = |offset: usize| {
            let raw = u16_at(offset) as i16;
            (raw != SENSOR_ABSENT).then_some(Temperature(raw))
        };
        let mut status = Self {
            firmware: u16_at(FIRMWARE_OFFSET),
            flow_decilitres_per_hour: u16_at(FLOW_OFFSET),
            ..Self::default()
        };
        for (index, slot) in status.temperatures.iter_mut().enumerate() {
            *slot = sensor(TEMP_SENSORS_OFFSET + 2 * index);
        }
        for (index, slot) in status.software_sensors.iter_mut().enumerate() {
            *slot = sensor(SOFTWARE_SENSORS_OFFSET + 2 * index);
        }
        for (index, fan) in status.fans.iter_mut().enumerate() {
            let base = FANS_OFFSET + FAN_LEN * index;
            *fan = FanStatus {
                power_centipercent: u16_at(base),
                voltage_centivolts: u16_at(base + 2),
                current_milliamps: u16_at(base + 4),
                power_centiwatts: u16_at(base + 6),
                rpm: u16_at(base + 8),
            };
        }
        Ok(status)
    }
}
