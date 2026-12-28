pub use crate::catalogue::aquaero_4::USB_PRODUCT_ID;
pub mod alarms;
pub mod controllers;
pub mod timer;

use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;
use std::time::Duration;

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

pub const SETTINGS_LEN: usize = 0x177;
pub const OUTPUT_REPORT_LEN: usize = 1 + SETTINGS_LEN;
const SENSOR_NAMES: usize = 0x037;
const FAN_POWER: usize = 0x0C6;
const FAN_MODES: usize = 0x0CA;
const LED_BRIGHTNESS: usize = 0x0D8;
const LED_MODES: usize = 0x0DA;
const PUMPS: usize = 0x12B;
const RELAY_TIME: usize = 0x12D;
const RELAY: usize = 0x12E;
const BUFFERS_AND_CLOCK: RangeInclusive<usize> = 0x139..=0x174;
const DEVICE_CONTROL: usize = 0x175;
const SCREEN: usize = 0x176;
const MEMORY: usize = 0x177;
const MEMORY_BUSY: u8 = 1 << 5;
const FIXED_POWER: u8 = 0b11;
const FAN_TEST: u8 = 1 << 3;
const LED_FIXED: u8 = 1;
const PUMP_COMMANDS: RangeInclusive<u8> = 40..=75;
const PUMP_FREQUENCY: u8 = 150;
const ALARMS: u16 = 0x7FFF;
const PERMANENT: u8 = 255;
const LONGEST_SWITCHING: u8 = 240;
const MARGIN: i64 = 60;
const DAY: i64 = 24 * 60 * 60;
const WEEK: i64 = 7 * DAY;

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
pub struct HeatInputs {
    pub cold: u8,
    pub warm: u8,
    pub second_flow: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aquastream {
    pub milliamps: u16,
    pub tenths_volt: u16,
    pub tenths_watt: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aquabus {
    pub pumps: [Option<Aquastream>; 2],
    pub level_mm: Option<u8>,
    pub multiswitches: [bool; 2],
    pub unknown: bool,
    pub transmission_error: bool,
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
    pub heat_inputs: [Option<HeatInputs>; 2],
    pub heat_watts: [u16; 2],
    pub leds: [Led; 2],
    pub display: Display,
    pub alarms: Alarms,
    pub switch_times: [SwitchTime; 4],
    pub clock: Clock,
    pub relay: u8,
    pub device_control: u8,
    pub aquabus: Aquabus,
    pub profile: u8,
    pub firmware_name: String,
    pub system_version: u16,
    pub firmware: u16,
    pub hardware: u16,
    pub serial: u32,
    pub settings_mark: u64,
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

    fn aquabus(&self) -> Aquabus {
        let connected = self.word(0x178);
        Aquabus {
            pumps: std::array::from_fn(|n| {
                let at = 0x195 + n * 24;
                (connected & (1 << n) != 0).then(|| Aquastream {
                    milliamps: self.word(at),
                    tenths_volt: self.word(at + 2),
                    tenths_watt: self.long(at + 4),
                })
            }),
            level_mm: (connected & 0x08 != 0).then_some(self.0[0x183]),
            multiswitches: [connected & 0x10 != 0, connected & 0x20 != 0],
            unknown: connected & !0x3B != 0,
            transmission_error: self.0[0x177] & 1 != 0,
        }
    }

    fn name(&self, at: usize, len: usize) -> String {
        decoded(&self.0[at..at + len])
    }
}

fn decoded(name: &[u8]) -> String {
    let letters: String = name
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
            heat_inputs: std::array::from_fn(|n| {
                let [cold, warm] = nibbles(whole[0x0B3 + n]);
                Some(HeatInputs {
                    cold: cold?,
                    warm: warm?,
                    second_flow: whole[0x0B5] & (1 << n) != 0,
                })
            }),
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
            relay: whole[RELAY],
            device_control: whole[DEVICE_CONTROL],
            aquabus: bytes.aquabus(),
            profile: whole[0x082],
            firmware_name,
            system_version: bytes.word(0x200),
            firmware: bytes.word(0x202),
            hardware: bytes.word(0x206),
            serial: bytes.long(SERIAL.start),
            settings_mark: Settings(bytes.some(0)).mark(),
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

    pub fn unknown_flow_bits(&self) -> u16 {
        self.flow_mode & !0b11
    }

    pub fn second_flow_needs_power_check(&self) -> bool {
        let fan = &self.fans[FLOW_INPUT_FAN];
        let fixed = u16::from(FIXED_POWER);
        self.fan_4_measures_flow() && (fan.mode & fixed != fixed || fan.set_power != u8::MAX)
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

    pub fn measured_heat(&self, index: usize) -> Option<u16> {
        let inputs = self.heat_inputs.get(index)?.as_ref()?;
        for input in [inputs.cold, inputs.warm] {
            let sensor = self.sensors.get(usize::from(input))?;
            sensor.temperature.celsius()?;
        }
        if inputs.second_flow {
            if !self.fan_4_measures_flow()
                || self.flow_unit_unconfirmed()
                || self.fans[FLOW_INPUT_FAN].rpm == MISSING
            {
                return None;
            }
        } else {
            self.flow_litres_per_hour()?;
        }
        Some(self.heat_watts[index])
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
    put(0x0B3, &[0xFF, 0xFF]);
    for row in 0..4 {
        put(0x117 + 5 * row, &[0, 0, 0, 10, 10]);
    }
    put(RELAY_TIME, &[8]);
    put(SCREEN, &[1]);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Use,
    Save,
}

impl Command {
    const fn number(self) -> u8 {
        match self {
            Self::Use => 103,
            Self::Save => 102,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeverSent(u8);

impl fmt::Display for NeverSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.0 {
            100 => "flashes the firmware",
            101 => "loads the defaults",
            104 => "reads the aquabus",
            105 => "writes to the aquabus",
            106 | 109 => "drives the display",
            107 => "loads a profile",
            108 => "copies a profile",
            110 => "tests the highest fan speed",
            200 => "erases the firmware",
            _ => "is unknown",
        };
        write!(
            f,
            "Coldplate never sends an aquaero 4 command {}, which {what}",
            self.0
        )
    }
}

impl std::error::Error for NeverSent {}

impl TryFrom<u8> for Command {
    type Error = NeverSent;

    fn try_from(number: u8) -> Result<Self, NeverSent> {
        match number {
            103 => Ok(Self::Use),
            102 => Ok(Self::Save),
            other => Err(NeverSent(other)),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Output([u8; OUTPUT_REPORT_LEN]);

impl Output {
    pub fn new(
        command: Command,
        fresh: &StatusReport,
        names: &[(NamedSensor, StoredName)],
    ) -> Result<Self, Refusal> {
        fresh.may_send()?;
        let settings = fresh.settings().renamed(names);
        let mut report = [0; OUTPUT_REPORT_LEN];
        report[0] = command.number();
        report[1..].copy_from_slice(&settings.0);
        Ok(Self(report))
    }

    pub fn as_report(&self) -> &[u8; OUTPUT_REPORT_LEN] {
        &self.0
    }

    pub fn command(&self) -> Result<Command, NeverSent> {
        self.0[0].try_into()
    }

    pub fn settings(&self) -> Settings {
        Settings(std::array::from_fn(|n| self.0[n + 1]))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    TooLong,
    Letter(char),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => f.write_str(&trf(
                "An aquaero 4 name has at most {0} characters.",
                &[&NAME_LEN],
            )),
            Self::Letter(letter) => f.write_str(&trf(
                "The aquaero 4 has no character “{0}”. Use plain letters, digits, ä, ö, ü, ß or µ.",
                &[letter],
            )),
        }
    }
}

impl std::error::Error for NameError {}

pub type StoredName = [u8; NAME_LEN];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamedSensor(usize);

impl NamedSensor {
    pub fn new(number: usize) -> Option<Self> {
        (number < TEMPERATURES).then_some(Self(number))
    }

    pub fn all() -> impl Iterator<Item = Self> {
        (0..TEMPERATURES).map(Self)
    }

    pub fn number(self) -> usize {
        self.0
    }

    fn name(self) -> std::ops::Range<usize> {
        let at = SENSOR_NAMES + NAME_LEN * self.0;
        at..at + NAME_LEN
    }
}

pub fn stored_name(name: &str) -> Result<StoredName, NameError> {
    let name = name.trim();
    let mut stored = [0; NAME_LEN];
    if name.chars().count() > NAME_LEN {
        return Err(NameError::TooLong);
    }
    for (byte, letter) in stored.iter_mut().zip(name.chars()) {
        *byte = match letter {
            ' '..='~' => letter as u8,
            'ä' => 0xE1,
            'ß' => 0xE2,
            'µ' | 'μ' => 0xE4,
            'ö' => 0xEF,
            'ü' => 0xF5,
            _ => return Err(NameError::Letter(letter)),
        };
    }
    Ok(stored)
}

#[derive(Clone, PartialEq, Eq)]
pub struct Settings([u8; SETTINGS_LEN]);

impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Settings(…)")
    }
}

impl Settings {
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }

    pub fn as_bytes(&self) -> &[u8; SETTINGS_LEN] {
        &self.0
    }

    pub fn profile(&self) -> u8 {
        self.0[0x082]
    }

    pub fn stored_name(&self, sensor: NamedSensor) -> StoredName {
        let at = sensor.name().start;
        std::array::from_fn(|n| self.0[at + n])
    }

    pub fn name(&self, sensor: NamedSensor) -> String {
        decoded(&self.stored_name(sensor))
    }

    pub fn renamed(&self, names: &[(NamedSensor, StoredName)]) -> Self {
        let mut after = self.clone();
        for (sensor, name) in names {
            after.0[sensor.name()].copy_from_slice(name);
        }
        after
    }

    pub fn mark(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        for at in (0..SETTINGS_LEN).filter(|&at| !self.live(at)) {
            (at, self.0[at]).hash(&mut hasher);
        }
        hasher.finish()
    }

    fn live(&self, at: usize) -> bool {
        match at {
            RELAY | SCREEN => true,
            _ if BUFFERS_AND_CLOCK.contains(&at) => true,
            FAN_POWER..FAN_MODES => {
                let mode = self.0[FAN_MODES + 2 * (at - FAN_POWER) + 1];
                mode & FIXED_POWER != FIXED_POWER
            }
            LED_BRIGHTNESS..LED_MODES => self.0[LED_MODES + at - LED_BRIGHTNESS] & LED_FIXED == 0,
            _ => false,
        }
    }

    pub fn holds(&self, expected: &Self) -> bool {
        (0..SETTINGS_LEN).all(|at| self.0[at] == expected.0[at] || self.live(at))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    DeviceControl,
    Pump,
    FanTest(usize),
    Menu,
    UsbDisplay,
    UnknownSwitchTime(usize),
    SwitchTime(usize),
    Alarm(u16),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::DeviceControl => tr(
                "The aquaero reports a device command Coldplate must not send back, because it could reset the memory.",
            ),
            Self::Pump => tr(
                "The aquaero reports a command to an aquastream pump. Sending it back could change the pump.",
            ),
            Self::FanTest(fan) => trf(
                "Fan {0} is being tested at its highest speed. Sending now could start the test again.",
                &[&(fan + 1)],
            ),
            Self::Menu => tr(
                "A menu may be open on the aquaero. Leave it with the set/mode key and try again.",
            ),
            Self::UsbDisplay => tr(
                "A program is using the aquaero’s display. Press the set/mode key on the aquaero and try again.",
            ),
            Self::UnknownSwitchTime(row) => trf(
                "Coldplate cannot read switching time {0} of the aquaero’s relay and does not know when the relay switches.",
                &[&(row + 1)],
            ),
            Self::SwitchTime(row) => trf(
                "The aquaero’s relay switches at about this time (switching time {0}). Try again a few minutes later.",
                &[&(row + 1)],
            ),
            Self::Alarm(alarms) => trf(
                "The aquaero reports an alarm: {0}. Check the cooling first.",
                &[&alarm_names(*alarms)],
            ),
        };
        f.write_str(&text)
    }
}

fn alarm_names(alarms: u16) -> String {
    let names: Vec<String> = (0..15)
        .filter(|bit| alarms & 1 << bit != 0)
        .map(|bit| match bit {
            0..=3 => trf("Fan {0}", &[&(bit + 1)]),
            4 => tr("Temperature"),
            5 | 6 => trf("Flow {0}", &[&(bit - 4)]),
            7 => tr("Fill level"),
            // i18n: an alarm source of the aquaero 4 for an acoustic wave sensor, named as on the device
            8 => tr("Wave"),
            9 | 10 => trf("Pump {0}", &[&(bit - 8)]),
            _ => trf("Unknown alarm {0}", &[&(bit + 1)]),
        })
        .collect();
    names.join(", ")
}

impl SwitchTime {
    fn known(self) -> bool {
        self.day <= 10
            && self.hour <= 23
            && self.minute <= 59
            && self.second <= 59
            && self.duration != 0
    }

    fn close_to(self, clock: Clock) -> bool {
        let seconds = |hour, minute, second| {
            i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second)
        };
        let now = i64::from(clock.weekday) * DAY + seconds(clock.hour, clock.minute, clock.second);
        let lasts = if self.duration > LONGEST_SWITCHING {
            0
        } else {
            i64::from(self.duration)
        };
        let on = |weekday: u8| match self.day {
            7 => true,
            8 => (1..=5).contains(&weekday),
            9 => matches!(weekday, 0 | 6),
            10 => false,
            day => day == weekday,
        };
        (0..7).filter(|&weekday| on(weekday)).any(|weekday| {
            let start = i64::from(weekday) * DAY + seconds(self.hour, self.minute, self.second);
            (now - (start - MARGIN)).rem_euclid(WEEK) <= lasts + 2 * MARGIN
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct StatusReport {
    bytes: [u8; STATUS_REPORT_LEN],
    pub status: Status,
}

impl StatusReport {
    pub fn parse(report: &[u8]) -> Result<Self, ParseError> {
        let status = Status::parse(report)?;
        let bytes = report
            .try_into()
            .map_err(|_| ParseError::WrongLength(report.len()))?;
        Ok(Self { bytes, status })
    }

    pub fn as_report(&self) -> &[u8; STATUS_REPORT_LEN] {
        &self.bytes
    }

    pub fn settings(&self) -> Settings {
        Settings(std::array::from_fn(|n| self.bytes[n]))
    }

    pub fn saving(&self) -> bool {
        self.bytes[MEMORY] & MEMORY_BUSY != 0
    }

    pub fn alarm(&self) -> bool {
        self.status.alarms.now & ALARMS != 0
    }

    pub fn alarm_wait(&self) -> Duration {
        let relay = match self.bytes[RELAY_TIME] {
            PERMANENT => 0,
            seconds => u64::from(seconds),
        };
        Duration::from_secs(relay + MARGIN.unsigned_abs())
    }

    pub fn may_send(&self) -> Result<(), Refusal> {
        if self.alarm() {
            return Err(Refusal::Alarm(self.status.alarms.now & ALARMS));
        }
        if self.bytes[DEVICE_CONTROL] > 1 {
            return Err(Refusal::DeviceControl);
        }
        if self.bytes[PUMPS..PUMPS + 2]
            .iter()
            .any(|pump| PUMP_COMMANDS.contains(pump) || *pump == PUMP_FREQUENCY)
        {
            return Err(Refusal::Pump);
        }
        if let Some(fan) = (0..FANS).find(|n| self.bytes[FAN_MODES + 2 * n + 1] & FAN_TEST != 0) {
            return Err(Refusal::FanTest(fan));
        }
        match self.bytes[SCREEN] {
            0 => return Err(Refusal::Menu),
            255 => return Err(Refusal::UsbDisplay),
            _ => {}
        }
        let times = self.status.switch_times;
        if let Some(row) = times.iter().position(|time| !time.known()) {
            return Err(Refusal::UnknownSwitchTime(row));
        }
        if let Some(row) = times
            .iter()
            .position(|time| time.close_to(self.status.clock))
        {
            return Err(Refusal::SwitchTime(row));
        }
        Ok(())
    }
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
    fn a_second_flow_sensor_needs_fixed_full_power_on_fan_four() {
        let mut report = made_up(1);
        let cases = [
            (3, 255, false),
            (3, 254, true),
            (0, 255, true),
            (2, 255, true),
        ];
        for (mode, power, warn) in cases {
            report[0x0C9] = power;
            report[0x0D1] = mode;
            report[0x0D3] = 2;
            let second = Status::parse(&report).unwrap();
            assert_eq!(second.second_flow_needs_power_check(), warn);
            report[0x0D3] = 0;
            let fan = Status::parse(&report).unwrap();
            assert!(!fan.second_flow_needs_power_check());
        }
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
    fn power_measurements_follow_their_own_temperature_pair_and_flow_input() {
        let mut report = made_up(1);
        report[0x0B3..=0x0B5].copy_from_slice(&[0x10, 0x23, 2]);
        put(&mut report, 0x1B6, 287);
        put(&mut report, 0x1B8, 76);
        let watts = |report: &[u8]| {
            let status = Status::parse(report).unwrap();
            [0, 1].map(|n| status.measured_heat(n))
        };
        assert_eq!(watts(&report), [Some(287), None]);
        put(&mut report, 0x0D2, 2);
        assert_eq!(watts(&report), [Some(287), Some(76)]);
        put(&mut report, 0x1C2, MISSING);
        assert_eq!(watts(&report), [None, Some(76)]);
        report[0x0B5] = 1;
        assert_eq!(watts(&report), [Some(287), None]);
        put(&mut report, 0x1C2, 0);
        put(&mut report, 0x1C0, MISSING);
        assert_eq!(watts(&report), [None, Some(76)]);
        put(&mut report, 0x1C0, 0);
        put(&mut report, 0x1B6, 0);
        assert_eq!(watts(&report), [Some(0), Some(76)]);
        put(&mut report, 0x0D2, 3);
        assert_eq!(watts(&report), [None, None]);
    }

    #[test]
    fn an_unassigned_pair_is_absent_and_unknown_or_missing_temperatures_hide_watts() {
        let mut report = made_up(1);
        put(&mut report, 0x1B8, 257);
        for pair in [0xFF, 0xF0, 0x1F] {
            report[0x0B4] = pair;
            let status = Status::parse(&report).unwrap();
            assert_eq!(status.heat_inputs[1], None);
            assert_eq!(status.measured_heat(1), None);
        }
        for unknown in 6..=14 {
            for pair in [0x10 | unknown, unknown << 4] {
                report[0x0B4] = pair;
                let status = Status::parse(&report).unwrap();
                assert!(status.heat_inputs[1].is_some());
                assert_eq!(status.measured_heat(1), None);
            }
        }
        for pair in [0x14, 0x50] {
            report[0x0B4] = pair;
            assert_eq!(Status::parse(&report).unwrap().measured_heat(1), None);
        }
        report[0x0B4] = 0x10;
        put(&mut report, 0x1CE, 1501);
        assert_eq!(Status::parse(&report).unwrap().measured_heat(1), None);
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

    fn fresh(edit: impl FnOnce(&mut [u8])) -> StatusReport {
        let mut report = made_up(SERIAL_12345);
        edit(&mut report);
        StatusReport::parse(&report).unwrap()
    }

    fn refused(edit: impl FnOnce(&mut [u8])) -> Option<Refusal> {
        let report = fresh(edit);
        let [change, save] =
            [Command::Use, Command::Save].map(|command| Output::new(command, &report, &[]).err());
        assert_eq!(change, save);
        change
    }

    #[test]
    fn a_rename_changes_only_the_bytes_of_that_name() {
        let before = fresh(|report| {
            for (n, byte) in report[0x0F6..0x117].iter_mut().enumerate() {
                *byte = n as u8 ^ 0x5A;
            }
            report[0x082] = 1;
            report[0x02C..0x030].copy_from_slice(&[0xFF, 0x80, 0, 7]);
        });
        let name = stored_name(" Kühler Süd ").unwrap();
        let second = NamedSensor::new(1).unwrap();
        assert_eq!(NamedSensor::new(TEMPERATURES), None);
        let sent = Output::new(Command::Use, &before, &[(second, name)]).unwrap();
        assert_eq!(sent.as_report()[0], 103);
        assert_eq!(sent.settings().name(second), "Kühler Süd");
        for (n, (new, old)) in sent.as_report()[1..]
            .iter()
            .zip(before.as_report())
            .enumerate()
        {
            assert!(new == old || (0x042..0x04D).contains(&n), "{n:#x}");
        }
        let save = Output::new(Command::Save, &before, &[]).unwrap();
        assert_eq!(save.as_report()[0], 102);
        assert_eq!(save.as_report()[1..], before.as_report()[..0x177]);
        assert_eq!(stored_name("Twelve chars"), Err(NameError::TooLong));
        assert_eq!(stored_name("12 €"), Err(NameError::Letter('€')));
    }

    #[test]
    fn only_the_two_commands_exist() {
        let allowed: Vec<u8> = (0..=255)
            .filter(|&n| Command::try_from(n).is_ok())
            .collect();
        assert_eq!(allowed, [102, 103]);
        for number in [100, 101, 104, 105, 106, 107, 108, 109, 110, 200] {
            let refusal = Command::try_from(number).unwrap_err().to_string();
            assert!(refusal.contains(&number.to_string()) && !refusal.contains("unknown"));
        }
    }

    #[test]
    fn a_state_the_echo_could_disturb_is_refused() {
        assert_eq!(refused(|_| ()), None);
        assert_eq!(refused(|r| r[0x175] = 1), None);
        for value in [2, 3, 255] {
            assert_eq!(refused(|r| r[0x175] = value), Some(Refusal::DeviceControl));
        }
        for at in [0x12B, 0x12C] {
            for value in [40, 41, 75, 150] {
                assert_eq!(refused(|r| r[at] = value), Some(Refusal::Pump));
            }
            for value in [39, 76, 149, 151] {
                assert_eq!(refused(|r| r[at] = value), None);
            }
        }
        for (fan, at) in [0x0CB, 0x0CD, 0x0CF, 0x0D1].into_iter().enumerate() {
            assert_eq!(refused(|r| r[at] = 8), Some(Refusal::FanTest(fan)));
            assert_eq!(refused(|r| r[at] = 0xF7 & !3), None);
        }
        assert_eq!(refused(|r| r[0x176] = 0), Some(Refusal::Menu));
        assert_eq!(refused(|r| r[0x176] = 255), Some(Refusal::UsbDisplay));
        assert_eq!(
            refused(|r| put(r, 0x1D8, 1 << 14)),
            Some(Refusal::Alarm(1 << 14))
        );
        assert_eq!(refused(|r| put(r, 0x1D8, 1 << 15)), None);
        assert_eq!(
            alarm_names(1 | 1 << 4 | 1 << 10 | 1 << 11),
            "Fan 1, Temperature, Pump 2, Unknown alarm 12"
        );
    }

    #[test]
    fn a_switching_time_is_kept_clear_of_from_a_minute_before_to_a_minute_after() {
        let at = |time: [u8; 5], clock: [u8; 4]| {
            refused(|r| {
                r[0x121..0x126].copy_from_slice(&time);
                r[0x171..0x175].copy_from_slice(&clock);
            })
        };
        let close = Some(Refusal::SwitchTime(2));
        let ten = [12, 0, 0, 3, 10];
        assert_eq!(at(ten, [11, 58, 59, 3]), None);
        assert_eq!(at(ten, [11, 59, 0, 3]), close);
        assert_eq!(at(ten, [12, 1, 10, 3]), close);
        assert_eq!(at(ten, [12, 1, 11, 3]), None);
        assert_eq!(at(ten, [12, 0, 0, 4]), None);
        for permanent in [241, 255] {
            assert_eq!(at([12, 0, 0, 3, permanent], [12, 1, 0, 3]), close);
            assert_eq!(at([12, 0, 0, 3, permanent], [12, 1, 1, 3]), None);
        }
        let sunday_midnight = [0, 0, 30, 0, 240];
        assert_eq!(at(sunday_midnight, [23, 59, 30, 6]), close);
        assert_eq!(at(sunday_midnight, [23, 59, 29, 6]), None);
        for (day, on, off) in [(8, 1, 0), (8, 5, 6), (9, 0, 1), (9, 6, 5)] {
            assert_eq!(at([12, 0, 0, day, 10], [12, 0, 0, on]), close);
            assert_eq!(at([12, 0, 0, day, 10], [12, 0, 0, off]), None);
        }
        assert_eq!(at([12, 0, 0, 7, 10], [12, 0, 0, 2]), close);
        assert_eq!(at([12, 0, 0, 10, 10], [12, 0, 0, 2]), None);
        for unknown in [
            [24, 0, 0, 1, 9],
            [0, 60, 0, 1, 9],
            [0, 0, 60, 1, 9],
            [0, 0, 0, 11, 9],
            [0, 0, 0, 10, 0],
        ] {
            assert_eq!(
                at(unknown, [12, 0, 0, 3]),
                Some(Refusal::UnknownSwitchTime(2))
            );
        }
    }

    #[test]
    fn a_check_after_sending_overlooks_what_the_aquaero_changes_itself() {
        let before = fresh(|_| ()).settings();
        for at in [0x0C6, 0x0D8, 0x12E, 0x139, 0x170, 0x171, 0x176] {
            let after = fresh(|r| r[at] = 3).settings();
            assert!(after.holds(&before), "{at:#x}");
            assert_eq!(after.mark(), before.mark(), "{at:#x}");
        }
        for at in [0x037, 0x082, 0x0CB, 0x0DA, 0x12D, 0x12F, 0x138, 0x175] {
            let after = fresh(|r| r[at] ^= 1).settings();
            assert!(!after.holds(&before), "{at:#x}");
            assert_ne!(after.mark(), before.mark(), "{at:#x}");
        }
        let fixed = |r: &mut [u8]| {
            r[0x0CB] = 3;
            r[0x0DA] = 1;
        };
        let before = fresh(fixed).settings();
        for at in [0x0C6, 0x0D8] {
            let after = fresh(|r| {
                fixed(r);
                r[at] = 9;
            });
            assert!(!after.settings().holds(&before), "{at:#x}");
        }
    }
}
