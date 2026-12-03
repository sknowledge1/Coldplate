// Parts of this file are derived from open-aqua (https://github.com/lamba92/open-aqua,
// commit ac7ca99), Copyright Lamberto Basti, licensed under the Apache License 2.0.

use std::fmt;

use coldplate_i18n::trn;

use crate::checksum::report_checksum_is_valid;

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf00e;

pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_MIN_LEN: usize = 118;

pub const SETTINGS_REPORT_ID: u8 = 0x03;
pub const SETTINGS_REPORT_LEN: usize = 809;

pub const SOFTWARE_SENSOR_COUNT: usize = 8;
pub const CURVE_POINTS: usize = 16;

const FIRMWARE_OFFSET: usize = 0x0D;
const SUPPLY_12V_OFFSET: usize = 0x37;
const SUPPLY_5V_OFFSET: usize = 0x39;
const SOFTWARE_SENSORS_OFFSET: usize = 0x3F;
const COOLANT_OFFSET: usize = 0x57;
const FLOW_OFFSET: usize = 0x59;
const FLOW_ABSENT: u16 = 0x7FFF;
const SENSOR_ABSENT: [i16; 2] = [0x7FFF, i16::MIN];

const CHANNEL_POWER: usize = 0;
const CHANNEL_VOLTAGE: usize = 2;
const CHANNEL_CURRENT: usize = 4;
const CHANNEL_WATTS: usize = 6;
const CHANNEL_RPM: usize = 8;

const COOLANT_CORRECTION_OFFSET: usize = 0x2D;

const SETUP_FLAGS: usize = 0;
const SETUP_MINIMUM: usize = 1;
const SETUP_MAXIMUM: usize = 3;
const SETUP_FALLBACK: usize = 5;
const SETUP_CHART_RPM: usize = 7;
const FLAG_HOLD_MINIMUM: u8 = 0x01;
const FLAG_START_BOOST: u8 = 0x02;

const CONTROL_MODE: usize = 0x00;
const CONTROL_POWER: usize = 0x01;
const CONTROL_SOURCE: usize = 0x03;
const CONTROL_TARGET: usize = 0x05;
const CONTROL_CURVE_START: usize = 0x13;
const CONTROL_CURVE_TEMPERATURES: usize = 0x15;
const CONTROL_CURVE_POWERS: usize = 0x35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Pump,
    Fan,
}

impl Channel {
    pub const ALL: [Self; 2] = [Self::Pump, Self::Fan];

    pub fn key(self) -> &'static str {
        match self {
            Self::Pump => "pump",
            Self::Fan => "fan",
        }
    }

    fn status_offset(self) -> usize {
        match self {
            Self::Pump => 0x6C,
            Self::Fan => 0x5F,
        }
    }

    fn setup_offset(self) -> usize {
        match self {
            Self::Pump => 0x38,
            Self::Fan => 0x2F,
        }
    }

    fn control_offset(self) -> usize {
        match self {
            Self::Pump => 0x96,
            Self::Fan => 0x41,
        }
    }

    pub fn has_flags(self) -> bool {
        self == Self::Fan
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportError {
    WrongReportId { expected: u8, found: u8 },
    WrongLength { expected: usize, found: usize },
    TooShort { minimum: usize, found: usize },
    WrongChecksum,
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::WrongLength { expected, found } => {
                write!(f, "expected a report of {expected} bytes, found {found}")
            }
            Self::TooShort { minimum, found } => f.write_str(&trn(
                "expected a report of at least {n} byte, found {0}",
                "expected a report of at least {n} bytes, found {0}",
                *minimum,
                &[found],
            )),
            Self::WrongChecksum => f.write_str("the settings report has a wrong checksum"),
        }
    }
}

impl std::error::Error for ReportError {}

fn check_report(report: &[u8], id: u8, len: usize) -> Result<(), ReportError> {
    if report.len() != len {
        return Err(ReportError::WrongLength {
            expected: len,
            found: report.len(),
        });
    }
    check_id(report, id)
}

fn check_status(report: &[u8]) -> Result<(), ReportError> {
    if report.len() < STATUS_REPORT_MIN_LEN {
        return Err(ReportError::TooShort {
            minimum: STATUS_REPORT_MIN_LEN,
            found: report.len(),
        });
    }
    check_id(report, STATUS_REPORT_ID)
}

fn check_id(report: &[u8], id: u8) -> Result<(), ReportError> {
    if report[0] != id {
        return Err(ReportError::WrongReportId {
            expected: id,
            found: report[0],
        });
    }
    Ok(())
}

fn u16_at(report: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([report[offset], report[offset + 1]])
}

fn i16_at(report: &[u8], offset: usize) -> i16 {
    i16::from_be_bytes([report[offset], report[offset + 1]])
}

fn temperature_at(report: &[u8], offset: usize) -> Option<i16> {
    let raw = i16_at(report, offset);
    (!SENSOR_ABSENT.contains(&raw)).then_some(raw)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelStatus {
    pub power_centipercent: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
    pub rpm: u16,
}

impl ChannelStatus {
    fn parse(report: &[u8], base: usize) -> Self {
        Self {
            power_centipercent: u16_at(report, base + CHANNEL_POWER),
            voltage_centivolts: u16_at(report, base + CHANNEL_VOLTAGE),
            current_milliamps: u16_at(report, base + CHANNEL_CURRENT),
            power_centiwatts: u16_at(report, base + CHANNEL_WATTS),
            rpm: u16_at(report, base + CHANNEL_RPM),
        }
    }

    pub fn power_percent(&self) -> f32 {
        f32::from(self.power_centipercent) / 100.0
    }

    pub fn volts(&self) -> f32 {
        f32::from(self.voltage_centivolts) / 100.0
    }

    pub fn amps(&self) -> f32 {
        f32::from(self.current_milliamps) / 1000.0
    }

    pub fn watts(&self) -> f32 {
        f32::from(self.power_centiwatts) / 100.0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub firmware: u16,
    pub supply_12v_centivolts: u16,
    pub supply_5v_centivolts: u16,
    pub coolant_centidegrees: Option<i16>,
    pub flow_decilitres_per_hour: Option<u16>,
    pub software_sensors: [Option<i16>; SOFTWARE_SENSOR_COUNT],
    pub pump: ChannelStatus,
    pub fan: ChannelStatus,
}

impl Status {
    pub fn parse(report: &[u8]) -> Result<Self, ReportError> {
        check_status(report)?;
        Ok(Self {
            firmware: u16_at(report, FIRMWARE_OFFSET),
            supply_12v_centivolts: u16_at(report, SUPPLY_12V_OFFSET),
            supply_5v_centivolts: u16_at(report, SUPPLY_5V_OFFSET),
            coolant_centidegrees: temperature_at(report, COOLANT_OFFSET),
            flow_decilitres_per_hour: Some(u16_at(report, FLOW_OFFSET))
                .filter(|&raw| raw != FLOW_ABSENT),
            software_sensors: std::array::from_fn(|n| {
                temperature_at(report, SOFTWARE_SENSORS_OFFSET + 2 * n)
            }),
            pump: ChannelStatus::parse(report, Channel::Pump.status_offset()),
            fan: ChannelStatus::parse(report, Channel::Fan.status_offset()),
        })
    }

    pub fn channel(&self, channel: Channel) -> &ChannelStatus {
        match channel {
            Channel::Pump => &self.pump,
            Channel::Fan => &self.fan,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setup {
    pub hold_minimum: Option<bool>,
    pub start_boost: Option<bool>,
    pub minimum_centipercent: u16,
    pub maximum_centipercent: u16,
    pub fallback_centipercent: u16,
    pub chart_maximum_rpm: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    PowerPreset,
    TargetTemperature,
    Curve,
    Other(u8),
}

impl Mode {
    fn from_byte(byte: u8) -> Self {
        match byte {
            0 => Self::PowerPreset,
            1 => Self::TargetTemperature,
            2 => Self::Curve,
            other => Self::Other(other),
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PowerPreset => f.write_str("power-preset"),
            Self::TargetTemperature => f.write_str("target-temperature"),
            Self::Curve => f.write_str("curve"),
            Self::Other(byte) => write!(f, "{byte}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source(pub u16);

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => f.write_str("coolant"),
            n @ 1..=8 => write!(f, "soft{n}"),
            0xFFFF => f.write_str("none"),
            other => write!(f, "{other}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurvePoint {
    pub centidegrees: i16,
    pub centipercent: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control {
    pub mode: Mode,
    pub power_centipercent: u16,
    pub source: Source,
    pub target_centidegrees: i16,
    pub curve_start_centidegrees: i16,
    pub curve: [CurvePoint; CURVE_POINTS],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

impl Settings {
    pub fn from_report(report: &[u8]) -> Result<Self, ReportError> {
        check_report(report, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN)?;
        if !report_checksum_is_valid(report) {
            return Err(ReportError::WrongChecksum);
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn coolant_correction_centidegrees(&self) -> i16 {
        i16_at(&self.report, COOLANT_CORRECTION_OFFSET)
    }

    pub fn setup(&self, channel: Channel) -> Setup {
        let base = channel.setup_offset();
        let flags = channel
            .has_flags()
            .then_some(self.report[base + SETUP_FLAGS]);
        Setup {
            hold_minimum: flags.map(|flags| flags & FLAG_HOLD_MINIMUM != 0),
            start_boost: flags.map(|flags| flags & FLAG_START_BOOST != 0),
            minimum_centipercent: u16_at(&self.report, base + SETUP_MINIMUM),
            maximum_centipercent: u16_at(&self.report, base + SETUP_MAXIMUM),
            fallback_centipercent: u16_at(&self.report, base + SETUP_FALLBACK),
            chart_maximum_rpm: u16_at(&self.report, base + SETUP_CHART_RPM),
        }
    }

    pub fn control(&self, channel: Channel) -> Control {
        let base = channel.control_offset();
        let report = &self.report;
        Control {
            mode: Mode::from_byte(report[base + CONTROL_MODE]),
            power_centipercent: u16_at(report, base + CONTROL_POWER),
            source: Source(u16_at(report, base + CONTROL_SOURCE)),
            target_centidegrees: i16_at(report, base + CONTROL_TARGET),
            curve_start_centidegrees: i16_at(report, base + CONTROL_CURVE_START),
            curve: std::array::from_fn(|i| CurvePoint {
                centidegrees: i16_at(report, base + CONTROL_CURVE_TEMPERATURES + 2 * i),
                centipercent: u16_at(report, base + CONTROL_CURVE_POWERS + 2 * i),
            }),
        }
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
        put(&mut report, 0x37, 1212);
        put(&mut report, 0x39, 503);
        put(&mut report, 0x57, 2875);
        put(&mut report, 0x59, 1505);
        put(&mut report, 0x5F + 8, 850);
        if len >= 118 {
            put(&mut report, 0x6C + 8, 2400);
        }
        report
    }

    #[test]
    fn a_158_byte_report_reads_like_the_shortest_one() {
        let status = Status::parse(&report(158)).unwrap();
        assert_eq!(
            (status.supply_12v_centivolts, status.supply_5v_centivolts),
            (1212, 503)
        );
        assert_eq!(status.coolant_centidegrees, Some(2875));
        assert_eq!(status.flow_decilitres_per_hour, Some(1505));
        assert_eq!((status.pump.rpm, status.fan.rpm), (2400, 850));
        assert_eq!(Status::parse(&report(158)), Status::parse(&report(118)));
    }

    #[test]
    fn a_flow_of_7fff_reads_as_no_flow() {
        let mut report = report(158);
        put(&mut report, 0x59, 0x7FFF);
        assert_eq!(
            Status::parse(&report).unwrap().flow_decilitres_per_hour,
            None
        );
    }

    #[test]
    fn a_report_shorter_than_118_bytes_is_refused() {
        assert_eq!(
            Status::parse(&report(117)),
            Err(ReportError::TooShort {
                minimum: 118,
                found: 117
            })
        );
    }
}
