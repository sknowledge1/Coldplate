// Parts of this file are derived from aquacontrol (https://github.com/raffaele-90/aquacontrol,
// commit 2299824), Copyright Raffaele Schiavone, licensed GPL-3.0.

use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use crate::hid_descriptor::{self, ReportKind};

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf001;
pub const USB_INTERFACE: u8 = 2;

pub const SETTINGS_REPORT_ID: u8 = 0x0B;
pub const SETTINGS_REPORT_LEN: usize = 2707;

pub const COMMAND_REPORT_ID: u8 = 0x06;
pub const COMMAND_REPORT_LEN: usize = 7;
const SAVE_REPORT: [u8; COMMAND_REPORT_LEN] = [COMMAND_REPORT_ID, 0x00, 0x02, 0, 0, 0, 0];
const SPEED_COMMAND_FIRST: u8 = 0x64;
const SPEED_AUTO: u16 = 0xFFFF;

pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_MIN_LEN: usize = 871;
const STRUCTURE_OFFSET: usize = 0x05;
pub const FIRMWARE_OFFSET: usize = 0x0B;
const HARDWARE_OFFSET: usize = 0x0F;
pub const STRUCTURE_VERSION: u16 = 1200;
const HARDWARE_AQUAERO_5: u16 = 5600;
const HARDWARE_AQUAERO_6: u16 = 6000;
pub const READINGS_STATUS_LEN: usize = 871;
const TEMPERATURE_COUNT: usize = 8;
const AMPLIFIER_COUNT: usize = 12;
const FLOW_COUNT: usize = 14;
const FAN_COUNT: usize = 12;
const TEMPERATURE_START: usize = 0x65;
const AMPLIFIER_START: usize = 0xBD;
const FLOW_START: usize = 0xF9;
const FAN_RECORD_START: usize = 0x167;
const FAN_RECORD_LEN: usize = 12;
const NO_SENSOR: u16 = 0x7FFF;
const NO_FAN: u16 = 0xFFFF;

pub const OUTPUT_COUNT: usize = 4;

const OUTPUT_MODE_OFFSETS: [usize; OUTPUT_COUNT] = [539, 559, 579, 599];
const MODE_POWER: u8 = 0x00;
const MODE_SPEED: u8 = 0x01;
const MODE_PWM: u8 = 0x02;
pub const FLAG_HOLD_MINIMUM_POWER: u8 = 0x01;
pub const FLAG_FUSE: u8 = 0x02;
pub const FLAG_START_BOOST: u8 = 0x04;

const SETTINGS_STRUCTURE_OFFSET: usize = 0x01;
const SETTINGS_OPEN_BYTES: std::ops::RangeInclusive<usize> = 0x03..=0x06;
const FAN_BLOCK_START: usize = 0x20C;
const FAN_BLOCK_LEN: usize = 20;
const MIN_POWER_OFFSET: usize = 0x04;
const MAX_POWER_OFFSET: usize = 0x06;
const CONTROLLER_OFFSET: usize = 0x10;
const PRESET_START: usize = 0x55C;
const CONTROLLER_PID: u16 = 0x40;
const CONTROLLER_TWO_POINT: u16 = 0x48;
const CONTROLLER_CURVE: u16 = 0x58;
const CONTROLLER_PRESET: u16 = 0x5C;
const CONTROLLER_END: u16 = 0x7C;
const CONTROLLER_NONE: u16 = 0xFFFF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Dc,
    Pwm,
}

impl OutputMode {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            MODE_POWER | MODE_SPEED => Some(Self::Dc),
            MODE_PWM => Some(Self::Pwm),
            _ => None,
        }
    }

    fn applied_to(self, byte: u8) -> Option<u8> {
        match (self, byte) {
            (Self::Dc, MODE_PWM) => Some(MODE_POWER),
            (Self::Dc, MODE_POWER | MODE_SPEED) => Some(byte),
            (Self::Pwm, MODE_POWER | MODE_PWM) => Some(MODE_PWM),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Dc => "dc",
            Self::Pwm => "pwm",
        }
    }

    pub fn from_key(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "dc" => Some(Self::Dc),
            "pwm" => Some(Self::Pwm),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Aquaero5,
    Aquaero6,
}

impl Model {
    fn from_hardware(version: u16) -> Option<Self> {
        match version {
            HARDWARE_AQUAERO_5 => Some(Self::Aquaero5),
            HARDWARE_AQUAERO_6 => Some(Self::Aquaero6),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Aquaero5 => "aquaero 5",
            Self::Aquaero6 => "aquaero 6",
        }
    }

    pub fn can_pwm(self, index: usize) -> bool {
        match self {
            Self::Aquaero5 => index == OUTPUT_COUNT - 1,
            Self::Aquaero6 => index < OUTPUT_COUNT,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    WrongLength {
        expected: usize,
        found: usize,
    },
    DescribedLength {
        expected: usize,
        found: Option<usize>,
    },
    DescribedCommand {
        found: Option<usize>,
    },
    WrongReportId {
        expected: u8,
        found: u8,
    },
    NoSuchOutput {
        index: usize,
    },
    UnknownMode {
        index: usize,
        found: u8,
    },
    SpeedRegulated {
        index: usize,
    },
    ShortStatus {
        found: usize,
    },
    Structure {
        found: u16,
    },
    UnknownHardware {
        found: u16,
    },
    ReadingsLength {
        found: usize,
    },
    ReadingsStructure {
        found: u16,
    },
    NoPwm {
        index: usize,
        model: Model,
    },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hex = |byte: u8| format!("{byte:#04x}");
        let text = match *self {
            // i18n: error reason; {n} and {0} are byte counts
            Self::WrongLength { expected, found } => trn(
                "the aquaero sent a report 0x0b of {n} byte, not {0}",
                "the aquaero sent a report 0x0b of {n} bytes, not {0}",
                found,
                &[&expected],
            ),
            Self::DescribedLength {
                expected,
                found: Some(found),
            } => {
                // i18n: error reason; {n} and {0} are byte counts
                trn(
                    "this aquaero describes its report 0x0b as {n} byte, not {0}: its firmware may lay the settings out differently",
                    "this aquaero describes its report 0x0b as {n} bytes, not {0}: its firmware may lay the settings out differently",
                    found,
                    &[&expected],
                )
            }
            Self::DescribedLength {
                expected,
                found: None,
            } => {
                // i18n: error reason
                trn(
                    "the length of this aquaero's report 0x0b could not be read from its report descriptor, so it cannot be checked against {n} byte",
                    "the length of this aquaero's report 0x0b could not be read from its report descriptor, so it cannot be checked against {n} bytes",
                    expected,
                    &[],
                )
            }
            // i18n: error reason
            Self::DescribedCommand { found: Some(found) } => trn(
                "this aquaero describes its output report 0x06 as {n} byte, not 7: its firmware may take other commands",
                "this aquaero describes its output report 0x06 as {n} bytes, not 7: its firmware may take other commands",
                found,
                &[],
            ),
            Self::DescribedCommand { found: None } => {
                // i18n: error reason
                tr("this aquaero's report descriptor does not give output report 0x06 as 7 bytes")
            }
            // i18n: error reason; {0} and {1} are report IDs such as 0x0b
            Self::WrongReportId { expected, found } => trf(
                "expected report ID {0}, found {1}",
                &[&hex(expected), &hex(found)],
            ),
            // i18n: error reason; {0} is a number; output1 and output4 are names typed on the command line
            Self::NoSuchOutput { index } => trf(
                "there is no output{0}: the aquaero has output1 to output4",
                &[&(index + 1)],
            ),
            // i18n: error reason; {0} is the output's number, {1} a byte such as 0x05
            Self::UnknownMode { index, found } => trf(
                "output{0} holds mode byte {1}, which Coldplate does not know (it knows 0x00, 0x01 and 0x02)",
                &[&(index + 1), &hex(found)],
            ),
            // i18n: error reason; {0} is the output's number
            Self::SpeedRegulated { index } => trf(
                "output{0} regulates speed (mode byte 0x01), and Coldplate knows no mode byte for PWM with speed regulation. Choose power control for it on the aquaero first",
                &[&(index + 1)],
            ),
            // i18n: error reason
            Self::ShortStatus { found } => trn(
                "the aquaero sent a status report of {n} byte, shorter than the 871 Coldplate reads",
                "the aquaero sent a status report of {n} bytes, shorter than the 871 Coldplate reads",
                found,
                &[],
            ),
            // i18n: error reason; {0} is a version number such as 1013
            Self::Structure { found } => trf(
                "this aquaero's data has structure version {0}; Coldplate writes only to structure version 1200 (firmware 2007 to 2104)",
                &[&found],
            ),
            // i18n: error reason; {0} is a number such as 5600
            Self::UnknownHardware { found } => trf(
                "this aquaero gives hardware version {0}; Coldplate writes only to an aquaero 5 (5600) or aquaero 6 (6000)",
                &[&found],
            ),
            // i18n: error reason
            Self::ReadingsLength { found } => trn(
                "the aquaero sent a status report of {n} byte; Coldplate reads readings only from the 871-byte one of firmware 2007 to 2099",
                "the aquaero sent a status report of {n} bytes; Coldplate reads readings only from the 871-byte one of firmware 2007 to 2099",
                found,
                &[],
            ),
            // i18n: error reason; {0} is a version number such as 1013
            Self::ReadingsStructure { found } => trf(
                "this aquaero's status report has structure version {0}; Coldplate reads readings only from structure version 1200",
                &[&found],
            ),
            // i18n: error reason; {0} is a model name such as "aquaero 5", {1} an output's number
            Self::NoPwm { index, model } => trf(
                "the {0} can drive only output4 with PWM, so output{1} stays DC",
                &[&model.name(), &(index + 1)],
            ),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for SettingsError {}

pub fn described_length(descriptor: &[u8]) -> Option<usize> {
    hid_descriptor::report_len(descriptor, ReportKind::Feature, SETTINGS_REPORT_ID)
}

pub fn check_commands(descriptor: &[u8]) -> Result<(), SettingsError> {
    match hid_descriptor::report_len(descriptor, ReportKind::Output, COMMAND_REPORT_ID) {
        Some(COMMAND_REPORT_LEN) => Ok(()),
        found => Err(SettingsError::DescribedCommand { found }),
    }
}

pub fn check_writable(descriptor: &[u8]) -> Result<(), SettingsError> {
    match described_length(descriptor) {
        Some(SETTINGS_REPORT_LEN) => check_commands(descriptor),
        found => Err(SettingsError::DescribedLength {
            expected: SETTINGS_REPORT_LEN,
            found,
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub structure: u16,
    pub firmware: u16,
    pub hardware: u16,
}

impl Status {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        if report.first() != Some(&STATUS_REPORT_ID) {
            return Err(SettingsError::WrongReportId {
                expected: STATUS_REPORT_ID,
                found: report.first().copied().unwrap_or_default(),
            });
        }
        if report.len() < STATUS_MIN_LEN {
            return Err(SettingsError::ShortStatus {
                found: report.len(),
            });
        }
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        Ok(Self {
            structure: word(STRUCTURE_OFFSET),
            firmware: word(FIRMWARE_OFFSET),
            hardware: word(HARDWARE_OFFSET),
        })
    }

    pub fn model(&self) -> Option<Model> {
        Model::from_hardware(self.hardware)
    }

    pub fn writable_model(&self) -> Result<Model, SettingsError> {
        if self.structure != STRUCTURE_VERSION {
            return Err(SettingsError::Structure {
                found: self.structure,
            });
        }
        self.model().ok_or(SettingsError::UnknownHardware {
            found: self.hardware,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanReading {
    pub rpm: u16,
    pub power_centipercent: u16,
    pub voltage_centivolts: u16,
    pub current_milliamps: u16,
    pub power_centiwatts: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    pub temperatures: [Option<i16>; TEMPERATURE_COUNT],
    pub amplifiers: [Option<i16>; AMPLIFIER_COUNT],
    pub flows: [Option<u16>; FLOW_COUNT],
    pub fans: [Option<FanReading>; FAN_COUNT],
}

impl Readings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        let status = Status::from_report(report)?;
        if report.len() != READINGS_STATUS_LEN {
            return Err(SettingsError::ReadingsLength {
                found: report.len(),
            });
        }
        if status.structure != STRUCTURE_VERSION {
            return Err(SettingsError::ReadingsStructure {
                found: status.structure,
            });
        }
        let word = |offset: usize| u16::from_be_bytes([report[offset], report[offset + 1]]);
        let sensor = |offset: usize| Some(word(offset)).filter(|&raw| raw != NO_SENSOR);
        let temperature = |offset: usize| sensor(offset).map(|raw| raw as i16);
        Ok(Self {
            temperatures: std::array::from_fn(|n| temperature(TEMPERATURE_START + 2 * n)),
            amplifiers: std::array::from_fn(|n| temperature(AMPLIFIER_START + 2 * n)),
            flows: std::array::from_fn(|n| sensor(FLOW_START + 2 * n)),
            fans: std::array::from_fn(|n| {
                let record = FAN_RECORD_START + FAN_RECORD_LEN * n;
                Some(word(record))
                    .filter(|&rpm| rpm != NO_FAN)
                    .map(|rpm| FanReading {
                        rpm,
                        power_centipercent: word(record + 2),
                        voltage_centivolts: word(record + 4),
                        current_milliamps: word(record + 6),
                        power_centiwatts: word(record + 8),
                    })
            }),
        })
    }

    pub fn to_report(&self, firmware: u16, hardware: u16) -> Vec<u8> {
        let mut report = vec![0u8; READINGS_STATUS_LEN];
        report[0] = STATUS_REPORT_ID;
        let mut put = |offset: usize, word: u16| {
            report[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
        };
        put(STRUCTURE_OFFSET, STRUCTURE_VERSION);
        put(FIRMWARE_OFFSET, firmware);
        put(HARDWARE_OFFSET, hardware);
        let sensor = |value: Option<u16>| value.unwrap_or(NO_SENSOR);
        for (n, value) in self.temperatures.iter().enumerate() {
            put(
                TEMPERATURE_START + 2 * n,
                sensor(value.map(|raw| raw as u16)),
            );
        }
        for (n, value) in self.amplifiers.iter().enumerate() {
            put(AMPLIFIER_START + 2 * n, sensor(value.map(|raw| raw as u16)));
        }
        for (n, value) in self.flows.iter().enumerate() {
            put(FLOW_START + 2 * n, sensor(*value));
        }
        for (n, fan) in self.fans.iter().enumerate() {
            let record = FAN_RECORD_START + FAN_RECORD_LEN * n;
            let fan = fan.unwrap_or(FanReading {
                rpm: NO_FAN,
                power_centipercent: 10_000,
                voltage_centivolts: 0,
                current_milliamps: 0,
                power_centiwatts: 0,
            });
            put(record, fan.rpm);
            put(record + 2, fan.power_centipercent);
            put(record + 4, fan.voltage_centivolts);
            put(record + 6, fan.current_milliamps);
            put(record + 8, fan.power_centiwatts);
        }
        report
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

impl Settings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        if report.len() != SETTINGS_REPORT_LEN {
            return Err(SettingsError::WrongLength {
                expected: SETTINGS_REPORT_LEN,
                found: report.len(),
            });
        }
        if report[0] != SETTINGS_REPORT_ID {
            return Err(SettingsError::WrongReportId {
                expected: SETTINGS_REPORT_ID,
                found: report[0],
            });
        }
        Ok(Self {
            report: report.to_vec(),
        })
    }

    pub fn as_report(&self) -> &[u8] {
        &self.report
    }

    pub fn open_bytes(&self) -> &[u8] {
        &self.report[SETTINGS_OPEN_BYTES]
    }

    pub fn mode_byte(&self, index: usize) -> Option<u8> {
        OUTPUT_MODE_OFFSETS
            .get(index)
            .map(|&offset| self.report[offset])
    }

    pub fn flags(&self, index: usize) -> Option<u8> {
        OUTPUT_MODE_OFFSETS
            .get(index)
            .map(|&offset| self.report[offset - 1])
    }

    pub fn regulates_speed(&self, index: usize) -> Result<bool, SettingsError> {
        self.mode(index)?;
        Ok(self.mode_byte(index) == Some(MODE_SPEED))
    }

    pub fn mode(&self, index: usize) -> Result<OutputMode, SettingsError> {
        let found = self
            .mode_byte(index)
            .ok_or(SettingsError::NoSuchOutput { index })?;
        OutputMode::from_byte(found).ok_or(SettingsError::UnknownMode { index, found })
    }

    pub fn with_modes(
        &self,
        changes: &[(usize, OutputMode)],
        model: Model,
    ) -> Result<Self, SettingsError> {
        for index in 0..OUTPUT_COUNT {
            self.mode(index)?;
        }
        let mut after = self.clone();
        for &(index, mode) in changes {
            let offset = *OUTPUT_MODE_OFFSETS
                .get(index)
                .ok_or(SettingsError::NoSuchOutput { index })?;
            if mode == OutputMode::Pwm && !model.can_pwm(index) {
                return Err(SettingsError::NoPwm { index, model });
            }
            let found = after.report[offset];
            after.report[offset] = mode.applied_to(found).ok_or(if found == MODE_SPEED {
                SettingsError::SpeedRegulated { index }
            } else {
                SettingsError::UnknownMode { index, found }
            })?;
        }
        Ok(after)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controller {
    Preset { number: u16, hundredths: u16 },
    Pid,
    TwoPoint,
    Curve,
    None,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputControl {
    pub min_power: u16,
    pub max_power: u16,
    pub id: u16,
    pub controller: Controller,
}

impl Settings {
    fn word(&self, offset: usize) -> u16 {
        u16::from_be_bytes([self.report[offset], self.report[offset + 1]])
    }

    pub fn output_controls(&self) -> Option<[OutputControl; OUTPUT_COUNT]> {
        if self.word(SETTINGS_STRUCTURE_OFFSET) != STRUCTURE_VERSION {
            return None;
        }
        Some(std::array::from_fn(|index| {
            let block = FAN_BLOCK_START + index * FAN_BLOCK_LEN;
            let id = self.word(block + CONTROLLER_OFFSET);
            let controller = match id {
                CONTROLLER_PID..CONTROLLER_TWO_POINT => Controller::Pid,
                CONTROLLER_TWO_POINT..CONTROLLER_CURVE => Controller::TwoPoint,
                CONTROLLER_CURVE..CONTROLLER_PRESET => Controller::Curve,
                CONTROLLER_PRESET..CONTROLLER_END => {
                    let slot = id - CONTROLLER_PRESET;
                    Controller::Preset {
                        number: slot + 1,
                        hundredths: self.word(PRESET_START + 2 * usize::from(slot)),
                    }
                }
                CONTROLLER_NONE => Controller::None,
                _ => Controller::Unknown,
            };
            OutputControl {
                min_power: self.word(block + MIN_POWER_OFFSET),
                max_power: self.word(block + MAX_POWER_OFFSET),
                id,
                controller,
            }
        }))
    }
}

pub fn shared_controllers(controls: &[OutputControl]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, control) in controls.iter().enumerate() {
        if control.controller == Controller::None
            || groups.iter().any(|group| group.contains(&index))
        {
            continue;
        }
        let group: Vec<usize> = (index..controls.len())
            .filter(|&other| controls[other].id == control.id)
            .collect();
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanSpeed {
    Hundredths(u16),
    Auto,
}

impl FanSpeed {
    pub fn percent(percent: f64) -> Option<Self> {
        (0.0..=100.0)
            .contains(&percent)
            .then(|| Self::Hundredths((percent * 100.0).round() as u16))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Feature,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlReport {
    bytes: [u8; COMMAND_REPORT_LEN],
    transport: Transport,
}

impl ControlReport {
    pub fn save() -> Self {
        Self {
            bytes: SAVE_REPORT,
            transport: Transport::Feature,
        }
    }

    pub fn after_write(save: bool) -> Option<Self> {
        save.then(Self::save)
    }

    pub fn speed(index: usize, speed: FanSpeed) -> Result<Self, SettingsError> {
        if index >= OUTPUT_COUNT {
            return Err(SettingsError::NoSuchOutput { index });
        }
        let value = match speed {
            FanSpeed::Hundredths(value) => value.min(10_000),
            FanSpeed::Auto => SPEED_AUTO,
        };
        let [high, low] = value.to_be_bytes();
        Ok(Self {
            bytes: [
                COMMAND_REPORT_ID,
                0x00,
                SPEED_COMMAND_FIRST + index as u8,
                0x00,
                0x00,
                high,
                low,
            ],
            transport: Transport::Output,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn transport(&self) -> Transport {
        self.transport
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Vec<u8> {
        let mut report: Vec<u8> = (0..SETTINGS_REPORT_LEN)
            .map(|i| (i * 7 % 251) as u8)
            .collect();
        report[0] = SETTINGS_REPORT_ID;
        report[OUTPUT_MODE_OFFSETS[0]] = MODE_SPEED;
        report[OUTPUT_MODE_OFFSETS[1]] = MODE_PWM;
        report[OUTPUT_MODE_OFFSETS[2]] = MODE_POWER;
        report[OUTPUT_MODE_OFFSETS[3]] = MODE_POWER;
        report
    }

    fn changed(before: &Settings, after: &Settings) -> Vec<(usize, u8)> {
        before
            .as_report()
            .iter()
            .zip(after.as_report())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(offset, (_, &b))| (offset, b))
            .collect()
    }

    #[test]
    fn a_mode_change_writes_all_2707_bytes_and_changes_only_the_mode_bytes_asked_for() {
        let before = Settings::from_report(&report()).unwrap();

        let after = before
            .with_modes(
                &[
                    (0, OutputMode::Dc),
                    (1, OutputMode::Dc),
                    (2, OutputMode::Pwm),
                ],
                Model::Aquaero6,
            )
            .unwrap();

        assert_eq!(after.as_report().len(), 2707);
        assert_eq!(changed(&before, &after), [(559, 0x00), (579, 0x02)]);
    }

    #[test]
    fn a_mode_byte_is_written_only_as_0x00_0x01_or_0x02() {
        let expected = [
            (MODE_POWER, OutputMode::Dc, Ok(0x00)),
            (MODE_POWER, OutputMode::Pwm, Ok(0x02)),
            (MODE_SPEED, OutputMode::Dc, Ok(0x01)),
            (
                MODE_SPEED,
                OutputMode::Pwm,
                Err(SettingsError::SpeedRegulated { index: 2 }),
            ),
            (MODE_PWM, OutputMode::Dc, Ok(0x00)),
            (MODE_PWM, OutputMode::Pwm, Ok(0x02)),
        ];
        for (start, mode, written) in expected {
            let mut report = report();
            report[579] = start;
            let before = Settings::from_report(&report).unwrap();
            let after = before.with_modes(&[(2, mode)], Model::Aquaero6);
            assert_eq!(
                after.as_ref().map(|after| after.as_report()[579]),
                written.as_ref().copied(),
                "{start:#04x} to {mode:?}"
            );
            if let Ok(after) = after {
                assert!(changed(&before, &after).iter().all(|&(at, _)| at == 579));
            }
        }
    }

    #[test]
    fn a_report_holding_mode_byte_0x03_is_refused() {
        let mut report = report();
        report[599] = 0x03;
        let settings = Settings::from_report(&report).unwrap();

        assert_eq!(
            settings.mode(3),
            Err(SettingsError::UnknownMode {
                index: 3,
                found: 0x03
            })
        );
        for mode in [OutputMode::Dc, OutputMode::Pwm] {
            for index in 0..OUTPUT_COUNT {
                assert_eq!(
                    settings.with_modes(&[(index, mode)], Model::Aquaero6),
                    Err(SettingsError::UnknownMode {
                        index: 3,
                        found: 0x03
                    })
                );
            }
        }
    }

    #[test]
    fn an_aquaero_5_takes_pwm_only_on_output4() {
        let before = Settings::from_report(&report()).unwrap();

        let after = before
            .with_modes(
                &[(3, OutputMode::Pwm), (1, OutputMode::Dc)],
                Model::Aquaero5,
            )
            .unwrap();
        assert_eq!(changed(&before, &after), [(559, 0x00), (599, 0x02)]);

        for index in 0..3 {
            assert_eq!(
                before.with_modes(&[(index, OutputMode::Pwm)], Model::Aquaero5),
                Err(SettingsError::NoPwm {
                    index,
                    model: Model::Aquaero5
                })
            );
        }
    }

    #[test]
    fn writing_is_refused_unless_the_aquaero_is_one_coldplate_knows() {
        let status = |structure: u16, hardware: u16, len: usize| {
            let mut report = vec![0u8; len];
            report[0] = STATUS_REPORT_ID;
            report[5..7].copy_from_slice(&structure.to_be_bytes());
            report[0x0B..0x0D].copy_from_slice(&2104u16.to_be_bytes());
            report[0x0F..0x11].copy_from_slice(&hardware.to_be_bytes());
            Status::from_report(&report)
        };
        assert_eq!(
            status(1200, 5600, 871).unwrap().writable_model(),
            Ok(Model::Aquaero5)
        );
        assert_eq!(
            status(1200, 6000, 903).unwrap().writable_model(),
            Ok(Model::Aquaero6)
        );
        assert_eq!(
            status(1013, 6000, 903).unwrap().writable_model(),
            Err(SettingsError::Structure { found: 1013 })
        );
        assert_eq!(
            status(1200, 4000, 903).unwrap().writable_model(),
            Err(SettingsError::UnknownHardware { found: 4000 })
        );
        assert_eq!(
            status(1200, 6000, 709),
            Err(SettingsError::ShortStatus { found: 709 })
        );
    }

    #[test]
    fn writing_is_refused_unless_the_descriptor_gives_report_0x0b_as_2707_bytes() {
        let firmware_2009 = descriptor(0x0a92, 0x0006);
        assert_eq!(described_length(&firmware_2009), Some(2707));
        assert_eq!(check_writable(&firmware_2009), Ok(()));

        assert_eq!(
            check_writable(&descriptor(0x0400, 0x0006)),
            Err(SettingsError::DescribedLength {
                expected: 2707,
                found: Some(1025)
            })
        );
        assert_eq!(
            check_writable(&descriptor(0x08c6, 0x0006)),
            Err(SettingsError::DescribedLength {
                expected: 2707,
                found: Some(2247)
            })
        );
        assert_eq!(
            check_writable(&descriptor(0x0a92, 0x0004)),
            Err(SettingsError::DescribedCommand { found: Some(5) })
        );

        let mut long_item = descriptor(0x0a92, 0x0006);
        long_item.insert(0, 0xfe);
        assert!(check_writable(&long_item).is_err());
    }

    fn descriptor(settings_count: u16, command_count: u16) -> Vec<u8> {
        let mut bytes = hex(
            "0600ff0901a1018501150026ff007508966603090181028503150026ff007508\
             960700090181028504150026ff007508964108090191028506150026ff007508\
             960600090191028507150026ff0075089610000901910285089640080900b202\
             01850a150026ff007508961b0009019102850b96920a0900b20201850915002\
             6ff007508960d0409019102850c150026ff007508960d0409018102c0",
        );
        let mut patch = |pattern: [u8; 3], count: u16| {
            let at = bytes.windows(3).position(|w| w == pattern).unwrap();
            bytes[at + 1..at + 3].copy_from_slice(&count.to_le_bytes());
        };
        patch([0x96, 0x92, 0x0a], settings_count);
        patch([0x96, 0x06, 0x00], command_count);
        bytes
    }

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        digits
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn a_report_unlike_structure_1200_is_refused() {
        let mut short = report();
        short.truncate(1025);
        assert_eq!(
            Settings::from_report(&short),
            Err(SettingsError::WrongLength {
                expected: 2707,
                found: 1025
            })
        );

        let mut other_id = report();
        other_id[0] = 0x03;
        assert!(matches!(
            Settings::from_report(&other_id),
            Err(SettingsError::WrongReportId { .. })
        ));

        let mut unknown = report();
        unknown[579] = 0x05;
        let settings = Settings::from_report(&unknown).unwrap();
        assert_eq!(
            settings.with_modes(&[(0, OutputMode::Dc)], Model::Aquaero6),
            Err(SettingsError::UnknownMode {
                index: 2,
                found: 0x05
            })
        );
        let known = Settings::from_report(&report()).unwrap();
        assert_eq!(
            known.with_modes(&[(4, OutputMode::Pwm)], Model::Aquaero6),
            Err(SettingsError::NoSuchOutput { index: 4 })
        );
    }

    #[test]
    fn issue_13_outputs_3_and_4_follow_preset_3() {
        let mut report = vec![0u8; SETTINGS_REPORT_LEN];
        report[..3].copy_from_slice(&hex("0b04b0"));
        report[0x20C..0x25C].copy_from_slice(&hex("01c20514000027102710000200020000005c03e8\
             01c207d0000027102710000200020000005d03e8\
             01c21770000027101770000200010002005e03e8\
             01c21770000027101770000200010102005e03e8"));
        report[0x55C..0x59C].copy_from_slice(&hex(
            "0ef812c00bb80dac136927102710271027102710271027102710271027102710\
             0000000000000000000000000000000000000000000000000000000000000000",
        ));
        let settings = Settings::from_report(&report).unwrap();

        let controls = settings.output_controls().unwrap();
        let preset = |number, hundredths| Controller::Preset { number, hundredths };
        assert_eq!(
            controls.map(|control| (control.min_power, control.max_power, control.id)),
            [
                (0, 10000, 0x5C),
                (0, 10000, 0x5D),
                (0, 10000, 0x5E),
                (0, 10000, 0x5E)
            ]
        );
        assert_eq!(
            controls.map(|control| control.controller),
            [
                preset(1, 3832),
                preset(2, 4800),
                preset(3, 3000),
                preset(3, 3000)
            ]
        );
        assert_eq!(shared_controllers(&controls), [vec![2, 3]]);

        report[1..3].copy_from_slice(&1013u16.to_be_bytes());
        assert_eq!(
            Settings::from_report(&report).unwrap().output_controls(),
            None
        );
    }

    #[test]
    fn issue_13_status_readings_hide_empty_slots() {
        let mut report = vec![0u8; READINGS_STATUS_LEN];
        report[0] = STATUS_REPORT_ID;
        report[0x05..0x07].copy_from_slice(&hex("04b0"));
        report[0x65..0x75].copy_from_slice(&hex("07ef7fff7fff7fff7fff7fff7fff7fff"));
        report[0xBD..0xD5]
            .copy_from_slice(&hex("08a308a3082b082b7fff7fff0ac87fff7fff7fff7fff7fff"));
        report[0xF9..0x115].copy_from_slice(&hex(
            "010f00007fff7fff00ea7fff7fff7fff7fff7fff7fff7fff7fff7fff",
        ));
        report[0x167..0x1F7].copy_from_slice(&hex(
            "06321d4c038801db01ad0102039a12c00241000000000000\
             07ba0bb8049f000000000000079b0bb804a0000000000000\
             ffff27100000000000000000ffff27100000000000000000\
             04511a9003310282020c01c5ffff27100000000000000000\
             ffff27100000000000000000ffff27100000000000000000\
             ffff27100000000000000000ffff27100000000000000000",
        ));

        let readings = Readings::from_report(&report).unwrap();

        let none = None;
        assert_eq!(
            readings.temperatures,
            [Some(2031), none, none, none, none, none, none, none]
        );
        assert_eq!(
            readings.amplifiers,
            [
                Some(2211),
                Some(2211),
                Some(2091),
                Some(2091),
                none,
                none,
                Some(2760),
                none,
                none,
                none,
                none,
                none
            ]
        );
        let mut flows = [None; FLOW_COUNT];
        flows[0] = Some(271);
        flows[1] = Some(0);
        flows[4] = Some(234);
        assert_eq!(readings.flows, flows);
        let fan =
            |rpm, power_centipercent, voltage_centivolts, current_milliamps, power_centiwatts| {
                Some(FanReading {
                    rpm,
                    power_centipercent,
                    voltage_centivolts,
                    current_milliamps,
                    power_centiwatts,
                })
            };
        let mut fans = [None; FAN_COUNT];
        fans[0] = fan(1586, 7500, 904, 475, 429);
        fans[1] = fan(922, 4800, 577, 0, 0);
        fans[2] = fan(1978, 3000, 1183, 0, 0);
        fans[3] = fan(1947, 3000, 1184, 0, 0);
        fans[6] = fan(1105, 6800, 817, 642, 524);
        assert_eq!(readings.fans, fans);

        let written = readings.to_report(2009, 6000);
        assert_eq!(Readings::from_report(&written), Ok(readings));
        assert_eq!(
            Status::from_report(&written),
            Ok(Status {
                structure: 1200,
                firmware: 2009,
                hardware: 6000
            })
        );
        let unchanged = |range: std::ops::Range<usize>| written[range.clone()] == report[range];
        assert!(unchanged(0x65..0x75) && unchanged(0xBD..0xD5) && unchanged(0xF9..0x115));
        assert_eq!(written[0x1AF..0x1B9], report[0x1AF..0x1B9]);
        assert_eq!(written[0x1BB..0x1C5], report[0x1BB..0x1C5]);

        let mut longer = report.clone();
        longer.resize(903, 0);
        assert_eq!(
            Readings::from_report(&longer),
            Err(SettingsError::ReadingsLength { found: 903 })
        );
        report[0x05..0x07].copy_from_slice(&1013u16.to_be_bytes());
        assert_eq!(
            Readings::from_report(&report),
            Err(SettingsError::ReadingsStructure { found: 1013 })
        );
    }

    #[test]
    fn speed_commands_are_output_report_0x06() {
        let speed = |index, speed| {
            ControlReport::speed(index, speed)
                .map(|report| (report.transport(), report.as_bytes().to_vec()))
        };
        let output = |bytes: [u8; 7]| Ok((Transport::Output, bytes.to_vec()));
        assert_eq!(
            speed(0, FanSpeed::percent(85.0).unwrap()),
            output([0x06, 0x00, 0x64, 0x00, 0x00, 0x21, 0x34])
        );
        assert_eq!(
            speed(3, FanSpeed::percent(100.0).unwrap()),
            output([0x06, 0x00, 0x67, 0x00, 0x00, 0x27, 0x10])
        );
        assert_eq!(
            speed(1, FanSpeed::Auto),
            output([0x06, 0x00, 0x65, 0x00, 0x00, 0xff, 0xff])
        );
        assert_eq!(
            speed(2, FanSpeed::Hundredths(u16::MAX)),
            output([0x06, 0x00, 0x66, 0x00, 0x00, 0x27, 0x10])
        );
        for index in 0..OUTPUT_COUNT {
            for value in [
                FanSpeed::Auto,
                FanSpeed::Hundredths(0),
                FanSpeed::Hundredths(5000),
            ] {
                let (transport, bytes) = speed(index, value).unwrap();
                assert_eq!(transport, Transport::Output);
                assert_eq!(bytes.len(), COMMAND_REPORT_LEN);
                assert_eq!([bytes[0], bytes[1], bytes[3], bytes[4]], [0x06, 0, 0, 0]);
                assert!((0x64..=0x67).contains(&bytes[2]));
            }
        }
        assert_eq!(
            speed(4, FanSpeed::Auto),
            Err(SettingsError::NoSuchOutput { index: 4 })
        );
        assert_eq!(FanSpeed::percent(100.5), None);

        let save = ControlReport::save();
        assert_eq!(save.transport(), Transport::Feature);
        assert_eq!(save.as_bytes(), [0x06, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn a_settings_write_without_the_save_sends_no_report_0x06() {
        assert_eq!(ControlReport::after_write(false), None);
        assert_eq!(
            ControlReport::after_write(true),
            Some(ControlReport::save())
        );
    }
}
