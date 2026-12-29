pub use crate::catalogue::leakshield::{STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN, USB_PRODUCT_ID};
use std::fmt;

use coldplate_i18n::trf;

use crate::checksum::crc16_usb;
use crate::report::{ReportError, check_at_least};

pub use crate::devices::USB_VENDOR_ID;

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
const DAILY_PUMP_SECONDS_OFFSET: usize = 265;
const RAW_PRESSURE_OFFSETS: [usize; 2] = [275, 279];
const PRESSURE_AVERAGE_OFFSET: usize = 281;
const AIR_CORRECTION_OFFSET: usize = 283;
const PRESSURE_OFFSET: usize = 285;
const PRESSURE_MIN_OFFSET: usize = 291;
const PRESSURE_TARGET_OFFSET: usize = 293;
const PRESSURE_MAX_OFFSET: usize = 295;
const PRESSURE_CHANGE_OFFSET: usize = 305;
const VOLUME_CHANGE_OFFSET: usize = 307;
const RESERVOIR_FILLED_OFFSET: usize = 311;
const RESERVOIR_VOLUME_OFFSET: usize = 313;
const FILL_LEVEL_OFFSET: usize = 315;

const NO_VALUE: u16 = 0x7FFF;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub serial: (u16, u16),
    pub firmware: u16,
    pub raw_pressure_centimillibar: [u16; 2],
    pub pressure_average_decimillibar: i16,
    pub air_correction_decimillibar: i16,
    pub pressure_decimillibar: i16,
    pub pressure_min_decimillibar: i16,
    pub pressure_target_decimillibar: i16,
    pub pressure_max_decimillibar: i16,
    pub pressure_change_decimillibar_per_minute: i16,
    pub volume_change_millilitres_per_hour: i16,
    pub daily_pump_seconds: u16,
    pub pump_rpm: Option<u16>,
    pub flow_decilitres_per_hour: Option<u16>,
    pub reservoir_filled_millilitres: u16,
    pub reservoir_volume_millilitres: u16,
    pub fill_centipercent: Option<u16>,
}

impl Status {
    pub fn serial_number(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }

    pub fn parse(report: &[u8]) -> Result<Self, ReportError> {
        check_at_least(report, STATUS_REPORT_ID, STATUS_REPORT_MIN_LEN)?;
        let u16_at = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let i16_at = |offset: usize| u16_at(offset) as i16;
        let given = |offset: usize| Some(u16_at(offset)).filter(|&raw| raw != NO_VALUE);
        Ok(Self {
            serial: (u16_at(3), u16_at(5)),
            firmware: u16_at(FIRMWARE_OFFSET),
            raw_pressure_centimillibar: RAW_PRESSURE_OFFSETS.map(u16_at),
            pressure_average_decimillibar: i16_at(PRESSURE_AVERAGE_OFFSET),
            air_correction_decimillibar: i16_at(AIR_CORRECTION_OFFSET),
            pressure_decimillibar: i16_at(PRESSURE_OFFSET),
            pressure_min_decimillibar: i16_at(PRESSURE_MIN_OFFSET),
            pressure_target_decimillibar: i16_at(PRESSURE_TARGET_OFFSET),
            pressure_max_decimillibar: i16_at(PRESSURE_MAX_OFFSET),
            pressure_change_decimillibar_per_minute: i16_at(PRESSURE_CHANGE_OFFSET),
            volume_change_millilitres_per_hour: i16_at(VOLUME_CHANGE_OFFSET),
            daily_pump_seconds: u16_at(DAILY_PUMP_SECONDS_OFFSET),
            pump_rpm: given(PUMP_RPM_OFFSET),
            flow_decilitres_per_hour: given(FLOW_OFFSET),
            reservoir_filled_millilitres: u16_at(RESERVOIR_FILLED_OFFSET),
            reservoir_volume_millilitres: u16_at(RESERVOIR_VOLUME_OFFSET),
            fill_centipercent: (report.len() >= FILL_LEVEL_OFFSET + 2)
                .then(|| u16_at(FILL_LEVEL_OFFSET))
                .filter(|&level| level <= 10_000),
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
    fn the_device_reports_its_fill_level_and_daily_pump_time() {
        // firmware 1022, issue 68
        let mut report = [0u8; 837];
        report[0] = STATUS_REPORT_ID;
        report[287..289].copy_from_slice(&1u16.to_be_bytes());
        report[311..317].copy_from_slice(&[0x00, 0xAE, 0x01, 0xD6, 0x0C, 0x51]);
        let status = Status::parse(&report).unwrap();
        assert_eq!(status.reservoir_filled_millilitres, 174);
        assert_eq!(status.reservoir_volume_millilitres, 470);
        assert_eq!(status.fill_centipercent, Some(3153));
        assert_eq!(status.daily_pump_seconds, 0);

        report[265..267].copy_from_slice(&2837u16.to_be_bytes());
        assert_eq!(Status::parse(&report).unwrap().daily_pump_seconds, 2837);
        for (level, expected) in [
            (0, Some(0)),
            (10_000, Some(10_000)),
            (10_001, None),
            (NO_VALUE, None),
        ] {
            report[315..317].copy_from_slice(&level.to_be_bytes());
            assert_eq!(Status::parse(&report).unwrap().fill_centipercent, expected);
        }
        for length in [STATUS_REPORT_MIN_LEN, FILL_LEVEL_OFFSET + 1] {
            let short = Status::parse(&report[..length]).unwrap();
            assert_eq!(short.fill_centipercent, None);
        }
    }

    #[test]
    fn only_missing_values_use_the_sentinel_without_a_unit() {
        let mut expected = vec![0x04];
        expected.extend([0x7F, 0xFF].repeat(16));
        expected.extend([0x00; 16]);
        expected.extend([0x0C, 0x83]);
        assert_eq!(feed_packet(None, None).unwrap()[..], expected[..]);
        assert_eq!(feed_packet(Some(0x7FFF), None), Err(OutOfRange(0x7FFF)));
    }
}
