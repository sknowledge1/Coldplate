// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

use super::{STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN};
use crate::octo::{ParseError, Temperature};

pub const TEMP_SENSOR_COUNT: usize = 4;
pub const SOFTWARE_SENSOR_COUNT: usize = 16;

const SERIAL_OFFSET: usize = 0x03;
const FIRMWARE_OFFSET: usize = 0x0D;
const TEMP_SENSORS_OFFSET: usize = 0x32;
const SOFTWARE_SENSORS_OFFSET: usize = 0x3A;
const SENSOR_ABSENT: i16 = 0x7FFF;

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
            (raw != SENSOR_ABSENT).then_some(Temperature(raw))
        };
        Ok(Self {
            serial: (word(SERIAL_OFFSET), word(SERIAL_OFFSET + 2)),
            firmware: word(FIRMWARE_OFFSET),
            temperatures: std::array::from_fn(|n| sensor(TEMP_SENSORS_OFFSET + 2 * n)),
            software_sensors: std::array::from_fn(|n| sensor(SOFTWARE_SENSORS_OFFSET + 2 * n)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(len: usize) -> Vec<u8> {
        let mut report = vec![0; len];
        report[0] = STATUS_REPORT_ID;
        report[0x32..0x34].copy_from_slice(&2512u16.to_be_bytes());
        report[0x34..0x36].copy_from_slice(&0x7FFFu16.to_be_bytes());
        if len >= 0x5A {
            report[0x58..0x5A].copy_from_slice(&3000u16.to_be_bytes());
        }
        report
    }

    #[test]
    fn a_full_report_reads_like_the_shortest_one() {
        let status = Status::parse(&report(0xB6)).unwrap();
        assert_eq!(status.temperatures[0], Some(Temperature(2512)));
        assert_eq!(status.temperatures[1], None);
        assert_eq!(status.software_sensors[15], Some(Temperature(3000)));
        assert_eq!(Status::parse(&report(0xB6)), Status::parse(&report(0x5A)));
    }

    #[test]
    fn a_report_that_ends_before_software_sensor_16_is_refused() {
        assert_eq!(
            Status::parse(&report(0x59)),
            Err(ParseError::TooShort {
                minimum: 0x5A,
                found: 0x59
            })
        );
    }
}
