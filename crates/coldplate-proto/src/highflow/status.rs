// Parts of this file are derived from aqdctl (https://github.com/detrophy/aqdctl,
// commit 7283d18), Copyright (C) 2026 detrophy, licensed GPL-3.0-or-later.

use std::fmt;

use coldplate_i18n::trn;

use super::{STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN};
use crate::octo::Temperature;

const SERIAL_OFFSET: usize = 0x03;
const FIRMWARE_OFFSET: usize = 0x0D;
const FLOW_OFFSET: usize = 0x51;
const SECOND_FLOW_OFFSET: usize = 0x53;
const INTERNAL_OFFSET: usize = 0x55;
const EXTERNAL_OFFSET: usize = 0x57;
const WATER_QUALITY_OFFSET: usize = 0x59;
const POWER_OFFSET: usize = 0x5B;
const CONDUCTIVITY_OFFSET: usize = 0x5F;
const SUPPLY_OFFSET: usize = 0x61;
const USB_SUPPLY_OFFSET: usize = 0x63;
const VOLUME_OFFSET: usize = 0x65;
const IMPULSES_OFFSET: usize = 0x69;
const SINCE_RESET_OFFSET: usize = 0x6D;
const ALARMS_OFFSET: usize = 0x74;

const ABSENT: u16 = 0x7FFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId { expected: u8, found: u8 },
    TooShort { minimum: usize, found: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::TooShort { minimum, found } => f.write_str(&trn(
                "expected a report of at least {n} byte, found {0}",
                "expected a report of at least {n} bytes, found {0}",
                *minimum,
                &[found],
            )),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Alarms(pub u8);

impl Alarms {
    pub fn flow(self) -> bool {
        self.0 & 0x02 != 0
    }

    pub fn internal(self) -> bool {
        self.0 & 0x04 != 0
    }

    pub fn external(self) -> bool {
        self.0 & 0x08 != 0
    }

    pub fn water_quality(self) -> bool {
        self.0 & 0x10 != 0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub firmware: u16,
    pub flow_decilitres_per_hour: Option<u16>,
    pub second_flow_decilitres_per_hour: Option<u16>,
    pub internal: Option<Temperature>,
    pub external: Option<Temperature>,
    pub water_quality_centipercent: Option<u16>,
    pub power_watts: i16,
    pub conductivity_deci_microsiemens: Option<u16>,
    pub supply_centivolts: Option<u16>,
    pub usb_supply_centivolts: Option<u16>,
    pub volume_litres: u32,
    pub impulses: u32,
    pub since_reset_seconds: u32,
    pub alarms: Alarms,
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
        let reading = |offset: usize| Some(word(offset)).filter(|&raw| raw != ABSENT);
        let temperature = |offset: usize| reading(offset).map(|raw| Temperature(raw as i16));
        let long = |offset: usize| {
            u32::from_be_bytes([
                report[offset],
                report[offset + 1],
                report[offset + 2],
                report[offset + 3],
            ])
        };
        Ok(Self {
            serial: (word(SERIAL_OFFSET), word(SERIAL_OFFSET + 2)),
            firmware: word(FIRMWARE_OFFSET),
            flow_decilitres_per_hour: reading(FLOW_OFFSET),
            second_flow_decilitres_per_hour: reading(SECOND_FLOW_OFFSET),
            internal: temperature(INTERNAL_OFFSET),
            external: temperature(EXTERNAL_OFFSET),
            water_quality_centipercent: reading(WATER_QUALITY_OFFSET),
            power_watts: word(POWER_OFFSET) as i16,
            conductivity_deci_microsiemens: reading(CONDUCTIVITY_OFFSET),
            supply_centivolts: reading(SUPPLY_OFFSET),
            usb_supply_centivolts: reading(USB_SUPPLY_OFFSET),
            volume_litres: long(VOLUME_OFFSET),
            impulses: long(IMPULSES_OFFSET),
            since_reset_seconds: long(SINCE_RESET_OFFSET),
            alarms: Alarms(report[ALARMS_OFFSET]),
        })
    }

    pub fn power(&self) -> Option<i16> {
        self.external.map(|_| self.power_watts)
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
        put(&mut report, 0x51, 1505);
        put(&mut report, 0x55, 2650);
        put(&mut report, 0x57, 0x7FFF);
        if len >= 0x75 {
            report[0x74] = 0x02 | 0x10;
        }
        report
    }

    #[test]
    fn a_164_byte_report_reads_like_the_shortest_one_with_the_alarms_at_0x74() {
        let status = Status::parse(&report(164)).unwrap();
        assert_eq!(status.flow_decilitres_per_hour, Some(1505));
        assert_eq!(status.internal, Some(Temperature(2650)));
        assert_eq!(status.external, None);
        assert!(status.alarms.flow() && status.alarms.water_quality());
        assert!(!status.alarms.internal() && !status.alarms.external());
        assert_eq!(Status::parse(&report(164)), Status::parse(&report(0x75)));
    }

    #[test]
    fn a_report_that_ends_before_the_alarms_is_refused() {
        assert_eq!(
            Status::parse(&report(0x74)),
            Err(ParseError::TooShort {
                minimum: 0x75,
                found: 0x74
            })
        );
    }
}
