pub use crate::catalogue::d5_next::SAVE_KIND;
pub use crate::catalogue::d5_next::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, USB_PRODUCT_ID,
};
mod alarms;
mod display;
mod fan;
mod lighting;
mod names;
mod profile;
mod pump;
pub use alarms::{AlarmField, FLOW_LIMIT_HIGHEST, SWITCHABLE_ALARMS};
pub use display::{
    CHART_INTERVALS, CHART_SOURCES, DISPLAY_CHARTS, DISPLAY_PAGES, DisplayField, FLOW_UNITS,
    PAGE_TIME_OFF, PAGE_TIMES,
};
pub use fan::FanField;
pub use lighting::{LED_EFFECT_LEN, LED_PLACE_LEN, LIGHT_EFFECTS};
pub use names::{NameSlot, Names};
pub use profile::PROFILE_COUNT;
pub use pump::{Lowest, LowestOutput};

use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use crate::checksum::{report_checksum_is_valid, seal_report};

pub use crate::devices::USB_VENDOR_ID;

pub const OFFSET_LIMIT: i16 = 1500;
pub const ALARM_LIMIT_LOWEST: i16 = 500;
pub const ALARM_LIMIT_HIGHEST: i16 = 5000;
pub const ALARM_LIMIT_STORED_HIGHEST: i16 = 10_000;

pub const SOFTWARE_SENSOR_COUNT: usize = 8;
pub const CURVE_POINTS: usize = 16;

pub const FIRMWARE_OFFSET: usize = 0x0D;
const POWER_CYCLES_OFFSET: usize = 0x18;
const SUPPLY_12V_OFFSET: usize = 0x37;
const SUPPLY_5V_OFFSET: usize = 0x39;
const SOFTWARE_SENSORS_OFFSET: usize = 0x3F;
const COOLANT_OFFSET: usize = 0x57;
const FLOW_OFFSET: usize = 0x59;
const FLOW_ABSENT: u16 = 0x7FFF;
const ALARM_WORD_OFFSET: usize = 0x8B;
const SENSOR_ABSENT: [i16; 2] = [0x7FFF, i16::MIN];

const CHANNEL_POWER: usize = 0;
const CHANNEL_VOLTAGE: usize = 2;
const CHANNEL_CURRENT: usize = 4;
const CHANNEL_WATTS: usize = 6;
const CHANNEL_RPM: usize = 8;

const COOLANT_CORRECTION_OFFSET: usize = 0x2D;
const ALARM_ENABLE_OFFSET: usize = 0x320;
const ALARM_COOLANT_LIMIT_OFFSET: usize = 0x324;

pub const ALARM_SWITCHES: [u16; 6] = [0, 1, 2, 3, 14, 15];

const SETUP_FLAGS: usize = 0;
const SETUP_MINIMUM: usize = 1;
const SETUP_MAXIMUM: usize = 3;
const SETUP_FALLBACK: usize = 5;
const SETUP_CHART_RPM: usize = 7;
const SETUP_LEN: usize = 9;
const FLAG_HOLD_MINIMUM: u8 = 0x01;
const FLAG_START_BOOST: u8 = 0x02;

const CONTROL_MODE: usize = 0x00;
const CONTROL_POWER: usize = 0x01;
const CONTROL_SOURCE: usize = 0x03;
const CONTROL_TARGET: usize = 0x05;
const CONTROL_FACTORS: usize = 0x07;
const CONTROL_CURVE_START: usize = 0x13;
const CONTROL_CURVE_TEMPERATURES: usize = 0x15;
const CONTROL_CURVE_POWERS: usize = 0x35;
const CONTROL_FLOW: usize = 0x55;
const CONTROL_LEN: usize = 0x55;

const FLOW_SENSOR_OFFSET: usize = 0x29;
const FLOW_CORRECTION_OFFSET: usize = 0x2B;

pub const FLOW_PULSES: [u16; 8] = [0, 147, 144, 148, 173, 159, 256, 509];
pub const FLOW_CORRECTION_LIMIT: i16 = 2500;

pub const FLOW_TARGETS: std::ops::RangeInclusive<i32> = 500..=3000;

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

    pub fn chart_maxima(self) -> std::ops::RangeInclusive<i32> {
        match self {
            Self::Pump => 100..=10_000,
            Self::Fan => 100..=20_000,
        }
    }

    pub fn has_flow(self) -> bool {
        self == Self::Pump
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
    pub power_cycles: u32,
    pub firmware: u16,
    pub supply_12v_centivolts: u16,
    pub supply_5v_centivolts: u16,
    pub coolant_centidegrees: Option<i16>,
    pub flow_decilitres_per_hour: Option<u16>,
    pub software_sensors: [Option<i16>; SOFTWARE_SENSOR_COUNT],
    pub pump: ChannelStatus,
    pub fan: ChannelStatus,
    pub alarm_word: Option<u32>,
}

pub fn alarm_flags(word: u32) -> String {
    let mut remaining = word;
    let mut flags = Vec::new();
    for (bit, name) in [
        (0, tr("12 V supply")),
        (1, tr("5 V supply")),
        (2, tr("Fan short circuit")),
        (3, tr("Fan overcurrent")),
        (4, tr("Pump speed")),
        (8, tr("Flow")),
        (9, tr("Coolant temperature")),
        (10, tr("Fan speed")),
    ] {
        if word & (1 << bit) != 0 {
            flags.push(name);
            remaining &= !(1 << bit);
        }
    }
    if remaining != 0 {
        // i18n: {0} is a hexadecimal mask of unknown alarm bits.
        flags.push(trf("Unknown alarm {0}", &[&format!("{remaining:#010x}")]));
    }
    flags.join(", ")
}

pub fn status_serial(report: &[u8]) -> Option<String> {
    let header = report.first_chunk::<7>()?;
    (header[0] == STATUS_REPORT_ID)
        .then(|| format!("{:05}-{:05}", u16_at(header, 3), u16_at(header, 5)))
}

impl Status {
    pub fn parse(report: &[u8]) -> Result<Self, ReportError> {
        check_status(report)?;
        Ok(Self {
            power_cycles: (u32::from(u16_at(report, POWER_CYCLES_OFFSET)) << 16)
                | u32::from(u16_at(report, POWER_CYCLES_OFFSET + 2)),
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
            alarm_word: report
                .get(ALARM_WORD_OFFSET..ALARM_WORD_OFFSET + 4)
                .map(|bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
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
    Flow,
    Other(u8),
}

impl Mode {
    fn from_byte(channel: Channel, byte: u8) -> Self {
        match byte {
            0 => Self::PowerPreset,
            1 => Self::TargetTemperature,
            2 => Self::Curve,
            3 if channel.has_flow() => Self::Flow,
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
            Self::Flow => f.write_str("flow"),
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
    pub factors: [u16; 5],
    pub curve_start_centidegrees: i16,
    pub curve: [CurvePoint; CURVE_POINTS],
    pub flow_decilitres: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

pub fn parse_offset(text: &str) -> Result<i16, String> {
    let raw = crate::octo::parse_decimal(text, 2).map_err(|e| e.to_string())?;
    checked_offset(raw)
}

fn checked_offset(raw: i32) -> Result<i16, String> {
    i16::try_from(raw)
        .ok()
        .filter(|n| (-OFFSET_LIMIT..=OFFSET_LIMIT).contains(n))
        .ok_or_else(|| tr("Choose a coolant offset from −15.00 to 15.00 °C."))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SensorField {
    Offset,
    FlowPulses,
    FlowCorrection,
}

impl SensorField {
    pub const ALL: [Self; 3] = [Self::Offset, Self::FlowPulses, Self::FlowCorrection];

    pub fn name(self) -> &'static str {
        match self {
            Self::Offset => "offset",
            Self::FlowPulses => "flow-pulses",
            Self::FlowCorrection => "flow-correction",
        }
    }

    pub fn named(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|field| field.name() == name)
            .ok_or_else(|| trf("Unknown D5 NEXT sensor setting “{0}”.", &[&name]))
    }

    pub fn get(self, settings: &Settings) -> i32 {
        match self {
            Self::Offset => settings.coolant_correction_centidegrees().into(),
            Self::FlowPulses => settings.flow_pulses().into(),
            Self::FlowCorrection => i16_at(&settings.report, FLOW_CORRECTION_OFFSET).into(),
        }
    }
}

pub fn parse_alarm_limit(text: &str) -> Result<i16, String> {
    let raw = crate::octo::parse_decimal(text, 2).map_err(|e| e.to_string())?;
    new_alarm_limit(raw)
}

fn new_alarm_limit(raw: i32) -> Result<i16, String> {
    alarm_limit_within(raw, ALARM_LIMIT_HIGHEST)
        .ok_or_else(|| tr("Choose a coolant alarm limit from 5.00 to 50.00 °C."))
}

fn alarm_limit_within(raw: i32, highest: i16) -> Option<i16> {
    i16::try_from(raw)
        .ok()
        .filter(|n| (ALARM_LIMIT_LOWEST..=highest).contains(n))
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

    pub fn with_offset(&self, value: i16) -> Result<Self, String> {
        checked_offset(value.into())?;
        checked_offset(self.coolant_correction_centidegrees().into())
            .map_err(|_| tr("The stored coolant offset is outside the known range. Coldplate could not restore it."))?;
        let mut next = self.clone();
        next.report[COOLANT_CORRECTION_OFFSET..COOLANT_CORRECTION_OFFSET + 2]
            .copy_from_slice(&value.to_be_bytes());
        seal_report(&mut next.report);
        Ok(next)
    }

    pub fn flow_pulses(&self) -> u16 {
        u16_at(&self.report, FLOW_SENSOR_OFFSET)
    }

    pub fn with_sensor(&self, field: SensorField, value: i32) -> Result<Self, String> {
        match field {
            SensorField::Offset => {}
            SensorField::FlowPulses => {
                if !FLOW_PULSES.iter().any(|&known| i32::from(known) == value) {
                    return Err(tr(
                        "Coldplate does not know this pulse rate. Choose a flow sensor from the list.",
                    ));
                }
            }
            SensorField::FlowCorrection => {
                let limit = i32::from(FLOW_CORRECTION_LIMIT);
                if !(-limit..=limit).contains(&value) {
                    return Err(tr("Choose a flow correction from −25.00 to 25.00 %."));
                }
            }
        }
        self.restoring_sensor(field, value)
    }

    pub fn restoring_sensor(&self, field: SensorField, value: i32) -> Result<Self, String> {
        let invalid = || {
            trf(
                "The D5 NEXT sensor setting “{0}” is outside the known range.",
                &[&field.name()],
            )
        };
        let (at, bytes) = match field {
            SensorField::Offset => return self.with_offset(checked_offset(value)?),
            SensorField::FlowPulses => (
                FLOW_SENSOR_OFFSET,
                u16::try_from(value).map_err(|_| invalid())?.to_be_bytes(),
            ),
            SensorField::FlowCorrection => (
                FLOW_CORRECTION_OFFSET,
                i16::try_from(value).map_err(|_| invalid())?.to_be_bytes(),
            ),
        };
        let mut next = self.clone();
        next.report[at..at + 2].copy_from_slice(&bytes);
        seal_report(&mut next.report);
        Ok(next)
    }

    pub fn alarm_enable(&self) -> u16 {
        u16_at(&self.report, ALARM_ENABLE_OFFSET)
    }

    pub fn alarm_coolant_limit_centidegrees(&self) -> i16 {
        i16_at(&self.report, ALARM_COOLANT_LIMIT_OFFSET)
    }

    pub fn with_alarm_limit(&self, value: i16) -> Result<Self, String> {
        new_alarm_limit(value.into())?;
        self.replace_alarm_limit(value)
    }

    pub fn restoring_alarm_limit(&self, value: i16) -> Result<Self, String> {
        alarm_limit_within(value.into(), ALARM_LIMIT_STORED_HIGHEST).ok_or_else(|| {
            tr("Coldplate restores a stored coolant alarm limit only from 5.00 to 100.00 °C.")
        })?;
        self.replace_alarm_limit(value)
    }

    fn replace_alarm_limit(&self, value: i16) -> Result<Self, String> {
        alarm_limit_within(
            self.alarm_coolant_limit_centidegrees().into(),
            ALARM_LIMIT_STORED_HIGHEST,
        )
        .ok_or_else(|| {
            tr("The stored coolant alarm limit is outside the range Coldplate can restore (5.00 to 100.00 °C).")
        })?;
        let mut next = self.clone();
        next.report[ALARM_COOLANT_LIMIT_OFFSET..ALARM_COOLANT_LIMIT_OFFSET + 2]
            .copy_from_slice(&value.to_be_bytes());
        seal_report(&mut next.report);
        Ok(next)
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
            mode: Mode::from_byte(channel, report[base + CONTROL_MODE]),
            power_centipercent: u16_at(report, base + CONTROL_POWER),
            source: Source(u16_at(report, base + CONTROL_SOURCE)),
            target_centidegrees: i16_at(report, base + CONTROL_TARGET),
            factors: std::array::from_fn(|i| u16_at(report, base + CONTROL_FACTORS + 2 * i)),
            curve_start_centidegrees: i16_at(report, base + CONTROL_CURVE_START),
            curve: std::array::from_fn(|i| CurvePoint {
                centidegrees: i16_at(report, base + CONTROL_CURVE_TEMPERATURES + 2 * i),
                centipercent: u16_at(report, base + CONTROL_CURVE_POWERS + 2 * i),
            }),
            flow_decilitres: channel
                .has_flow()
                .then(|| u16_at(report, base + CONTROL_FLOW)),
        }
    }

    pub fn drives_alike(&self, other: &Self, channel: Channel) -> bool {
        [
            (channel.setup_offset(), SETUP_LEN),
            (channel.control_offset(), CONTROL_LEN),
        ]
        .into_iter()
        .all(|(start, len)| self.report[start..start + len] == other.report[start..start + len])
    }

    pub fn measures_flow_without_a_sensor(&self) -> bool {
        self.flow_pulses() == 0
    }

    pub fn unexplained_differences(&self, other: &Self) -> Vec<usize> {
        let mut known = vec![0u8; SETTINGS_REPORT_LEN];
        let mut spans = vec![
            (FLOW_SENSOR_OFFSET, 2),
            (FLOW_CORRECTION_OFFSET, 2),
            (COOLANT_CORRECTION_OFFSET, 2),
            (ALARM_COOLANT_LIMIT_OFFSET, 2),
            alarms::FLOW_LIMIT_SPAN,
            (profile::PROFILE_OFFSET, 1),
            (Channel::Pump.control_offset() + CONTROL_FLOW, 2),
        ];
        for channel in Channel::ALL {
            let control = channel.control_offset();
            spans.push((
                channel.setup_offset() + SETUP_MINIMUM,
                SETUP_LEN - SETUP_MINIMUM,
            ));
            spans.push((control, CONTROL_FACTORS + 10));
            spans.push((
                control + CONTROL_CURVE_START,
                CONTROL_LEN - CONTROL_CURVE_START,
            ));
        }
        for (start, len) in spans {
            known[start..start + len].fill(0xFF);
        }
        known[Channel::Fan.setup_offset() + SETUP_FLAGS] |= FLAG_HOLD_MINIMUM | FLAG_START_BOOST;
        for bit in ALARM_SWITCHES {
            let [high, low] = (1u16 << bit).to_be_bytes();
            known[ALARM_ENABLE_OFFSET] |= high;
            known[ALARM_ENABLE_OFFSET + 1] |= low;
        }
        display::known_bits(&mut known);
        lighting::known_bits(&mut known);
        (0..SETTINGS_REPORT_LEN - 2)
            .filter(|&offset| (self.report[offset] ^ other.report[offset]) & !known[offset] != 0)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_the_offset_only_replaces_the_signed_word_and_checksum() {
        let mut report = [0xab; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x2d..0x2f].copy_from_slice(&(-25_i16).to_be_bytes());
        seal_report(&mut report);
        let original = Settings::from_report(&report).unwrap();
        for (text, value) in [("-15.00", -1500_i16), ("0", 0), ("15", 1500), ("-0.01", -1)] {
            let changed = original.with_offset(parse_offset(text).unwrap()).unwrap();
            let mut expected = report;
            expected[0x2d..0x2f].copy_from_slice(&value.to_be_bytes());
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected);
            assert_eq!(changed.with_offset(-25).unwrap(), original);
        }
        for invalid in ["-15.01", "15.01", "1.001", "655.36", "NaN"] {
            assert!(parse_offset(invalid).is_err());
        }
        for bad in [-1501_i16, 1501, i16::MIN, i16::MAX] {
            assert!(original.with_offset(bad).is_err());
            report[0x2d..0x2f].copy_from_slice(&bad.to_be_bytes());
            seal_report(&mut report);
            assert!(
                Settings::from_report(&report)
                    .unwrap()
                    .with_offset(0)
                    .is_err()
            );
        }
        assert_eq!(SAVE_REPORT, [2, 0, 0, 0, 2, 0, 0, 0, 0, 0x34, 0xc6]);
    }

    #[test]
    fn each_sensor_edit_writes_only_its_recorded_word_and_the_checksum() {
        use SensorField::*;
        let mut report = [0xab; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x29..0x2f].copy_from_slice(&[0x01, 0x4d, 0xff, 0xf9, 0xff, 0xe7]);
        seal_report(&mut report);
        let original = Settings::from_report(&report).unwrap();
        assert_eq!(SensorField::ALL.map(|f| f.get(&original)), [-25, 333, -7]);
        for (field, at, value, bytes) in [
            (FlowPulses, 0x29, 0, [0, 0]),
            (FlowPulses, 0x29, 147, [0, 0x93]),
            (FlowPulses, 0x29, 144, [0, 0x90]),
            (FlowPulses, 0x29, 148, [0, 0x94]),
            (FlowPulses, 0x29, 173, [0, 0xad]),
            (FlowPulses, 0x29, 159, [0, 0x9f]),
            (FlowPulses, 0x29, 256, [1, 0]),
            (FlowPulses, 0x29, 509, [0x01, 0xfd]),
            (FlowCorrection, 0x2b, -2500, [0xf6, 0x3c]),
            (FlowCorrection, 0x2b, 2500, [0x09, 0xc4]),
            (FlowCorrection, 0x2b, 498, [0x01, 0xf2]),
            (Offset, 0x2d, 302, [0x01, 0x2e]),
        ] {
            let changed = original.with_sensor(field, value).unwrap();
            let mut expected = report;
            expected[at..at + 2].copy_from_slice(&bytes);
            seal_report(&mut expected);
            assert_eq!(changed.as_report(), expected, "{} {value}", field.name());
            assert_eq!(field.get(&changed), value);
            assert_eq!(SensorField::named(field.name()), Ok(field));
            assert_eq!(
                changed
                    .restoring_sensor(field, field.get(&original))
                    .unwrap(),
                original
            );
        }
        for (field, value) in [
            (FlowPulses, 333),
            (FlowPulses, 151),
            (FlowPulses, -1),
            (FlowCorrection, 2501),
            (FlowCorrection, -2501),
            (Offset, 1501),
        ] {
            assert!(original.with_sensor(field, value).is_err());
        }
        assert!(original.restoring_sensor(FlowPulses, 65_536).is_err());
    }

    #[test]
    fn a_backup_explains_restorable_and_kept_fields_but_not_other_bits() {
        let mut report = [0; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x297] = 1;
        report[0xeb..0xed].copy_from_slice(&1000_u16.to_be_bytes());
        report[0x36..0x38].copy_from_slice(&2000_u16.to_be_bytes());
        report[0x3f..0x41].copy_from_slice(&5000_u16.to_be_bytes());
        report[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut report);
        let pump = Settings::from_report(&report).unwrap();
        let mut restored = pump
            .with_offset(-50)
            .unwrap()
            .with_alarm_limit(4000)
            .unwrap()
            .with_lighting(false, 77, &crate::octo::Effect::Rain.defaults(0, 0, 0))
            .unwrap();
        for channel in Channel::ALL {
            for field in FanField::all(channel) {
                let value = match field {
                    FanField::Mode => 2,
                    FanField::Flow => 500,
                    FanField::ChartMaximum => 100,
                    _ => 1,
                };
                restored.set_control(channel, field, value).unwrap();
            }
        }
        let mut kept = restored.as_report().to_vec();
        kept[0x44] ^= 0x01;
        kept[0x99] ^= 0x01;
        kept[0x320] ^= 0xc0;
        kept[0x321] ^= 0x0f;
        kept[0x323] ^= 0x01;
        kept[0x326] ^= 0x01;
        seal_report(&mut kept);
        let kept = Settings::from_report(&kept).unwrap();
        assert!(pump.unexplained_differences(&restored).is_empty());
        assert!(pump.unexplained_differences(&kept).is_empty());
        for (offset, bit) in [
            (0x2f, 0x04),
            (0x38, 0x01),
            (0x52, 0x01),
            (0xa8, 0x80),
            (0xee, 0x01),
            (0xef, 0x01),
            (0x293, 0x01),
            (0x294, 0x01),
            (0x296, 0x01),
            (0x2da, 0x01),
            (0x320, 0x01),
            (0x321, 0x10),
        ] {
            let mut other = kept.as_report().to_vec();
            other[offset] ^= bit;
            seal_report(&mut other);
            let other = Settings::from_report(&other).unwrap();
            assert_eq!(pump.unexplained_differences(&other), [offset]);
            assert_eq!(other.unexplained_differences(&pump), [offset]);
        }
    }

    #[test]
    fn changing_the_alarm_limit_only_replaces_its_signed_word_and_checksum() {
        let mut report = [0xab; SETTINGS_REPORT_LEN];
        report[0] = SETTINGS_REPORT_ID;
        report[0x324..0x326].copy_from_slice(&4500_i16.to_be_bytes());
        seal_report(&mut report);
        let original = Settings::from_report(&report).unwrap();
        let sealed = |value: i16| {
            let mut expected = report;
            expected[0x324..0x326].copy_from_slice(&value.to_be_bytes());
            seal_report(&mut expected);
            expected
        };
        for (text, value) in [("5", 500_i16), ("45.5", 4550), ("50.00", 5000)] {
            let changed = original
                .with_alarm_limit(parse_alarm_limit(text).unwrap())
                .unwrap();
            assert_eq!(changed.as_report(), sealed(value));
            assert_eq!(changed.alarm_enable(), original.alarm_enable());
            assert_eq!(changed.restoring_alarm_limit(4500).unwrap(), original);
        }
        for invalid in ["4.99", "50.01", "100", "-5", "45.001", "NaN", ""] {
            assert!(parse_alarm_limit(invalid).is_err(), "{invalid}");
        }
        for (value, stored) in [
            (5001_i16, true),
            (10_000, true),
            (499, false),
            (10_001, false),
            (-1, false),
            (i16::MIN, false),
            (i16::MAX, false),
        ] {
            assert!(original.with_alarm_limit(value).is_err(), "{value}");
            let restored = original.restoring_alarm_limit(value);
            assert_eq!(restored.is_ok(), stored, "{value}");
            let high = Settings::from_report(&sealed(value)).unwrap();
            if stored {
                assert_eq!(restored.unwrap(), high);
                assert_eq!(
                    high.with_alarm_limit(4000).unwrap().as_report(),
                    sealed(4000)
                );
                assert_eq!(high.restoring_alarm_limit(4500).unwrap(), original);
            } else {
                assert!(high.with_alarm_limit(4000).is_err(), "{value}");
                assert!(high.restoring_alarm_limit(4500).is_err(), "{value}");
            }
        }
    }
}
