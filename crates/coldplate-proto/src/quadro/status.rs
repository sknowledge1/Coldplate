// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

use super::{Fan, ParseError, STATUS_REPORT_ID, SoftwareSensor, Temperature, TemperatureSensor};

const FIRMWARE_OFFSET: usize = 0x0D;
const TEMP_SENSORS_OFFSET: usize = 0x34;
const SOFTWARE_SENSORS_OFFSET: usize = 0x3C;
const SUPPLY_VOLTAGE_OFFSET: usize = 0x6C;
const FLOW_OFFSET: usize = 0x6E;
const FANS_OFFSET: usize = 0x70;
const FAN_LEN: usize = 13;
const FAN_RPM: usize = 8;
const CONTROLLERS_OFFSET: usize = 0xA4;
const CONTROLLER_LEN: usize = 8;
const CONTROLLER_OUTPUT: usize = 6;
const PROFILE_OFFSET: usize = 0xDB;

pub const STATUS_REPORT_MIN_LEN: usize = FANS_OFFSET + FAN_LEN * (Fan::COUNT - 1) + FAN_RPM + 2;

const SENSOR_ABSENT: i16 = 0x7FFF;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FanStatus {
    pub power_centipercent: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
    pub rpm: u16,
    pub controller_centipercent: Option<u16>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub firmware: u16,
    pub supply_centivolts: u16,
    pub flow_decilitres_per_hour: u16,
    pub temperatures: [Option<Temperature>; TemperatureSensor::COUNT],
    pub software_sensors: [Option<Temperature>; SoftwareSensor::COUNT],
    pub fans: [FanStatus; Fan::COUNT],
    pub profile: Option<u8>,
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
        let u16_at = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let sensor = |offset: usize| {
            let raw = u16_at(offset) as i16;
            (raw != SENSOR_ABSENT).then_some(Temperature(raw))
        };
        let mut status = Self {
            firmware: u16_at(FIRMWARE_OFFSET),
            supply_centivolts: u16_at(SUPPLY_VOLTAGE_OFFSET),
            flow_decilitres_per_hour: u16_at(FLOW_OFFSET),
            profile: report.get(PROFILE_OFFSET).copied(),
            ..Self::default()
        };
        for (index, slot) in status.temperatures.iter_mut().enumerate() {
            *slot = sensor(TEMP_SENSORS_OFFSET + 2 * index);
        }
        for (index, slot) in status.software_sensors.iter_mut().enumerate() {
            *slot = sensor(SOFTWARE_SENSORS_OFFSET + 2 * index);
        }
        let has_controllers = report.len() >= CONTROLLERS_OFFSET + CONTROLLER_LEN * Fan::COUNT;
        for (index, fan) in status.fans.iter_mut().enumerate() {
            let base = FANS_OFFSET + FAN_LEN * index;
            let controller = CONTROLLERS_OFFSET + CONTROLLER_LEN * index;
            *fan = FanStatus {
                power_centipercent: u16_at(base),
                voltage_centivolts: u16_at(base + 2),
                current_milliamps: u16_at(base + 4),
                power_centiwatts: u16_at(base + 6),
                rpm: u16_at(base + FAN_RPM),
                controller_centipercent: has_controllers
                    .then(|| u16_at(controller + CONTROLLER_OUTPUT)),
            };
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(report: &mut [u8], offset: usize, value: u16) {
        report[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn report(len: usize) -> Vec<u8> {
        let mut report = vec![0; len];
        report[0] = STATUS_REPORT_ID;
        put(&mut report, 0x34, 2512);
        put(&mut report, 0x36, 0x7FFF);
        put(&mut report, 0x70 + 8, 900);
        if len >= 161 {
            put(&mut report, 0x70 + 3 * 13 + 8, 1234);
        }
        if len >= 0xC4 {
            put(&mut report, 0xA4 + 6, 5000);
            put(&mut report, 0xA4 + 3 * 8 + 6, 7500);
        }
        if len > 0xDB {
            report[0xDB] = 2;
        }
        report
    }

    #[test]
    fn a_220_byte_report_gives_the_fans_the_controllers_and_the_profile() {
        let status = Status::parse(&report(220)).unwrap();
        assert_eq!(status.temperatures[0], Some(Temperature(2512)));
        assert_eq!(status.temperatures[1], None);
        assert_eq!((status.fans[0].rpm, status.fans[3].rpm), (900, 1234));
        assert_eq!(status.fans[0].controller_centipercent, Some(5000));
        assert_eq!(status.fans[3].controller_centipercent, Some(7500));
        assert_eq!(status.profile, Some(2));
    }

    #[test]
    fn a_188_byte_report_gives_the_fans_without_the_controllers_or_the_profile() {
        let status = Status::parse(&report(188)).unwrap();
        assert_eq!((status.fans[0].rpm, status.fans[3].rpm), (900, 1234));
        assert!(
            status
                .fans
                .iter()
                .all(|fan| fan.controller_centipercent.is_none())
        );
        assert_eq!(status.profile, None);
    }

    #[test]
    fn a_report_ends_after_fan_4_rpm_at_the_shortest() {
        assert_eq!(STATUS_REPORT_MIN_LEN, 161);
        assert_eq!(Status::parse(&report(161)).unwrap().fans[3].rpm, 1234);
        assert_eq!(
            Status::parse(&report(160)),
            Err(ParseError::TooShort {
                minimum: 161,
                found: 160
            })
        );
    }
}
