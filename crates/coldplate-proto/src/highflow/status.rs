// Parts of this file are derived from aqdctl (https://github.com/detrophy/aqdctl,
// commit 7283d18), Copyright (C) 2026 detrophy, licensed GPL-3.0-or-later.

use std::fmt;

use super::{STATUS_REPORT_ID, STATUS_REPORT_LEN};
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

const ABSENT: u16 = 0x7FFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId { expected: u8, found: u8 },
    WrongLength { expected: usize, found: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::WrongLength { expected, found } => {
                write!(f, "expected a report of {expected} bytes, found {found}")
            }
        }
    }
}

impl std::error::Error for ParseError {}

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
        })
    }

    pub fn power(&self) -> Option<i16> {
        self.external.map(|_| self.power_watts)
    }
}
