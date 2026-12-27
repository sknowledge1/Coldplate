pub use crate::catalogue::aquaero_4::USB_PRODUCT_ID;
pub mod alarms;
pub mod controllers;

use std::fmt;

use coldplate_i18n::{tr, trf};

pub const STATUS_REPORT_LEN: usize = 552;
const NAMES: std::ops::Range<usize> = 0x000..0x082;
const SERIAL: std::ops::Range<usize> = 0x208..0x20C;
pub const TEMPERATURES: usize = 6;
pub const FANS: usize = 4;
pub const FLOW_INPUT_FAN: usize = 3;

const NAME_LEN: usize = 11;
const MISSING: u16 = 20_000;
const HIGHEST_DECIDEGREES: u16 = 1500;
const HIGHEST_PROFILE: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    WrongLength(usize),
    WrongClock,
    WrongFirmwareName,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength(found) => f.write_str(&trf(
                "expected a status report of {0} bytes, found {1}",
                &[&STATUS_REPORT_LEN, found],
            )),
            Self::WrongClock => f.write_str(&tr("the clock in the status report is out of range")),
            Self::WrongFirmwareName => {
                f.write_str(&tr("the firmware name in the status report cannot be read"))
            }
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Temperature {
    NotConnected,
    Implausible,
    Decidegrees(u16),
}

impl Temperature {
    fn new(raw: u16) -> Self {
        match raw {
            MISSING => Self::NotConnected,
            0..=HIGHEST_DECIDEGREES => Self::Decidegrees(raw),
            _ => Self::Implausible,
        }
    }

    pub fn celsius(self) -> Option<f64> {
        match self {
            Self::Decidegrees(value) => Some(f64::from(value) / 10.0),
            Self::NotConnected | Self::Implausible => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fan {
    pub name: String,
    pub rpm: u16,
    pub highest_rpm: u16,
    pub set_power: u8,
    pub least_power: u8,
    pub pulses: u16,
    pub mode: u16,
    pub sensors: [Option<u8>; 2],
    pub fixed_rpm: u16,
}

impl Fan {
    pub fn set_power_percent(&self) -> f64 {
        f64::from(self.set_power) * 100.0 / 255.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Controller {
    pub start_decidegrees: u16,
    pub full_power_decidegrees: u16,
    pub hysteresis: u8,
    pub target_decidegrees: u16,
    pub delay: u8,
    pub factor: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sensor {
    pub name: String,
    pub temperature: Temperature,
    pub alarm_decidegrees: Option<u16>,
    pub controller: Controller,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub weekday: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchTime {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub day: u8,
    pub duration: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Display {
    pub brightness: u8,
    pub contrast: u8,
    pub light_off: u16,
    pub options: u8,
    pub switch_time: u8,
    pub info_pages: [u8; 4],
    pub language: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alarms {
    pub now: u16,
    pub switches: u16,
    pub flow_limits: [u16; 2],
    pub level_limit: u8,
    pub wave_limit: u8,
    pub shutdown_delay: u8,
    pub relay_seconds: u8,
    pub latest: u8,
    pub stored: [[u8; 6]; 5],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Led {
    pub brightness: u8,
    pub mode: u8,
    pub sensor: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub device_name: String,
    pub flow_name: String,
    pub sensors: [Sensor; TEMPERATURES],
    pub fans: [Fan; FANS],
    pub flow_centilitres: Option<u16>,
    pub flow_impulses: u16,
    pub flow_mode: u16,
    pub heat_watts: [u16; 2],
    pub leds: [Led; 2],
    pub display: Display,
    pub alarms: Alarms,
    pub switch_times: [SwitchTime; 4],
    pub clock: Clock,
    pub relay: u8,
    pub connected_devices: u16,
    pub profile: u8,
    pub firmware_name: String,
    pub system_version: u16,
    pub firmware: u16,
    pub hardware: u16,
    pub serial: u32,
}

struct Bytes<'a>(&'a [u8; STATUS_REPORT_LEN]);

impl Bytes<'_> {
    fn some<const N: usize>(&self, at: usize) -> [u8; N] {
        std::array::from_fn(|n| self.0[at + n])
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_be_bytes(self.some(at))
    }

    fn long(&self, at: usize) -> u32 {
        u32::from_be_bytes(self.some(at))
    }

    fn name(&self, at: usize, len: usize) -> String {
        let letters: String = self.0[at..at + len]
            .iter()
            .take_while(|&&byte| byte != 0)
            .map(|&byte| match byte {
                0x20..=0x7E => char::from(byte),
                0xE1 => 'ä',
                0xE2 => 'ß',
                0xE4 => 'µ',
                0xEF => 'ö',
                0xF5 => 'ü',
                _ => '?',
            })
            .collect();
        letters.trim().to_owned()
    }
}

fn nibbles(byte: u8) -> [Option<u8>; 2] {
    [byte & 0x0F, byte >> 4].map(|sensor| (sensor != 0x0F).then_some(sensor))
}

impl Status {
    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        let whole: &[u8; STATUS_REPORT_LEN] = report
            .try_into()
            .map_err(|_| ParseError::WrongLength(report.len()))?;
        let bytes = Bytes(whole);
        let [hour, minute, second, weekday] = bytes.some(0x171);
        if hour > 23 || minute > 59 || second > 59 || weekday > 6 {
            return Err(ParseError::WrongClock);
        }
        let letters: [u8; 6] = bytes.some(0x1F9);
        let end = letters.iter().position(|&byte| byte == 0).unwrap_or(6);
        let printable = letters[..end]
            .iter()
            .all(|byte| (0x20..=0x7E).contains(byte));
        let firmware_name = bytes.name(0x1F9, 6);
        if !printable || firmware_name.is_empty() {
            return Err(ParseError::WrongFirmwareName);
        }
        let flow = bytes.word(0x1C2);
        Ok(Self {
            device_name: bytes.name(0x079, 9),
            flow_name: bytes.name(0x02C, NAME_LEN),
            sensors: std::array::from_fn(|n| Sensor {
                name: bytes.name(0x037 + NAME_LEN * n, NAME_LEN),
                temperature: Temperature::new(bytes.word(0x1CC + 2 * n)),
                alarm_decidegrees: Some(bytes.word(0x0A1 + 2 * n))
                    .filter(|&limit| limit != MISSING),
                controller: Controller {
                    start_decidegrees: bytes.word(0x0DE + 2 * n),
                    full_power_decidegrees: bytes.word(0x0EA + 2 * n),
                    hysteresis: whole[0x0F6 + n],
                    target_decidegrees: bytes.word(0x0FC + 2 * n),
                    delay: whole[0x108 + n],
                    factor: whole[0x10E + n],
                },
            }),
            fans: std::array::from_fn(|n| Fan {
                name: bytes.name(NAME_LEN * n, NAME_LEN),
                rpm: bytes.word(0x1BA + 2 * n),
                highest_rpm: bytes.word(0x1C4 + 2 * n),
                set_power: whole[0x0C6 + n],
                least_power: whole[0x083 + n],
                pulses: bytes.word(0x087 + 2 * n),
                mode: bytes.word(0x0CA + 2 * n),
                sensors: nibbles(whole[0x0BA + n]),
                fixed_rpm: bytes.word(0x0BE + 2 * n),
            }),
            flow_centilitres: (flow != MISSING).then_some(flow),
            flow_impulses: bytes.word(0x08F),
            flow_mode: bytes.word(0x0D2),
            heat_watts: [bytes.word(0x1B6), bytes.word(0x1B8)],
            leds: std::array::from_fn(|n| Led {
                brightness: whole[0x0D8 + n],
                mode: whole[0x0DA + n],
                sensor: whole[0x0DC + n],
            }),
            display: Display {
                brightness: whole[0x091],
                contrast: whole[0x092],
                light_off: bytes.word(0x093),
                options: whole[0x0AD],
                switch_time: whole[0x0AE],
                info_pages: bytes.some(0x0AF),
                language: bytes.long(0x20C),
            },
            alarms: Alarms {
                now: bytes.word(0x1D8),
                switches: bytes.word(0x114),
                flow_limits: [bytes.word(0x0D4), bytes.word(0x0D6)],
                level_limit: whole[0x0B7],
                wave_limit: whole[0x0B8],
                shutdown_delay: whole[0x116],
                relay_seconds: whole[0x12D],
                latest: whole[0x1DA],
                stored: std::array::from_fn(|n| bytes.some(0x1DB + 6 * n)),
            },
            switch_times: std::array::from_fn(|n| {
                let [hour, minute, second, day, duration] = bytes.some(0x117 + 5 * n);
                SwitchTime {
                    hour,
                    minute,
                    second,
                    day,
                    duration,
                }
            }),
            clock: Clock {
                hour,
                minute,
                second,
                weekday,
            },
            relay: whole[0x12E],
            connected_devices: bytes.word(0x178),
            profile: whole[0x082],
            firmware_name,
            system_version: bytes.word(0x200),
            firmware: bytes.word(0x202),
            hardware: bytes.word(0x206),
            serial: bytes.long(SERIAL.start),
        })
    }

    pub fn introduces(&self) -> bool {
        self.profile <= HIGHEST_PROFILE
    }

    pub fn same_unit(&self, other: &Self) -> bool {
        self.serial == other.serial && self.firmware_name == other.firmware_name
    }

    pub fn flow_unit_unconfirmed(&self) -> bool {
        self.flow_mode & 1 != 0
    }

    pub fn fan_4_measures_flow(&self) -> bool {
        self.flow_mode & 2 != 0
    }

    pub fn fan_rpm(&self, fan: usize) -> Option<u16> {
        (fan != FLOW_INPUT_FAN || !self.fan_4_measures_flow())
            .then(|| self.fans.get(fan).map(|fan| fan.rpm))
            .flatten()
    }

    pub fn flow_litres_per_hour(&self) -> Option<f64> {
        self.flow_centilitres
            .filter(|_| !self.flow_unit_unconfirmed())
            .map(|flow| f64::from(flow) / 100.0)
    }

    pub fn serial_text(&self) -> Option<String> {
        (self.serial != 0).then(|| format!("{:05}-{:05}", self.serial >> 16, self.serial & 0xFFFF))
    }
}

pub fn blank_private(report: &mut [u8]) {
    const AFTER_REPORT_ID: usize = STATUS_REPORT_LEN + 1;
    let starts: &[usize] = match report.len() {
        STATUS_REPORT_LEN => &[0],
        AFTER_REPORT_ID => &[1],
        _ => &[0, 1],
    };
    for start in starts {
        for private in [NAMES, SERIAL] {
            let end = (start + private.end).min(report.len());
            if let Some(bytes) = report.get_mut(start + private.start..end) {
                bytes.fill(0);
            }
        }
    }
}

pub fn revision(version: u16) -> String {
    format!("{}.{:02}", version / 100, version % 100)
}

pub fn made_up(serial: u32) -> [u8; STATUS_REPORT_LEN] {
    let mut report = [0; STATUS_REPORT_LEN];
    let mut put = |at: usize, bytes: &[u8]| report[at..at + bytes.len()].copy_from_slice(bytes);
    for (n, name) in [&b"Radiator"[..], b"Case", b"", b"Pump"].iter().enumerate() {
        put(NAME_LEN * n, name);
        put(0x087 + 2 * n, &2u16.to_be_bytes());
        put(0x0BA + n, &[0xFF]);
    }
    put(0x02C, b"Loop");
    for (n, name) in [&b"Water cold"[..], b"Water warm", b"", b"Air", b"", b""]
        .iter()
        .enumerate()
    {
        put(0x037 + NAME_LEN * n, name);
        put(0x0A1 + 2 * n, &MISSING.to_be_bytes());
    }
    put(0x079, b"aquaero");
    put(0x092, &[200]);
    put(0x0C6, &[128, 102, 0, 255]);
    put(0x171, &[12, 34, 56, 3]);
    for (n, rpm) in [842u16, 655, 0, 1480].iter().enumerate() {
        put(0x1BA + 2 * n, &rpm.to_be_bytes());
    }
    put(0x1C2, &9860u16.to_be_bytes());
    for (n, raw) in [287u16, 312, 245, 238, MISSING, MISSING].iter().enumerate() {
        put(0x1CC + 2 * n, &raw.to_be_bytes());
    }
    put(0x1F9, b"aq4 r1");
    put(0x200, &410u16.to_be_bytes());
    put(0x202, &107u16.to_be_bytes());
    put(0x206, &400u16.to_be_bytes());
    put(SERIAL.start, &serial.to_be_bytes());
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERIAL_12345: u32 = 12345 << 16 | 67;

    fn put(report: &mut [u8], at: usize, value: u16) {
        report[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn a_status_holds_the_readings_under_the_names_stored_on_the_device() {
        let mut report = made_up(SERIAL_12345);
        report[0x037..0x042].copy_from_slice(b"\xF5\xE1\xEF\xE2\xE4 long1");
        report[0x000..0x00B].copy_from_slice(b"  A\0left ov");
        let status = Status::parse(&report).unwrap();
        assert_eq!(status.sensors[0].name, "üäößµ long1");
        assert_eq!(status.sensors[1].name, "Water warm");
        assert_eq!(status.sensors[2].name, "");
        assert_eq!(status.fans[0].name, "A");
        assert_eq!(status.flow_name, "Loop");
        assert_eq!(status.sensors[0].temperature.celsius(), Some(28.7));
        assert_eq!(status.sensors[4].temperature, Temperature::NotConnected);
        assert_eq!(status.fan_rpm(0), Some(842));
        assert_eq!(status.fans[3].set_power_percent(), 100.0);
        assert_eq!(status.flow_litres_per_hour(), Some(98.6));
        assert_eq!(status.serial_text().as_deref(), Some("12345-00067"));
        assert_eq!(revision(status.firmware), "1.07");
        assert_eq!(revision(status.hardware), "4.00");
    }

    #[test]
    fn an_impossible_temperature_is_not_mistaken_for_an_unconnected_sensor() {
        let mut report = made_up(1);
        for raw in [65_500, 1501, 19_999, 20_001, 0xFFF6] {
            put(&mut report, 0x1CC, raw);
            let status = Status::parse(&report).unwrap();
            assert_eq!(status.sensors[0].temperature, Temperature::Implausible);
            assert_eq!(status.sensors[0].temperature.celsius(), None);
        }
        put(&mut report, 0x1CC, 0);
        let status = Status::parse(&report).unwrap();
        assert_eq!(status.sensors[0].temperature.celsius(), Some(0.0));
    }

    #[test]
    fn missing_flow_differs_from_none_and_the_mode_hides_what_is_unconfirmed() {
        let mut report = made_up(1);
        put(&mut report, 0x1C2, 20_000);
        assert_eq!(Status::parse(&report).unwrap().flow_litres_per_hour(), None);
        put(&mut report, 0x1C2, 0);
        let still = Status::parse(&report).unwrap();
        assert_eq!(still.flow_litres_per_hour(), Some(0.0));
        put(&mut report, 0x0D2, 1);
        let unit = Status::parse(&report).unwrap();
        assert!(unit.flow_unit_unconfirmed() && !unit.fan_4_measures_flow());
        assert_eq!(unit.flow_litres_per_hour(), None);
        assert_eq!(unit.fan_rpm(3), Some(1480));
        put(&mut report, 0x0D2, 2);
        let second = Status::parse(&report).unwrap();
        assert_eq!(second.flow_litres_per_hour(), Some(0.0));
        assert_eq!(second.fan_rpm(3), None);
        assert_eq!(second.fan_rpm(2), Some(0));
    }

    #[test]
    fn a_shifted_or_foreign_report_is_refused() {
        let good = made_up(1);
        for len in [0, 551] {
            assert_eq!(
                Status::parse(&good[..len]),
                Err(ParseError::WrongLength(len))
            );
        }
        let mut long = good.to_vec();
        long.push(0);
        assert_eq!(Status::parse(&long), Err(ParseError::WrongLength(553)));
        for (at, value) in [(0x171, 24), (0x172, 60), (0x173, 60), (0x174, 7)] {
            let mut report = good;
            report[at] = value;
            assert_eq!(Status::parse(&report), Err(ParseError::WrongClock));
        }
        for name in [*b"aq4\x01\0\0", *b"aq\xF54\0\0", [0; 6], *b"      "] {
            let mut report = good;
            report[0x1F9..0x1FF].copy_from_slice(&name);
            assert_eq!(Status::parse(&report), Err(ParseError::WrongFirmwareName));
        }
        let mut report = good;
        report[0x082] = 2;
        assert!(!Status::parse(&report).unwrap().introduces());
    }
}
