use std::fmt;

use coldplate_i18n::{trf, trn};

use crate::checksum::crc16_usb;

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf014;

pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_MIN_LEN: usize = RESERVOIR_VOLUME_OFFSET + 2;
pub const FIRMWARE_OFFSET: usize = 0x0D;

pub const FEED_ENDPOINT: u8 = 0x02;
pub const FEED_LEN: usize = FEED_BODY_LEN + 2;
pub const FEED_NONE: u16 = 0x7FFF;

const FEED_BODY_LEN: usize = 49;
const FEED_KIND: u8 = 0x04;
const FEED_VALUES_OFFSET: usize = 1;
const FEED_VALUE_COUNT: usize = 16;
const FEED_UNITS_OFFSET: usize = FEED_VALUES_OFFSET + 2 * FEED_VALUE_COUNT;
const FEED_PUMP_SLOT: usize = 0;
const FEED_FLOW_SLOT: usize = 1;
const UNIT_RPM: u8 = 0x03;
const UNIT_DECILITRES_PER_HOUR: u8 = 0x0C;

const PUMP_RPM_OFFSET: usize = 101;
const FLOW_OFFSET: usize = 111;
const TEMPERATURE_1_OFFSET: usize = 265;
const PRESSURE_OFFSET: usize = 285;
const TEMPERATURE_2_OFFSET: usize = 287;
const PRESSURE_MIN_OFFSET: usize = 291;
const PRESSURE_TARGET_OFFSET: usize = 293;
const PRESSURE_MAX_OFFSET: usize = 295;
const PRESSURE_CHANGE_OFFSET: usize = 305;
const VOLUME_CHANGE_OFFSET: usize = 307;
const RESERVOIR_FILLED_OFFSET: usize = 311;
const RESERVOIR_VOLUME_OFFSET: usize = 313;

const NO_VALUE: u16 = 0x7FFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    WrongReportId { expected: u8, found: u8 },
    TooShort { needed: usize, found: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongReportId { expected, found } => f.write_str(&trf(
                "expected report ID {0}, found {1}",
                &[&format!("{expected:#04x}"), &format!("{found:#04x}")],
            )),
            Self::TooShort { needed, found } => f.write_str(&trn(
                "expected a report of at least {n} byte, found {0}",
                "expected a report of at least {n} bytes, found {0}",
                *needed,
                &[found],
            )),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub firmware: u16,
    pub pressure_decimillibar: i16,
    pub pressure_min_decimillibar: i16,
    pub pressure_target_decimillibar: i16,
    pub pressure_max_decimillibar: i16,
    pub pressure_change_decimillibar_per_minute: i16,
    pub volume_change_millilitres_per_hour: i16,
    pub temperatures_centidegrees: [Option<i16>; 2],
    pub pump_rpm: Option<u16>,
    pub flow_decilitres_per_hour: Option<u16>,
    pub reservoir_filled_millilitres: u16,
    pub reservoir_volume_millilitres: u16,
}

impl Status {
    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        if report.len() < STATUS_REPORT_MIN_LEN {
            return Err(ParseError::TooShort {
                needed: STATUS_REPORT_MIN_LEN,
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
        let i16_at = |offset: usize| u16_at(offset) as i16;
        let given = |offset: usize| Some(u16_at(offset)).filter(|&raw| raw != NO_VALUE);
        Ok(Self {
            firmware: u16_at(FIRMWARE_OFFSET),
            pressure_decimillibar: i16_at(PRESSURE_OFFSET),
            pressure_min_decimillibar: i16_at(PRESSURE_MIN_OFFSET),
            pressure_target_decimillibar: i16_at(PRESSURE_TARGET_OFFSET),
            pressure_max_decimillibar: i16_at(PRESSURE_MAX_OFFSET),
            pressure_change_decimillibar_per_minute: i16_at(PRESSURE_CHANGE_OFFSET),
            volume_change_millilitres_per_hour: i16_at(VOLUME_CHANGE_OFFSET),
            temperatures_centidegrees: [TEMPERATURE_1_OFFSET, TEMPERATURE_2_OFFSET]
                .map(|offset| given(offset).map(|raw| raw as i16)),
            pump_rpm: given(PUMP_RPM_OFFSET),
            flow_decilitres_per_hour: given(FLOW_OFFSET),
            reservoir_filled_millilitres: u16_at(RESERVOIR_FILLED_OFFSET),
            reservoir_volume_millilitres: u16_at(RESERVOIR_VOLUME_OFFSET),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutOfRange(pub u16);

impl fmt::Display for OutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // i18n: error reason; {0} is the value given, {1} the highest value that can be sent
        f.write_str(&trf(
            "{0} is out of range: at most {1} can be sent",
            &[&self.0, &(FEED_NONE - 1)],
        ))
    }
}

impl std::error::Error for OutOfRange {}

pub fn feed_packet(
    pump_rpm: Option<u16>,
    flow_decilitres_per_hour: Option<u16>,
) -> Result<[u8; FEED_LEN], OutOfRange> {
    let mut packet = [0u8; FEED_LEN];
    packet[0] = FEED_KIND;
    for slot in 0..FEED_VALUE_COUNT {
        let at = FEED_VALUES_OFFSET + 2 * slot;
        packet[at..at + 2].copy_from_slice(&FEED_NONE.to_be_bytes());
    }
    for (slot, value, unit) in [
        (FEED_PUMP_SLOT, pump_rpm, UNIT_RPM),
        (
            FEED_FLOW_SLOT,
            flow_decilitres_per_hour,
            UNIT_DECILITRES_PER_HOUR,
        ),
    ] {
        let Some(value) = value else {
            continue;
        };
        if value >= FEED_NONE {
            return Err(OutOfRange(value));
        }
        let at = FEED_VALUES_OFFSET + 2 * slot;
        packet[at..at + 2].copy_from_slice(&value.to_be_bytes());
        packet[FEED_UNITS_OFFSET + slot] = unit;
    }
    let checksum = crc16_usb(&packet[..FEED_BODY_LEN]);
    packet[FEED_BODY_LEN..].copy_from_slice(&checksum.to_be_bytes());
    Ok(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(report: &mut [u8], offset: usize, value: u16) {
        report[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
    }

    fn status_report(len: usize) -> Vec<u8> {
        let mut report = vec![0; len];
        report[0] = STATUS_REPORT_ID;
        for (offset, value) in [
            (101, 2400),
            (111, 0x7FFF),
            (265, 2875),
            (285, 412),
            (287, 0x7FFF),
            (291, 300),
            (293, 450),
            (295, 600),
            (305, (-25i16) as u16),
            (307, (-3i16) as u16),
            (311, 180),
        ] {
            put(&mut report, offset, value);
        }
        if len >= 315 {
            put(&mut report, 313, 250);
        }
        report
    }

    #[test]
    fn an_820_byte_status_report_reads_like_the_shortest_one() {
        let expected = Status {
            firmware: 0,
            pressure_decimillibar: 412,
            pressure_min_decimillibar: 300,
            pressure_target_decimillibar: 450,
            pressure_max_decimillibar: 600,
            pressure_change_decimillibar_per_minute: -25,
            volume_change_millilitres_per_hour: -3,
            temperatures_centidegrees: [Some(2875), None],
            pump_rpm: Some(2400),
            flow_decilitres_per_hour: None,
            reservoir_filled_millilitres: 180,
            reservoir_volume_millilitres: 250,
        };
        assert_eq!(Status::parse(&status_report(820)), Ok(expected.clone()));
        assert_eq!(Status::parse(&status_report(315)), Ok(expected));
    }

    #[test]
    fn a_status_report_that_ends_before_the_reservoir_volume_is_refused() {
        assert_eq!(
            Status::parse(&status_report(314)),
            Err(ParseError::TooShort {
                needed: 315,
                found: 314
            })
        );
    }

    #[test]
    fn a_feed_packet_holds_both_values_their_units_and_a_checksum_over_all_49_bytes() {
        let mut expected = vec![0x04, 0x09, 0x60, 0x05, 0xE1];
        expected.extend([0x7F, 0xFF].repeat(14));
        expected.extend([0x03, 0x0C]);
        expected.extend([0x00; 14]);
        expected.extend([0xCD, 0x78]);
        assert_eq!(
            feed_packet(Some(2400), Some(1505)).unwrap()[..],
            expected[..]
        );
    }

    #[test]
    fn a_value_left_out_is_sent_as_no_value_without_a_unit() {
        let mut expected = vec![0x04];
        expected.extend([0x7F, 0xFF].repeat(16));
        expected.extend([0x00; 16]);
        expected.extend([0x0C, 0x83]);
        assert_eq!(feed_packet(None, None).unwrap()[..], expected[..]);
    }

    #[test]
    fn a_value_that_reads_as_no_value_is_refused() {
        assert_eq!(feed_packet(Some(0x7FFF), None), Err(OutOfRange(0x7FFF)));
        assert_eq!(feed_packet(None, Some(0xFFFF)), Err(OutOfRange(0xFFFF)));
    }
}
