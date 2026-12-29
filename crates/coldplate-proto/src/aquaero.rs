pub use crate::catalogue::aquaero::{
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID,
    STATUS_REPORT_MIN_LEN as STATUS_MIN_LEN, USB_PRODUCT_ID,
};
use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use crate::hid_descriptor::{self, ReportKind};

mod aquabus;
mod moves;
mod software;
mod source;
mod start;

pub use aquabus::{AQUABUS_FAN_COUNT, BusFan, Group};
pub use moves::{is_curve, is_preset, movable};
pub use software::{FALLBACK_LIMITS, TIMEOUT_LIMITS};
pub use start::START_LIMITS;

pub use crate::devices::USB_VENDOR_ID;
pub const USB_INTERFACE: u8 = 2;

pub const COMMAND_REPORT_ID: u8 = 0x06;
pub const COMMAND_REPORT_LEN: usize = 7;
pub const SOFTWARE_REPORT_ID: u8 = 0x07;
pub const SOFTWARE_REPORT_LEN: usize = 17;

const STRUCTURE_OFFSET: usize = 0x05;
pub const FIRMWARE_OFFSET: usize = 0x0B;
const HARDWARE_OFFSET: usize = 0x0F;
pub const STRUCTURE_VERSION: u16 = 1200;
const HARDWARE_AQUAERO_5: u16 = 5600;
const HARDWARE_AQUAERO_6: u16 = 6000;
pub const READINGS_STATUS_LENS: [usize; 2] = [871, 903];
const LONG_STATUS_FIRMWARE: u16 = 2100;
pub const TEMPERATURE_COUNT: usize = 8;
pub const SOFTWARE_SENSOR_COUNT: usize = 8;
pub const VIRTUAL_SENSOR_COUNT: usize = 4;
pub const AQUABUS_SENSOR_COUNT: usize = 16;
pub const AMPLIFIER_COUNT: usize = 12;
pub const FLOW_COUNT: usize = 14;
pub const FAN_COUNT: usize = 12;
pub const PUMP_COUNT: usize = 6;
pub const SOURCE_COUNT: usize = 28;
const TEMPERATURE_START: usize = 0x65;
const EXPANSION_TEMPERATURE_START: usize = 0x75;
const SOFTWARE_SENSOR_START: usize = 0x85;
const VIRTUAL_SENSOR_START: usize = 0x95;
const AQUABUS_SENSOR_START: usize = 0x9D;
const AMPLIFIER_START: usize = 0xBD;
const FLOW_START: usize = 0xF9;
const FAN_RECORD_START: usize = 0x167;
const FAN_RECORD_LEN: usize = 12;
const PUMP_RECORD_START: usize = 0x1F7;
const PUMP_RECORD_LEN: usize = 8;
const PUMP_OFFLINE: u16 = 0x02FF;
const LED_CHANNEL_START: usize = 0x23F;
const RELAY_OFFSET: usize = 0x245;
const POWER_OUTPUT_START: usize = 0x247;
const NO_PUMP_VALUE: u16 = 0xFFFF;
const NO_SENSOR: u16 = 0x7FFF;
const NO_FAN: u16 = 0xFFFF;

pub const OUTPUT_COUNT: usize = 4;
pub const TARGET_MIN: i16 = 100;
pub const TARGET_MAX: i16 = 8000;

const OUTPUT_MODE_OFFSETS: [usize; OUTPUT_COUNT] = [539, 559, 579, 599];
const MODE_POWER: u8 = 0x00;
const MODE_SPEED: u8 = 0x01;
const MODE_PWM: u8 = 0x02;
pub const FLAG_HOLD_MINIMUM_POWER: u8 = 0x01;
pub const FLAG_FUSE: u8 = 0x02;
pub const FLAG_START_BOOST: u8 = 0x04;

const SETTINGS_STRUCTURE_OFFSET: usize = 0x01;
const SETTINGS_OPEN_BYTES: std::ops::RangeInclusive<usize> = 0x03..=0x06;
const SOFTWARE_SETTINGS_START: usize = 0x177;
const SOFTWARE_SETTINGS_LEN: usize = 5;
const VIRTUAL_SETTINGS_START: usize = 0x15B;
const VIRTUAL_SETTINGS_LEN: usize = 7;
const NO_SOURCE: u16 = 0xFFFF;
const FAN_BLOCK_START: usize = 0x20C;
const FAN_BLOCK_LEN: usize = 20;
const MIN_POWER_OFFSET: usize = 0x04;
const MAX_POWER_OFFSET: usize = 0x06;
const CONTROLLER_OFFSET: usize = 0x10;
const TWO_POINT_START: usize = 0x4FC;
const TWO_POINT_LEN: usize = 6;
const PRESET_START: usize = 0x55C;
const PID_START: usize = 0x59C;
const PID_LEN: usize = 16;
const CURVE_START: usize = 0x61C;
const CURVE_LEN: usize = 68;
const CURVE_TEMPERATURE_OFFSET: usize = 4;
const CURVE_POWER_OFFSET: usize = 36;
const POINT_GAP: i16 = 40;
pub const CONTROLLER_PID: u16 = 0x40;
pub const CONTROLLER_TWO_POINT: u16 = 0x48;
pub const CONTROLLER_CURVE: u16 = 0x58;
pub const CONTROLLER_PRESET: u16 = 0x5C;
pub const CONTROLLER_END: u16 = 0x7C;
pub const CONTROLLER_NONE: u16 = 0xFFFF;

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Aquaero5,
    Aquaero6,
}

impl Model {
    pub fn from_hardware(version: u16) -> Option<Self> {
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
    UnknownAssignment,
    PresetAssignment,
    PresetDestination,
    SharedAssignment,
    SharedPresetAssignment,
    PresetMode,
    PresetLimits,
    PresetValue,
    PresetUnchanged,
    TargetAssignment,
    SharedTargetAssignment,
    TargetSource,
    VirtualSource,
    StartVirtual,
    TargetMissing,
    TargetValue,
    TargetUnchanged,
    CurveAssignment,
    SharedCurveAssignment,
    CurveSource,
    SourceChanged,
    SourceUnchanged,
    CurveTemperatures,
    CurvePower,
    PointNumber,
    FirstPointStart,
    PointPower,
    PointUnchanged,
    PointOff,
    PointTemperatureNumber,
    LastPointPower,
    LastPointTemperature,
    PointTemperature,
    PointTemperatureUnchanged,
    MoveAssignment,
    MoveSlot,
    MoveDestination,
    AquabusAssignment,
    AquabusSlot,
    SoftwareNumber,
    SoftwareState,
    SoftwareFallback,
    SoftwareValues,
    SoftwareUnchanged,
    StartOutside,
    StartValue,
    StartUnchanged,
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
            Self::UnknownAssignment => {
                tr("Coldplate cannot identify all 12 aquaero fan controller assignments.")
            }
            Self::PresetAssignment => tr(
                "The selected fan must be the only output assigned to this preset, including aquabus slots.",
            ),
            Self::PresetDestination => tr(
                "Choose a different preset from 1 to 32 that no local output or aquabus slot uses.",
            ),
            Self::SharedAssignment => tr(
                "Check both preset assignments. At least one other local fan must use one of the two presets. Neither preset may control an aquabus slot.",
            ),
            Self::SharedPresetAssignment => tr(
                "Select all local fans assigned to this preset. At least two must be assigned, and no aquabus slot may use it.",
            ),
            Self::PresetMode => tr(
                "The selected output must use power or PWM control. On an aquaero 5 only output 4 supports PWM.",
            ),
            Self::PresetLimits => {
                tr("The fan’s minimum power must be below its maximum, which can be at most 100 %.")
            }
            Self::PresetValue => {
                tr("Both the current and new preset values must be between 0.01 % and 100 %.")
            }
            Self::PresetUnchanged => tr("This aquaero preset already has that value."),
            Self::TargetAssignment => tr(
                "The selected fan must be the only output assigned to this PID controller, including aquabus slots.",
            ),
            Self::SharedTargetAssignment => tr(
                "Select all local fans assigned to this PID controller. At least two must be assigned, and no aquabus slot may use it.",
            ),
            Self::TargetSource => tr(
                "The PID controller must read temperature input 1 to 12, software sensor 1 to 8, or virtual sensor 1 or 2. The source numbers of inputs 13 to 16 and virtual sensors 3 and 4 are not confirmed.",
            ),
            Self::VirtualSource => {
                tr("Coldplate moves no fan to a PID controller that reads a virtual sensor.")
            }
            Self::StartVirtual => tr(
                "Coldplate changes the Start of a curve on a virtual sensor only while no fan uses it. Change it on the aquaero.",
            ),
            Self::TargetMissing => tr("The controller's temperature source has no reading."),
            Self::TargetValue => tr(
                "Both the current and new target temperatures must be between 1.00 °C and 80.00 °C.",
            ),
            Self::TargetUnchanged => tr("This PID controller already has that target temperature."),
            Self::CurveAssignment => tr(
                "The selected fan must be the only output assigned to this curve, including aquabus slots.",
            ),
            Self::SharedCurveAssignment => {
                tr("The fans on this curve changed. Read the settings again.")
            }
            Self::CurveSource => tr(
                "The curve must read temperature input 1 to 12, software sensor 1 to 8, or virtual sensor 1 or 2. The source numbers of inputs 13 to 16 and virtual sensors 3 and 4 are not confirmed.",
            ),
            Self::SourceChanged => {
                tr("The curve no longer reads the reviewed source. Read the settings again.")
            }
            Self::SourceUnchanged => tr("This curve already reads that source."),
            Self::CurveTemperatures => tr(
                "Coldplate edits or uses a curve only while its start and points lie between 0 °C and 100 °C and each point is warmer than the last. Change this curve on the aquaero.",
            ),
            Self::CurvePower => tr(
                "Curve outputs must stay between 0 % and 100 % and must never decrease as the temperature rises. Change this curve on the aquaero.",
            ),
            Self::PointNumber => tr("Choose a curve point from 1 to 15."),
            Self::FirstPointStart => {
                tr("Point 1 stays fixed when Start is above the temperature at point 2.")
            }
            Self::PointPower => tr(
                "The current and new outputs must both be above 0 % and within the range set by the neighbouring points.",
            ),
            Self::PointUnchanged => tr("This curve point already has that output."),
            Self::PointOff => tr("Choose a curve point with an output above 0 %."),
            Self::PointTemperatureNumber => tr("Choose a curve point from 2 to 16."),
            Self::LastPointPower => tr("Point 16 must already have an output of 100 %."),
            Self::LastPointTemperature => tr(
                "Both temperatures for point 16 must be between 28 °C and 100 °C, above Start and at least 0.40 °C warmer than point 15.",
            ),
            Self::PointTemperature => tr(
                "Both temperatures must be between 20 °C and 100 °C, at least 0.40 °C from each neighbour and on the same side of Start. Neither may equal Start.",
            ),
            Self::PointTemperatureUnchanged => tr("This curve point already has that temperature."),
            Self::MoveAssignment => tr(
                "The fan must still use the reviewed controller. Between presets and PID controllers it moves only while no aquabus slot follows either one.",
            ),
            Self::MoveSlot => tr("An aquabus fan can only move to a curve."),
            Self::MoveDestination => tr(
                "Choose a PID controller, curve or preset other than the current one. Two-point controllers and No controller cannot be chosen. Move between presets with the preset assignment.",
            ),
            Self::AquabusAssignment => tr(
                "Select every local fan and aquabus slot that follows this controller. At least one aquabus slot must follow it.",
            ),
            Self::AquabusSlot => tr(
                "Each aquabus slot on this controller needs mode byte 0x00 or 0x02 and a minimum power below its maximum, which can be at most 100 %.",
            ),
            Self::SoftwareNumber => tr("Choose a software sensor from 1 to 8."),
            Self::SoftwareState => tr(
                "Coldplate does not recognise this sensor's state, so its timeout and fallback stay read-only.",
            ),
            Self::SoftwareFallback => tr(
                "This sensor has no stored fallback, so its timeout and fallback stay read-only.",
            ),
            Self::SoftwareValues => tr(
                "Coldplate changes only a timeout between 30 and 3600 s and a fallback between 0 °C and 100 °C.",
            ),
            Self::SoftwareUnchanged => {
                tr("This software sensor already has that timeout and fallback.")
            }
            Self::StartOutside => {
                tr("Start lies outside the temperatures of points 1 and 16 and stays read-only.")
            }
            Self::StartValue => tr("Start must be between the temperatures of points 1 and 16."),
            Self::StartUnchanged => tr("This curve already starts at that temperature."),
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
                "the aquaero sent a status report of {n} byte; Coldplate reads readings only from one of 871 bytes (firmware 2007 to 2099) or 903 bytes (firmware 2100 and later)",
                "the aquaero sent a status report of {n} bytes; Coldplate reads readings only from one of 871 bytes (firmware 2007 to 2099) or 903 bytes (firmware 2100 and later)",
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

pub type SoftwareValues = [Option<i16>; SOFTWARE_SENSOR_COUNT];

pub fn software_sensor_report(values: &SoftwareValues) -> [u8; SOFTWARE_REPORT_LEN] {
    let mut report = [0; SOFTWARE_REPORT_LEN];
    report[0] = SOFTWARE_REPORT_ID;
    for (word, value) in report[1..].as_chunks_mut::<2>().0.iter_mut().zip(values) {
        let raw = value.map_or(NO_SENSOR, |v| v.clamp(-32766, 32766) as u16);
        *word = raw.to_be_bytes();
    }
    report
}

pub fn takes_software_sensors(descriptor: &[u8]) -> bool {
    hid_descriptor::report_len(descriptor, ReportKind::Output, SOFTWARE_REPORT_ID)
        == Some(SOFTWARE_REPORT_LEN)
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PumpReading {
    pub rpm: Option<u16>,
    pub voltage_centivolts: Option<u16>,
    pub current_milliamps: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    pub status: Status,
    pub temperatures: [Option<i16>; TEMPERATURE_COUNT],
    pub expansion_temperatures: [Option<i16>; TEMPERATURE_COUNT],
    pub software_sensors: [Option<i16>; SOFTWARE_SENSOR_COUNT],
    pub virtual_sensors: [Option<i16>; VIRTUAL_SENSOR_COUNT],
    pub aquabus_sensors: [Option<i16>; AQUABUS_SENSOR_COUNT],
    pub amplifiers: [Option<i16>; AMPLIFIER_COUNT],
    pub flows: [Option<u16>; FLOW_COUNT],
    pub fans: [Option<FanReading>; FAN_COUNT],
    pub pumps: [PumpReading; PUMP_COUNT],
    pub led_channels: [u16; 3],
    pub relay: u16,
    pub power_outputs: [u16; 2],
}

impl Readings {
    pub fn from_report(report: &[u8]) -> Result<Self, SettingsError> {
        let status = Status::from_report(report)?;
        if !READINGS_STATUS_LENS.contains(&report.len()) {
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
            status,
            temperatures: std::array::from_fn(|n| temperature(TEMPERATURE_START + 2 * n)),
            expansion_temperatures: std::array::from_fn(|n| {
                temperature(EXPANSION_TEMPERATURE_START + 2 * n)
            }),
            software_sensors: std::array::from_fn(|n| temperature(SOFTWARE_SENSOR_START + 2 * n)),
            virtual_sensors: std::array::from_fn(|n| temperature(VIRTUAL_SENSOR_START + 2 * n)),
            aquabus_sensors: std::array::from_fn(|n| temperature(AQUABUS_SENSOR_START + 2 * n)),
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
            pumps: std::array::from_fn(|n| {
                let record = PUMP_RECORD_START + PUMP_RECORD_LEN * n;
                if report[record + 1] == 0xFF
                    || report[record..record + PUMP_RECORD_LEN] == [0; PUMP_RECORD_LEN]
                {
                    return PumpReading::default();
                }
                let value =
                    |offset: usize| Some(word(record + offset)).filter(|&v| v != NO_PUMP_VALUE);
                PumpReading {
                    rpm: value(2),
                    voltage_centivolts: value(4),
                    current_milliamps: value(6),
                }
            }),
            led_channels: std::array::from_fn(|n| word(LED_CHANNEL_START + 2 * n)),
            relay: word(RELAY_OFFSET),
            power_outputs: std::array::from_fn(|n| word(POWER_OUTPUT_START + 2 * n)),
        })
    }

    pub fn sources(&self) -> [Option<i16>; SOURCE_COUNT] {
        let mut sources = [None; SOURCE_COUNT];
        let all = self
            .temperatures
            .iter()
            .chain(&self.expansion_temperatures)
            .chain(&self.software_sensors)
            .chain(&self.virtual_sensors);
        for (source, &value) in sources.iter_mut().zip(all) {
            *source = value;
        }
        sources
    }

    pub fn to_report(&self, firmware: u16, hardware: u16) -> Vec<u8> {
        let long = usize::from(firmware >= LONG_STATUS_FIRMWARE);
        let mut report = vec![0u8; READINGS_STATUS_LENS[long]];
        report[0] = STATUS_REPORT_ID;
        let mut put = |offset: usize, word: u16| {
            report[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
        };
        put(STRUCTURE_OFFSET, STRUCTURE_VERSION);
        put(FIRMWARE_OFFSET, firmware);
        put(HARDWARE_OFFSET, hardware);
        let sensor = |value: Option<u16>| value.unwrap_or(NO_SENSOR);
        let temperatures = [
            (TEMPERATURE_START, &self.temperatures[..]),
            (
                EXPANSION_TEMPERATURE_START,
                &self.expansion_temperatures[..],
            ),
            (SOFTWARE_SENSOR_START, &self.software_sensors[..]),
            (VIRTUAL_SENSOR_START, &self.virtual_sensors[..]),
            (AQUABUS_SENSOR_START, &self.aquabus_sensors[..]),
            (AMPLIFIER_START, &self.amplifiers[..]),
        ];
        for (start, values) in temperatures {
            for (n, value) in values.iter().enumerate() {
                put(start + 2 * n, sensor(value.map(|raw| raw as u16)));
            }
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
        for (n, pump) in self.pumps.iter().enumerate() {
            let record = PUMP_RECORD_START + PUMP_RECORD_LEN * n;
            put(
                record,
                if *pump == PumpReading::default() {
                    PUMP_OFFLINE
                } else {
                    0x0100
                },
            );
            put(record + 2, pump.rpm.unwrap_or(NO_PUMP_VALUE));
            put(record + 4, pump.voltage_centivolts.unwrap_or(NO_PUMP_VALUE));
            put(record + 6, pump.current_milliamps.unwrap_or(NO_PUMP_VALUE));
        }
        for (n, &value) in self.led_channels.iter().enumerate() {
            put(LED_CHANNEL_START + 2 * n, value);
        }
        put(RELAY_OFFSET, self.relay);
        for (n, &value) in self.power_outputs.iter().enumerate() {
            put(POWER_OUTPUT_START + 2 * n, value);
        }
        report
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    report: Vec<u8>,
}

enum CurveFans {
    Single(usize),
    Shared([bool; OUTPUT_COUNT]),
    Bus(Group),
}

impl From<Group> for CurveFans {
    fn from(group: Group) -> Self {
        let mut local = (0..).zip(group.outputs).filter(|(_, used)| *used);
        match (group.aquabus.contains(&true), local.next(), local.next()) {
            (true, ..) => Self::Bus(group),
            (false, Some((output, _)), None) => Self::Single(output),
            _ => Self::Shared(group.outputs),
        }
    }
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

    fn check_modes(&self, model: Model) -> Result<(), SettingsError> {
        for index in 0..OUTPUT_COUNT {
            if self.mode(index)? == OutputMode::Pwm && !model.can_pwm(index) {
                return Err(SettingsError::PresetMode);
            }
        }
        Ok(())
    }

    fn fan_controller<T>(
        &self,
        model: Model,
        group: Group,
        assignment: SettingsError,
        select: impl Fn(Controller, &Controls) -> Option<T>,
    ) -> Result<T, SettingsError> {
        let controls = self.controls().ok_or(SettingsError::Structure {
            found: self.word(SETTINGS_STRUCTURE_OFFSET),
        })?;
        let slots = group.slots();
        let assignments = controls.outputs.iter().map(|fan| fan.controller);
        let all: Vec<Controller> = assignments.chain(controls.aquabus).collect();
        let first = slots
            .iter()
            .position(|&selected| selected)
            .ok_or(assignment)?;
        let expected = all[first];
        let before = select(expected, &controls).ok_or(assignment)?;
        for (index, controller) in all.into_iter().enumerate() {
            if matches!(controller, Controller::Unknown(_)) {
                return Err(SettingsError::UnknownAssignment);
            }
            if slots[index] != (controller == expected) {
                return Err(assignment);
            }
        }
        self.check_aquabus(group.aquabus)?;
        self.check_modes(model)?;
        for (index, selected) in group.outputs.into_iter().enumerate() {
            if !selected {
                continue;
            }
            if self.regulates_speed(index)? {
                return Err(SettingsError::PresetMode);
            }
            let fan = controls.outputs[index];
            if fan.min_power >= fan.max_power || fan.max_power > 10_000 {
                return Err(SettingsError::PresetLimits);
            }
        }
        Ok(before)
    }

    pub fn with_fan_assignment(
        &self,
        model: Model,
        index: usize,
        from: u16,
        to: u16,
    ) -> Result<Self, SettingsError> {
        let outputs = Group::local(std::array::from_fn(|i| i == index));
        self.fan_preset(model, outputs, from, SettingsError::PresetAssignment)?;
        let after = self.reassign_fan(index, from, to, SettingsError::PresetDestination)?;
        after.fan_preset(model, outputs, to, SettingsError::PresetDestination)?;
        Ok(after)
    }

    pub fn with_shared_fan_assignment(
        &self,
        model: Model,
        index: usize,
        from: u16,
        to: u16,
        from_outputs: [bool; OUTPUT_COUNT],
        mut to_outputs: [bool; OUTPUT_COUNT],
    ) -> Result<Self, SettingsError> {
        let conflict = SettingsError::SharedAssignment;
        if from_outputs.get(index) != Some(&true)
            || to_outputs[index]
            || !(0..OUTPUT_COUNT).any(|i| i != index && (from_outputs[i] || to_outputs[i]))
        {
            return Err(conflict);
        }
        self.fan_preset(model, Group::local(from_outputs), from, conflict)?;
        let after = self.reassign_fan(index, from, to, conflict)?;
        to_outputs[index] = true;
        after.fan_preset(model, Group::local(to_outputs), to, conflict)?;
        Ok(after)
    }

    fn reassign_fan(
        &self,
        index: usize,
        from: u16,
        to: u16,
        conflict: SettingsError,
    ) -> Result<Self, SettingsError> {
        if index >= OUTPUT_COUNT
            || from == to
            || !(1..=CONTROLLER_END - CONTROLLER_PRESET).contains(&to)
        {
            return Err(conflict);
        }
        let offset = FAN_BLOCK_START + index * FAN_BLOCK_LEN + CONTROLLER_OFFSET;
        let id = CONTROLLER_PRESET + to - 1;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&id.to_be_bytes());
        Ok(after)
    }

    pub fn with_fan_preset(
        &self,
        model: Model,
        output: usize,
        preset: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.with_preset(
            model,
            Group::local(std::array::from_fn(|i| i == output)),
            preset,
            hundredths,
            SettingsError::PresetAssignment,
        )
    }

    pub fn with_shared_preset(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        preset: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        if outputs.into_iter().filter(|&selected| selected).count() < 2 {
            return Err(SettingsError::SharedPresetAssignment);
        }
        self.with_preset(
            model,
            Group::local(outputs),
            preset,
            hundredths,
            SettingsError::SharedPresetAssignment,
        )
    }

    fn fan_preset(
        &self,
        model: Model,
        outputs: Group,
        preset: u16,
        assignment: SettingsError,
    ) -> Result<u16, SettingsError> {
        let value =
            self.fan_controller(
                model,
                outputs,
                assignment,
                |controller, _| match controller {
                    Controller::Preset { number, hundredths } if number == preset => {
                        Some(hundredths)
                    }
                    _ => None,
                },
            )?;
        if !(1..=10_000).contains(&value) {
            return Err(SettingsError::PresetValue);
        }
        Ok(value)
    }

    fn with_preset(
        &self,
        model: Model,
        outputs: Group,
        preset: u16,
        hundredths: u16,
        assignment: SettingsError,
    ) -> Result<Self, SettingsError> {
        let before = self.fan_preset(model, outputs, preset, assignment)?;
        if !(1..=10_000).contains(&hundredths) {
            return Err(SettingsError::PresetValue);
        }
        if before == hundredths {
            return Err(SettingsError::PresetUnchanged);
        }

        let offset = PRESET_START + 2 * usize::from(preset - 1);
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        Ok(after)
    }

    pub fn with_fan_target(
        &self,
        model: Model,
        output: usize,
        pid: u16,
        hundredths: i16,
    ) -> Result<Self, SettingsError> {
        self.with_target(
            model,
            Group::local(std::array::from_fn(|i| i == output)),
            pid,
            hundredths,
            SettingsError::TargetAssignment,
        )
    }

    pub fn with_shared_target(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        pid: u16,
        hundredths: i16,
    ) -> Result<Self, SettingsError> {
        if outputs.into_iter().filter(|&selected| selected).count() < 2 {
            return Err(SettingsError::SharedTargetAssignment);
        }
        self.with_target(
            model,
            Group::local(outputs),
            pid,
            hundredths,
            SettingsError::SharedTargetAssignment,
        )
    }

    fn with_target(
        &self,
        model: Model,
        outputs: Group,
        pid: u16,
        hundredths: i16,
        assignment: SettingsError,
    ) -> Result<Self, SettingsError> {
        let (source, before) = self.fan_controller(
            model,
            outputs,
            assignment,
            |controller, _| match controller {
                Controller::Pid {
                    number,
                    source,
                    target,
                } if number == pid => Some((source, target)),
                _ => None,
            },
        )?;
        if !TemperatureSource::confirmed(source) {
            return Err(SettingsError::TargetSource);
        }
        let range = TARGET_MIN..=TARGET_MAX;
        if !before.is_some_and(|value| range.contains(&value)) || !range.contains(&hundredths) {
            return Err(SettingsError::TargetValue);
        }
        if before == Some(hundredths) {
            return Err(SettingsError::TargetUnchanged);
        }
        let offset = PID_START + PID_LEN * usize::from(pid - 1) + 2;
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        Ok(after)
    }

    fn idle_curve(&self, model: Model, curve: u16) -> Result<Curve, SettingsError> {
        let controls = self.controls().ok_or(SettingsError::Structure {
            found: self.word(SETTINGS_STRUCTURE_OFFSET),
        })?;
        let fans = controls.outputs.iter().map(|fan| fan.controller);
        for controller in fans.chain(controls.aquabus) {
            match controller {
                Controller::Unknown(_) => return Err(SettingsError::UnknownAssignment),
                Controller::Curve { number, .. } if number == curve => {
                    return Err(SettingsError::SharedCurveAssignment);
                }
                _ => {}
            }
        }
        self.check_modes(model)?;
        usize::from(curve)
            .checked_sub(1)
            .and_then(|index| controls.curves.get(index))
            .copied()
            .ok_or(SettingsError::SharedCurveAssignment)
    }

    fn fan_curve(&self, model: Model, fans: CurveFans, curve: u16) -> Result<Curve, SettingsError> {
        let (outputs, assignment) = match fans {
            CurveFans::Single(output) => (
                Group::local(std::array::from_fn(|i| i == output)),
                SettingsError::CurveAssignment,
            ),
            CurveFans::Shared(outputs) => {
                match outputs.into_iter().filter(|&selected| selected).count() {
                    0 => return self.idle_curve(model, curve),
                    1 => return Err(SettingsError::SharedCurveAssignment),
                    _ => (Group::local(outputs), SettingsError::SharedCurveAssignment),
                }
            }
            CurveFans::Bus(group) => (group, SettingsError::AquabusAssignment),
        };
        let bank =
            self.fan_controller(
                model,
                outputs,
                assignment,
                |controller, controls| match controller {
                    Controller::Curve {
                        number,
                        source,
                        start,
                    } if number == curve => {
                        let bank = controls.curves[usize::from(number - 1)];
                        (bank.source == source && bank.start == start).then_some(bank)
                    }
                    _ => None,
                },
            )?;
        bank.check_source()?;
        Ok(bank)
    }

    pub fn with_fan_point(
        &self,
        model: Model,
        output: usize,
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Single(output), curve)?
            .check_fan_point(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_POWER_OFFSET, hundredths))
    }

    pub fn with_shared_point(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Shared(outputs), curve)?
            .check_fan_point(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_POWER_OFFSET, hundredths))
    }

    pub fn with_fan_point_temperature(
        &self,
        model: Model,
        output: usize,
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Single(output), curve)?
            .check_fan_point_temperature(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_TEMPERATURE_OFFSET, hundredths))
    }

    pub fn with_shared_point_temperature(
        &self,
        model: Model,
        outputs: [bool; OUTPUT_COUNT],
        curve: u16,
        point: u16,
        hundredths: u16,
    ) -> Result<Self, SettingsError> {
        self.fan_curve(model, CurveFans::Shared(outputs), curve)?
            .check_fan_point_temperature(point, hundredths)?;
        Ok(self.with_point_word(curve, point, CURVE_TEMPERATURE_OFFSET, hundredths))
    }

    fn with_point_word(&self, curve: u16, point: u16, field: usize, hundredths: u16) -> Self {
        let block = CURVE_START + CURVE_LEN * usize::from(curve - 1);
        let offset = block + field + 2 * usize::from(point - 1);
        let mut after = self.clone();
        after.report[offset..offset + 2].copy_from_slice(&hundredths.to_be_bytes());
        after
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
pub struct Controls {
    pub outputs: [OutputControl; OUTPUT_COUNT],
    pub aquabus: [Controller; 8],
    pub curves: [Curve; 4],
    pub targets: [Target; 8],
    pub two_point: [u16; 16],
    pub presets: [u16; 32],
    pub software: [Software; SOFTWARE_SENSOR_COUNT],
    virtual_sensors: [VirtualSensor; VIRTUAL_SENSOR_COUNT],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Curve {
    pub source: u16,
    pub start: Option<i16>,
    pub points: [Point; 16],
}

impl Curve {
    pub fn check_source(&self) -> Result<(), SettingsError> {
        if !TemperatureSource::confirmed(self.source) {
            return Err(SettingsError::CurveSource);
        }
        Ok(())
    }

    pub fn check_fan_curve(&self) -> Result<(), SettingsError> {
        self.check_source()?;
        self.check_shape()
    }

    pub fn check_shape(&self) -> Result<(), SettingsError> {
        if !matches!(self.start, Some(0..=10_000))
            || !self
                .points
                .iter()
                .all(|p| matches!(p.temperature, Some(0..=10_000)))
            || !self
                .points
                .is_sorted_by(|a, b| a.temperature < b.temperature)
        {
            return Err(SettingsError::CurveTemperatures);
        }
        if self.points.iter().any(|p| p.power > 10_000)
            || !self.points.is_sorted_by_key(|p| p.power)
        {
            return Err(SettingsError::CurvePower);
        }
        Ok(())
    }

    pub fn point_power_range(&self, point: u16) -> Result<(u16, u16), SettingsError> {
        self.check_shape()?;
        if !(1..=15).contains(&point) {
            return Err(SettingsError::PointNumber);
        }
        let index = usize::from(point - 1);
        if self.points[index].power == 0 {
            return Err(SettingsError::PointPower);
        }
        if point == 1 && self.start > self.points[1].temperature {
            return Err(SettingsError::FirstPointStart);
        }
        let low = index
            .checked_sub(1)
            .map_or(1, |i| self.points[i].power.max(1));
        Ok((low, self.points[index + 1].power))
    }

    pub fn check_fan_point(&self, point: u16, hundredths: u16) -> Result<(), SettingsError> {
        let (low, high) = self.point_power_range(point)?;
        if !(low..=high).contains(&hundredths) {
            return Err(SettingsError::PointPower);
        }
        if self.points[usize::from(point - 1)].power == hundredths {
            return Err(SettingsError::PointUnchanged);
        }
        Ok(())
    }

    pub fn point_temperature_range(&self, point: u16) -> Result<(u16, u16), SettingsError> {
        self.check_shape()?;
        if !(2..=16).contains(&point) {
            return Err(SettingsError::PointTemperatureNumber);
        }
        let index = usize::from(point - 1);
        let start = self.start.ok_or(SettingsError::CurveTemperatures)?;
        let temperature = |i: usize| {
            self.points[i]
                .temperature
                .ok_or(SettingsError::CurveTemperatures)
        };
        let before = temperature(index)?;
        let above_previous = temperature(index - 1)? + POINT_GAP;
        if point == 16 {
            if self.points[index].power != 10_000 {
                return Err(SettingsError::LastPointPower);
            }
            let low = 2800.max(above_previous).max(start + 1);
            if low >= 10_000 || before < low {
                return Err(SettingsError::LastPointTemperature);
            }
            return Ok((low as u16, 10_000));
        }
        if self.points[index].power == 0 {
            return Err(SettingsError::PointOff);
        }
        let mut low = 2000.max(above_previous);
        let mut high = 10_000.min(temperature(index + 1)? - POINT_GAP);
        match before.cmp(&start) {
            std::cmp::Ordering::Less => high = high.min(start - 1),
            std::cmp::Ordering::Greater => low = low.max(start + 1),
            std::cmp::Ordering::Equal => return Err(SettingsError::PointTemperature),
        }
        if low >= high || !(low..=high).contains(&before) {
            return Err(SettingsError::PointTemperature);
        }
        Ok((low as u16, high as u16))
    }

    pub fn check_fan_point_temperature(
        &self,
        point: u16,
        hundredths: u16,
    ) -> Result<(), SettingsError> {
        let (low, high) = self.point_temperature_range(point)?;
        if !(low..=high).contains(&hundredths) {
            return Err(if point == 16 {
                SettingsError::LastPointTemperature
            } else {
                SettingsError::PointTemperature
            });
        }
        if self.points[usize::from(point - 1)].temperature == Some(hundredths as i16) {
            return Err(SettingsError::PointTemperatureUnchanged);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub temperature: Option<i16>,
    pub power: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub source: u16,
    pub target: Option<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Software {
    pub state: u8,
    pub fallback: Option<i16>,
    pub timeout: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VirtualSensor {
    sources: [u16; 2],
    extra: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoftwareUsers {
    pub virtual_sensors: Vec<usize>,
    pub controllers: Vec<Controller>,
    pub slots: Vec<usize>,
    pub unclear: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controller {
    Preset {
        number: u16,
        hundredths: u16,
    },
    Pid {
        number: u16,
        source: u16,
        target: Option<i16>,
    },
    TwoPoint {
        number: u16,
        source: u16,
    },
    Curve {
        number: u16,
        source: u16,
        start: Option<i16>,
    },
    None,
    Unknown(u16),
}

impl Controller {
    fn source(self) -> Option<u16> {
        match self {
            Self::Pid { source, .. }
            | Self::TwoPoint { source, .. }
            | Self::Curve { source, .. } => Some(source),
            Self::Preset { .. } | Self::None | Self::Unknown(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputControl {
    pub min_rpm: u16,
    pub max_rpm: u16,
    pub boost_power: u16,
    pub boost_seconds: u16,
    pub fuse_ma: u16,
    pub min_power: u16,
    pub max_power: u16,
    pub id: u16,
    pub controller: Controller,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemperatureSource {
    Input(u16),
    Expansion(u16),
    Software(u16),
    Virtual(u16),
}

impl TemperatureSource {
    pub fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            0x00..=0x07 => Some(Self::Input(raw + 1)),
            0x08..=0x0F => Some(Self::Expansion(raw + 1)),
            0x10..=0x17 => Some(Self::Software(raw - 0x10 + 1)),
            0x18..=0x1B => Some(Self::Virtual(raw - 0x18 + 1)),
            _ => None,
        }
    }

    pub fn confirmed(raw: u16) -> bool {
        matches!(
            Self::from_raw(raw),
            Some(
                Self::Input(_) | Self::Expansion(9..=12) | Self::Software(_) | Self::Virtual(1..=2)
            )
        )
    }

    pub fn refuse_virtual(raw: u16) -> Result<(), SettingsError> {
        match Self::from_raw(raw) {
            Some(Self::Virtual(_)) => Err(SettingsError::VirtualSource),
            _ => Ok(()),
        }
    }
}

impl Settings {
    fn word(&self, offset: usize) -> u16 {
        u16::from_be_bytes([self.report[offset], self.report[offset + 1]])
    }

    pub fn controls(&self) -> Option<Controls> {
        if self.word(SETTINGS_STRUCTURE_OFFSET) != STRUCTURE_VERSION {
            return None;
        }
        let temperature = |at| {
            let word = self.word(at);
            (word != NO_SENSOR).then_some(word as i16)
        };
        let curves = std::array::from_fn(|n| {
            let block = CURVE_START + n * CURVE_LEN;
            Curve {
                source: self.word(block),
                start: temperature(block + 2),
                points: std::array::from_fn(|i| Point {
                    temperature: temperature(block + CURVE_TEMPERATURE_OFFSET + 2 * i),
                    power: self.word(block + CURVE_POWER_OFFSET + 2 * i),
                }),
            }
        });
        let targets = std::array::from_fn(|n| {
            let block = PID_START + n * PID_LEN;
            Target {
                source: self.word(block),
                target: temperature(block + 2),
            }
        });
        let two_point = std::array::from_fn(|n| self.word(TWO_POINT_START + n * TWO_POINT_LEN));
        let presets = std::array::from_fn(|n| self.word(PRESET_START + 2 * n));
        let software = std::array::from_fn(|n| {
            let block = SOFTWARE_SETTINGS_START + n * SOFTWARE_SETTINGS_LEN;
            Software {
                state: self.report[block],
                fallback: temperature(block + 1),
                timeout: self.word(block + 3),
            }
        });
        let fan_block = |index: usize| FAN_BLOCK_START + index * FAN_BLOCK_LEN;
        let controller = |id: u16| match id {
            CONTROLLER_PID..CONTROLLER_TWO_POINT => {
                let slot = id - CONTROLLER_PID;
                let pid = targets[usize::from(slot)];
                Controller::Pid {
                    number: slot + 1,
                    source: pid.source,
                    target: pid.target,
                }
            }
            CONTROLLER_TWO_POINT..CONTROLLER_CURVE => {
                let slot = id - CONTROLLER_TWO_POINT;
                Controller::TwoPoint {
                    number: slot + 1,
                    source: two_point[usize::from(slot)],
                }
            }
            CONTROLLER_CURVE..CONTROLLER_PRESET => {
                let slot = id - CONTROLLER_CURVE;
                let curve = &curves[usize::from(slot)];
                Controller::Curve {
                    number: slot + 1,
                    source: curve.source,
                    start: curve.start,
                }
            }
            CONTROLLER_PRESET..CONTROLLER_END => {
                let slot = id - CONTROLLER_PRESET;
                Controller::Preset {
                    number: slot + 1,
                    hundredths: presets[usize::from(slot)],
                }
            }
            CONTROLLER_NONE => Controller::None,
            _ => Controller::Unknown(id),
        };
        let outputs = std::array::from_fn(|index| {
            let block = fan_block(index);
            let id = self.word(block + CONTROLLER_OFFSET);
            OutputControl {
                min_rpm: self.word(block),
                max_rpm: self.word(block + 2),
                boost_power: self.word(block + 8),
                boost_seconds: self.word(block + 10),
                fuse_ma: self.word(block + 18),
                min_power: self.word(block + MIN_POWER_OFFSET),
                max_power: self.word(block + MAX_POWER_OFFSET),
                id,
                controller: controller(id),
            }
        });
        let aquabus = std::array::from_fn(|index| {
            let block = fan_block(OUTPUT_COUNT + index);
            controller(self.word(block + CONTROLLER_OFFSET))
        });
        let virtual_sensors = std::array::from_fn(|n| {
            let block = VIRTUAL_SETTINGS_START + n * VIRTUAL_SETTINGS_LEN;
            VirtualSensor {
                sources: [self.word(block), self.word(block + 2)],
                extra: self.word(block + 4),
            }
        });
        Some(Controls {
            outputs,
            aquabus,
            curves,
            targets,
            two_point,
            presets,
            software,
            virtual_sensors,
        })
    }
}

impl Controls {
    pub fn software_users(&self) -> [SoftwareUsers; SOFTWARE_SENSOR_COUNT] {
        let slots: Vec<Controller> = self
            .outputs
            .iter()
            .map(|output| output.controller)
            .chain(self.aquabus)
            .collect();
        let readers: Vec<Controller> = (1..)
            .zip(self.targets)
            .map(|(number, pid)| Controller::Pid {
                number,
                source: pid.source,
                target: pid.target,
            })
            .chain(
                (1..)
                    .zip(self.two_point)
                    .map(|(number, source)| Controller::TwoPoint { number, source }),
            )
            .chain(
                (1..)
                    .zip(self.curves)
                    .map(|(number, curve)| Controller::Curve {
                        number,
                        source: curve.source,
                        start: curve.start,
                    }),
            )
            .collect();
        let unknown = |raw| raw != NO_SOURCE && TemperatureSource::from_raw(raw).is_none();
        let unclear = self
            .virtual_sensors
            .iter()
            .any(|setup| setup.extra != NO_SOURCE || setup.sources.into_iter().any(unknown))
            || readers.iter().any(|c| c.source().is_some_and(unknown))
            || slots.iter().any(|c| matches!(c, Controller::Unknown(_)));
        std::array::from_fn(|sensor| {
            let mut sources = vec![TemperatureSource::Software(sensor as u16 + 1)];
            let uses_source = |raw, sources: &[TemperatureSource]| {
                TemperatureSource::from_raw(raw).is_some_and(|s| sources.contains(&s))
            };
            let mut virtual_sensors = Vec::new();
            for _ in 0..VIRTUAL_SENSOR_COUNT {
                let previous = sources.len();
                for (n, setup) in self.virtual_sensors.iter().enumerate() {
                    let source = TemperatureSource::Virtual(n as u16 + 1);
                    if !sources.contains(&source)
                        && setup.sources.iter().any(|&s| uses_source(s, &sources))
                    {
                        sources.push(source);
                        virtual_sensors.push(n + 1);
                    }
                }
                if previous == sources.len() {
                    break;
                }
            }
            virtual_sensors.sort_unstable();
            let reads = |c: &Controller| c.source().is_some_and(|s| uses_source(s, &sources));
            SoftwareUsers {
                virtual_sensors,
                controllers: readers.iter().copied().filter(reads).collect(),
                slots: (1..)
                    .zip(&slots)
                    .filter(|&(_, controller)| reads(controller))
                    .map(|(slot, _)| slot)
                    .collect(),
                unclear,
            }
        })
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

    fn fan_preset_report() -> Vec<u8> {
        let mut bytes = report();
        bytes[1..3].copy_from_slice(&1200u16.to_be_bytes());
        for index in 0..12 {
            let block = 0x20C + 20 * index;
            bytes[block + 4..block + 8].copy_from_slice(&[0, 0, 0x27, 0x10]);
            bytes[block + 16..block + 18].copy_from_slice(&[0xFF, 0xFF]);
        }
        bytes[0x22F] = MODE_POWER;
        bytes[0x230..0x232].copy_from_slice(&[0, 0x7B]);
        bytes[0x24C..0x24E].copy_from_slice(&2000u16.to_be_bytes());
        bytes[0x257] = MODE_PWM;
        bytes[0x258..0x25A].copy_from_slice(&[0, 0x5C]);
        bytes[0x26C..0x26E].copy_from_slice(&[0, 0x59]);
        bytes[0x55C..0x55E].copy_from_slice(&[0x13, 0x88]);
        bytes[0x59A..0x59C].copy_from_slice(&[0x13, 0x88]);
        bytes
    }

    #[test]
    fn assigning_a_fan_and_undoing_it_change_only_the_controller_word() {
        for model in [Model::Aquaero5, Model::Aquaero6] {
            for (index, offset) in [0x21C, 0x230, 0x244, 0x258].into_iter().enumerate() {
                let mut bytes = fan_preset_report();
                bytes[0x230..0x232].fill(0xff);
                bytes[0x258..0x25A].fill(0xff);
                bytes[offset - 1] = if model.can_pwm(index) {
                    MODE_PWM
                } else {
                    MODE_POWER
                };
                bytes[offset..offset + 2].copy_from_slice(&[0, 0x5C]);
                if index != 3 {
                    bytes[0x55C..0x55E].copy_from_slice(&[0, 1]);
                    bytes[0x59A..0x59C].copy_from_slice(&[0x27, 0x10]);
                }
                let before = Settings::from_report(&bytes).unwrap();
                let after = before.with_fan_assignment(model, index, 1, 32).unwrap();
                bytes[offset..offset + 2].copy_from_slice(&[0, 0x7B]);
                assert_eq!(after.as_report(), bytes.as_slice());
                assert_eq!(after.with_fan_assignment(model, index, 32, 1), Ok(before));
            }
        }
    }

    #[test]
    fn assigning_a_fan_needs_an_exclusive_source_and_a_free_reversible_destination() {
        let model = Model::Aquaero5;
        let mut bytes = fan_preset_report();
        bytes[0x55E..0x560].copy_from_slice(&4000u16.to_be_bytes());
        let before = Settings::from_report(&bytes).unwrap();
        assert!(before.with_fan_assignment(model, 3, 1, 2).is_ok());
        for (index, from, to) in [
            (4, 1, 2),
            (usize::MAX, 1, 2),
            (3, 0, 2),
            (3, 33, 2),
            (3, 32, 2),
            (3, 1, 0),
            (3, 1, 1),
            (3, 1, 32),
            (3, 1, 33),
            (3, 1, u16::MAX),
        ] {
            assert!(before.with_fan_assignment(model, index, from, to).is_err());
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x258, 0xFFFF),
            (0x258, 0x40),
            (0x258, 0x58),
            (0x21C, 0x5C),
            (0x2F8, 0x5C),
            (0x2F8, 0x5D),
            (0x2F8, 0x7C),
            (0x24C, 10_000),
            (0x24E, 10_001),
            (0x55C, 0),
            (0x55C, 10_001),
            (0x55E, 0),
            (0x55E, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_assignment(model, 3, 1, 2).is_err());
        }
        for (offset, mode, index, from) in [
            (0x257, MODE_SPEED, 3, 1),
            (0x243, 3, 3, 1),
            (0x22F, MODE_PWM, 1, 32),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_assignment(model, index, from, 2).is_err());
        }
    }

    #[test]
    fn a_shared_assignment_requires_both_exact_groups_and_changes_only_the_moving_fan() {
        let mut bytes = fan_preset_report();
        bytes[0x244..0x246].copy_from_slice(&[0, 0x5C]);
        bytes[0x55C..0x55E].copy_from_slice(&1u16.to_be_bytes());
        bytes[0x59A..0x59C].copy_from_slice(&10_000u16.to_be_bytes());
        let before = Settings::from_report(&bytes).unwrap();
        let from = [false, false, true, true];
        let to = [false, true, false, false];
        let model = Model::Aquaero5;
        assert!(before.with_fan_assignment(model, 3, 1, 32).is_err());
        for i in 0..4 {
            let mut wrong = from;
            wrong[i] = !wrong[i];
            assert!(
                before
                    .with_shared_fan_assignment(model, 3, 1, 32, wrong, to)
                    .is_err(),
                "source {i}"
            );
            let mut wrong = to;
            wrong[i] = !wrong[i];
            assert!(
                before
                    .with_shared_fan_assignment(model, 3, 1, 32, from, wrong)
                    .is_err(),
                "destination {i}"
            );
        }
        for (index, source, destination) in [
            (usize::MAX, 1, 32),
            (1, 1, 32),
            (3, 0, 32),
            (3, 32, 1),
            (3, 1, 0),
            (3, 1, 1),
            (3, 1, u16::MAX),
        ] {
            assert!(
                before
                    .with_shared_fan_assignment(model, index, source, destination, from, to)
                    .is_err()
            );
        }
        let after = before
            .with_shared_fan_assignment(model, 3, 1, 32, from, to)
            .unwrap();
        assert_eq!(changed(&before, &after), [(0x259, 0x7B)]);
        assert_eq!(
            after.with_shared_fan_assignment(
                model,
                3,
                32,
                1,
                [false, true, false, true],
                [false, false, true, false]
            ),
            Ok(before)
        );
        for (offset, word) in [
            (0x001, 1013u16),
            (0x2F8, 0x5C),
            (0x2F8, 0x7B),
            (0x2F8, 0x7C),
            (0x224, 10_000),
            (0x23A, 10_001),
            (0x22E, 1),
            (0x242, 2),
            (0x55C, 0),
            (0x55C, 10_001),
            (0x59A, 0),
            (0x59A, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_fan_assignment(model, 3, 1, 32, from, to)
                    .is_err()
            );
        }
        bytes[0x230..0x232].fill(0xff);
        bytes[0x244..0x246].fill(0xff);
        let single = Settings::from_report(&bytes).unwrap();
        assert!(single.with_fan_assignment(model, 3, 1, 32).is_ok());
        assert!(
            single
                .with_shared_fan_assignment(
                    model,
                    3,
                    1,
                    32,
                    [false, false, false, true],
                    [false; 4]
                )
                .is_err()
        );
    }

    #[test]
    fn a_preset_write_needs_one_known_local_follower_and_a_reversible_value() {
        let bytes = fan_preset_report();
        let settings = Settings::from_report(&bytes).unwrap();
        for (output, preset, value) in [
            (4, 1, 6000),
            (1, 1, 6000),
            (3, 0, 6000),
            (3, 33, 6000),
            (3, 1, 0),
            (3, 1, 10_001),
            (3, 1, 5000),
        ] {
            assert!(
                settings
                    .with_fan_preset(Model::Aquaero5, output, preset, value)
                    .is_err()
            );
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x21C, 0x5C),
            (0x2F8, 0x5C),
            (0x21C, 0x7C),
            (0x2F8, 0x7C),
            (0x258, 0xFFFF),
            (0x24C, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
            (0x55C, 0),
            (0x55C, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_fan_preset(Model::Aquaero5, 3, 1, 6000)
                    .is_err()
            );
        }
        for (offset, mode, output, preset) in [
            (0x257, MODE_SPEED, 3, 1),
            (0x243, 3, 3, 1),
            (0x22F, MODE_PWM, 1, 32),
            (0x22F, MODE_PWM, 3, 1),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_fan_preset(Model::Aquaero5, output, preset, 6000)
                    .is_err()
            );
        }
    }

    #[test]
    fn a_shared_preset_and_its_undo_change_one_word_for_all_local_followers() {
        for (model, outputs, preset, id, offset, value) in [
            (
                Model::Aquaero5,
                [false, true, false, true],
                1,
                0x5C,
                0x55C,
                1,
            ),
            (
                Model::Aquaero6,
                [false, true, true, true],
                32,
                0x7B,
                0x59A,
                6789,
            ),
            (Model::Aquaero6, [true; 4], 32, 0x7B, 0x59A, 10_000),
        ] {
            let mut bytes = fan_preset_report();
            for (index, selected) in outputs.into_iter().enumerate() {
                if selected {
                    bytes[0x21B + 20 * index] = if model.can_pwm(index) {
                        MODE_PWM
                    } else {
                        MODE_POWER
                    };
                    let start = 0x21C + 20 * index;
                    bytes[start..start + 2].copy_from_slice(&[0, id]);
                }
            }
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                before.with_fan_preset(model, 1, preset, value),
                Err(SettingsError::PresetAssignment)
            );
            let after = before
                .with_shared_preset(model, outputs, preset, value)
                .unwrap();
            bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
            assert_eq!(after.as_report(), bytes.as_slice());
            assert_eq!(
                after.with_shared_preset(model, outputs, preset, 5000),
                Ok(before)
            );
        }
    }

    #[test]
    fn a_shared_preset_requires_the_exact_set_of_two_or_more_local_fans() {
        let model = Model::Aquaero5;
        let mut bytes = fan_preset_report();
        let single = Settings::from_report(&bytes).unwrap();
        assert_eq!(
            single.with_shared_preset(model, [false, false, false, true], 1, 6000),
            Err(SettingsError::SharedPresetAssignment)
        );
        bytes[0x231] = 0x5C;
        let pair = Settings::from_report(&bytes).unwrap();
        let outputs = [false, true, false, true];
        for (selected, preset) in [
            ([false; 4], 1),
            ([false, true, true, false], 1),
            ([false, true, true, true], 1),
            (outputs, 0),
            (outputs, 32),
            (outputs, 33),
        ] {
            assert_eq!(
                pair.with_shared_preset(model, selected, preset, 6000),
                Err(SettingsError::SharedPresetAssignment)
            );
        }
        for value in [0, 5000, 10_001] {
            assert!(pair.with_shared_preset(model, outputs, 1, value).is_err());
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x244, 0x5C),
            (0x2F8, 0x5C),
            (0x244, 0x7C),
            (0x2F8, 0x7C),
            (0x224, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
            (0x55C, 0),
            (0x55C, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_preset(model, outputs, 1, 6000)
                    .is_err()
            );
        }
        for (offset, mode) in [
            (0x22F, MODE_SPEED),
            (0x257, MODE_SPEED),
            (0x22F, MODE_PWM),
            (0x243, MODE_PWM),
            (0x243, 3),
            (0x257, 3),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_preset(model, outputs, 1, 6000)
                    .is_err()
            );
        }
    }

    fn fan_target_report() -> Vec<u8> {
        let mut bytes = fan_preset_report();
        bytes[0x230..0x232].copy_from_slice(&[0, 0x47]);
        bytes[0x258..0x25A].copy_from_slice(&[0, 0x40]);
        for offset in [0x59C, 0x60C] {
            bytes[offset..offset + 4].copy_from_slice(&[0, 0, 0x0D, 0xAC]);
        }
        bytes
    }

    #[test]
    fn a_pid_target_requires_one_local_fan_and_reversible_temperatures() {
        let bytes = fan_target_report();
        let settings = Settings::from_report(&bytes).unwrap();
        let model = Model::Aquaero5;
        for (output, pid) in [
            (4, 1),
            (usize::MAX, 1),
            (1, 1),
            (3, 0),
            (3, 9),
            (3, u16::MAX),
        ] {
            assert_eq!(
                settings.with_fan_target(model, output, pid, 3600),
                Err(SettingsError::TargetAssignment)
            );
        }
        assert_eq!(
            settings.with_fan_target(model, 3, 1, 3500),
            Err(SettingsError::TargetUnchanged)
        );
        for value in [i16::MIN, 99, 8001, 0x7FFF] {
            assert_eq!(
                settings.with_fan_target(model, 3, 1, value),
                Err(SettingsError::TargetValue)
            );
            let mut altered = bytes.clone();
            altered[0x59E..0x5A0].copy_from_slice(&value.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert_eq!(
                settings.with_fan_target(model, 3, 1, 3600),
                Err(SettingsError::TargetValue)
            );
        }
        for source in [0x0Cu16, 0x0F, 0x1A, 0x1B, 0x1C, 0x7FFF, 0xFFFF] {
            let mut altered = bytes.clone();
            altered[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert_eq!(
                settings.with_fan_target(model, 3, 1, 3600),
                Err(SettingsError::TargetSource)
            );
        }
        for (offset, word) in [
            (0x001, 1013u16),
            (0x21C, 0x40),
            (0x2F8, 0x40),
            (0x21C, 0x7C),
            (0x2F8, 0x7C),
            (0x258, 0xFFFF),
            (0x24C, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_target(model, 3, 1, 3600).is_err());
        }
        for (offset, mode) in [(0x257, MODE_SPEED), (0x243, 3), (0x22F, MODE_PWM)] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_target(model, 3, 1, 3600).is_err());
        }
    }

    #[test]
    fn targets_and_points_on_every_confirmed_source_write_what_a_local_input_writes() {
        let model = Model::Aquaero6;
        let accepted = (0x00u16..=0x0B).chain(0x10..=0x19);
        for source in accepted {
            assert!(TemperatureSource::confirmed(source));
            let mut bytes = fan_target_report();
            bytes[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let after = before.with_fan_target(model, 3, 1, 3600).unwrap();
            let mut expected = bytes.clone();
            expected[0x59E..0x5A0].copy_from_slice(&3600i16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
            assert_eq!(after.with_fan_target(model, 3, 1, 3500), Ok(before));

            let mut bytes = fan_curve_report();
            bytes[0x61C..0x61E].copy_from_slice(&source.to_be_bytes());
            let before = Settings::from_report(&bytes).unwrap();
            let after = before.with_fan_point(model, 3, 1, 2, 601).unwrap();
            let mut expected = bytes.clone();
            expected[0x642..0x644].copy_from_slice(&601u16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
            let restored = after.with_fan_point(model, 3, 1, 2, 600).unwrap();
            assert_eq!(restored.as_report(), bytes.as_slice());
            let after = before
                .with_fan_point_temperature(model, 3, 1, 2, 2401)
                .unwrap();
            let mut expected = bytes.clone();
            expected[0x622..0x624].copy_from_slice(&2401u16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
        }
        for source in (0x0Cu16..=0x0F)
            .chain(0x1A..=0x1B)
            .chain([0x1C, 0x7FFF, 0xFFFF])
        {
            assert!(!TemperatureSource::confirmed(source));
            let mut bytes = fan_target_report();
            bytes[0x59C..0x59E].copy_from_slice(&source.to_be_bytes());
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_target(model, 3, 1, 3600),
                Err(SettingsError::TargetSource)
            );
            let mut bytes = fan_curve_report();
            bytes[0x61C..0x61E].copy_from_slice(&source.to_be_bytes());
            let settings = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                settings.with_fan_point(model, 3, 1, 2, 601),
                Err(SettingsError::CurveSource)
            );
        }
    }

    #[test]
    fn a_shared_pid_target_and_its_undo_change_only_the_numbered_word() {
        for (model, outputs, pid, id, offset, value) in [
            (
                Model::Aquaero5,
                [false, true, false, true],
                1,
                0x40,
                0x59E,
                100,
            ),
            (
                Model::Aquaero6,
                [false, true, true, true],
                8,
                0x47,
                0x60E,
                3279,
            ),
            (Model::Aquaero6, [true; 4], 8, 0x47, 0x60E, 8000),
        ] {
            let mut bytes = fan_target_report();
            for (index, selected) in outputs.into_iter().enumerate() {
                if selected {
                    bytes[0x21B + 20 * index] = if model.can_pwm(index) {
                        MODE_PWM
                    } else {
                        MODE_POWER
                    };
                    let start = 0x21C + 20 * index;
                    bytes[start..start + 2].copy_from_slice(&[0, id]);
                }
            }
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                before.with_fan_target(model, 1, pid, value),
                Err(SettingsError::TargetAssignment)
            );
            let after = before
                .with_shared_target(model, outputs, pid, value)
                .unwrap();
            bytes[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
            assert_eq!(after.as_report(), bytes.as_slice());
            assert_eq!(
                after.with_shared_target(model, outputs, pid, 3500),
                Ok(before)
            );
        }
    }

    #[test]
    fn a_shared_pid_target_requires_all_and_only_its_local_fans() {
        let model = Model::Aquaero5;
        let mut bytes = fan_target_report();
        let single = Settings::from_report(&bytes).unwrap();
        assert_eq!(
            single.with_shared_target(model, [false, false, false, true], 1, 3600),
            Err(SettingsError::SharedTargetAssignment)
        );
        bytes[0x231] = 0x40;
        let pair = Settings::from_report(&bytes).unwrap();
        let outputs = [false, true, false, true];
        for (selected, pid) in [
            ([false; 4], 1),
            ([false, true, true, false], 1),
            ([false, true, true, true], 1),
            (outputs, 0),
            (outputs, 8),
            (outputs, 9),
        ] {
            assert_eq!(
                pair.with_shared_target(model, selected, pid, 3600),
                Err(SettingsError::SharedTargetAssignment)
            );
        }
        for value in [99, 3500, 8001] {
            assert!(pair.with_shared_target(model, outputs, 1, value).is_err());
        }
        for (offset, word) in [
            (0x244, 0x40u16),
            (0x2F8, 0x40),
            (0x244, 0x7C),
            (0x2F8, 0x7C),
            (0x224, 10_000),
            (0x24E, 1999),
            (0x24E, 10_001),
            (0x59C, 0x0C),
            (0x59C, 0x1A),
            (0x59E, 0x7FFF),
            (0x59E, 8001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_target(model, outputs, 1, 3600)
                    .is_err()
            );
        }
        for (offset, mode) in [
            (0x22F, MODE_SPEED),
            (0x257, MODE_SPEED),
            (0x22F, MODE_PWM),
            (0x257, 3),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(
                settings
                    .with_shared_target(model, outputs, 1, 3600)
                    .is_err()
            );
        }
    }

    fn fan_curve_report() -> Vec<u8> {
        let mut bytes = fan_preset_report();
        bytes[0x230..0x232].copy_from_slice(&[0, 0x5B]);
        bytes[0x258..0x25A].copy_from_slice(&[0, 0x58]);
        for base in [0x61C, 0x660, 0x6A4, 0x6E8] {
            bytes[base..base + 4].copy_from_slice(&[0, 7, 0x27, 0x10]);
            for i in 0..16 {
                let temperature = if i == 15 {
                    10_000
                } else {
                    1900 + i as u16 * 500
                };
                let power = if i == 15 { 10_000 } else { i as u16 * 600 };
                for (at, value) in [(base + 4 + 2 * i, temperature), (base + 36 + 2 * i, power)] {
                    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
                }
            }
        }
        bytes
    }

    #[test]
    fn an_interior_curve_edit_and_undo_touch_only_the_selected_word_among_identical_curves() {
        let bytes = fan_curve_report();
        let before = Settings::from_report(&bytes).unwrap();
        for (model, output, curve, point, temperature, degrees, power) in [
            (Model::Aquaero5, 3, 1, 2, 0x622, 2000, 1),
            (Model::Aquaero6, 3, 1, 2, 0x622, 2860, 1200),
            (Model::Aquaero5, 1, 4, 15, 0x708, 8440, 7800),
            (Model::Aquaero6, 1, 4, 15, 0x708, 9960, 10_000),
        ] {
            for (offset, edit, value) in [
                (
                    temperature,
                    Settings::with_fan_point_temperature as fn(&Settings, _, _, _, _, _) -> _,
                    degrees,
                ),
                (temperature + 32, Settings::with_fan_point, power),
            ] {
                let after = edit(&before, model, output, curve, point, value).unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                crate::checksum::assert_report(
                    after.as_report(),
                    &expected,
                    format_args!("curve {curve}, point {point}, offset {offset:#x}"),
                );
                assert_eq!(
                    edit(&after, model, output, curve, point, before.word(offset)).as_ref(),
                    Ok(&before)
                );
            }
        }
    }

    #[test]
    fn the_first_point_output_and_undo_change_only_its_word_up_to_point_2() {
        for model in [Model::Aquaero5, Model::Aquaero6] {
            let mut bytes = fan_curve_report();
            for base in [0x61C, 0x660, 0x6A4, 0x6E8] {
                bytes[base + 2..base + 4].copy_from_slice(&2400u16.to_be_bytes());
                bytes[base + 36..base + 38].copy_from_slice(&300u16.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            for (output, curve, offset, value) in [
                (3, 1, 0x640, 1),
                (3, 1, 0x640, 299),
                (3, 1, 0x640, 600),
                (1, 4, 0x70C, 301),
            ] {
                let after = before
                    .with_fan_point(model, output, curve, 1, value)
                    .unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                assert_eq!(after.as_report(), expected.as_slice());
                assert_eq!(
                    after.with_fan_point(model, output, curve, 1, 300),
                    Ok(before.clone())
                );
            }
            for value in [0, 601, u16::MAX] {
                assert_eq!(
                    before.with_fan_point(model, 3, 1, 1, value),
                    Err(SettingsError::PointPower)
                );
            }
            assert_eq!(
                before.with_fan_point(model, 3, 1, 1, 300),
                Err(SettingsError::PointUnchanged)
            );

            bytes[0x244..0x246].copy_from_slice(&[0, 0x58]);
            let outputs = [false, false, true, true];
            let before = Settings::from_report(&bytes).unwrap();
            assert_eq!(
                before.with_fan_point(model, 3, 1, 1, 450),
                Err(SettingsError::CurveAssignment)
            );
            let after = before.with_shared_point(model, outputs, 1, 1, 450).unwrap();
            let mut expected = bytes.clone();
            expected[0x640..0x642].copy_from_slice(&450u16.to_be_bytes());
            assert_eq!(after.as_report(), expected.as_slice());
            assert_eq!(
                after.with_shared_point(model, outputs, 1, 1, 300),
                Ok(before)
            );
            bytes[0x61E..0x620].copy_from_slice(&2401u16.to_be_bytes());
            let high_start = Settings::from_report(&bytes).unwrap();
            for value in [299, 301] {
                assert_eq!(
                    high_start.with_shared_point(model, outputs, 1, 1, value),
                    Err(SettingsError::FirstPointStart)
                );
            }
            assert!(
                high_start
                    .with_shared_point(model, outputs, 1, 2, 601)
                    .is_ok()
            );
        }
    }

    #[test]
    fn the_last_point_moves_between_28_and_100_degrees_and_back_at_full_output() {
        for model in [Model::Aquaero5, Model::Aquaero6] {
            for (curve, offset) in (1u16..=4).zip([0x63E, 0x682, 0x6C6, 0x70A]) {
                let mut bytes = fan_curve_report();
                for base in [0x61C, 0x660, 0x6A4, 0x6E8] {
                    bytes[base + 2..base + 4].copy_from_slice(&2799u16.to_be_bytes());
                    for i in 0..15 {
                        let at = base + 4 + 2 * i;
                        bytes[at..at + 2].copy_from_slice(&(2200 + 40 * i as u16).to_be_bytes());
                    }
                }
                let id = (0x57 + curve).to_be_bytes();
                bytes[0x258..0x25A].copy_from_slice(&id);
                bytes[0x26C..0x26E].fill(0xff);
                let outputs = [false, true, false, true];
                for shared in [false, true] {
                    bytes[0x230..0x232].copy_from_slice(if shared { &id } else { &[0xff; 2] });
                    let before = Settings::from_report(&bytes).unwrap();
                    let edit = |settings: &Settings, value| {
                        if shared {
                            settings.with_shared_point_temperature(model, outputs, curve, 16, value)
                        } else {
                            settings.with_fan_point_temperature(model, 3, curve, 16, value)
                        }
                    };
                    let mut aquabus = bytes.clone();
                    aquabus[0x26C..0x26E].copy_from_slice(&id);
                    assert!(edit(&Settings::from_report(&aquabus).unwrap(), 2800).is_err());
                    let after = edit(&before, 2800).unwrap();
                    let mut expected = bytes.clone();
                    expected[offset..offset + 2].copy_from_slice(&[0x0A, 0xF0]);
                    assert_eq!(after.as_report(), expected.as_slice());
                    assert_eq!(edit(&after, 10_000), Ok(before));
                }
            }
        }
    }

    #[test]
    fn the_last_temperature_requires_room_for_undo_above_start_and_point_15() {
        let model = Model::Aquaero5;
        let outputs = [false, true, false, true];
        for (start, previous, old, power, low) in [
            (0u16, 2759u16, 2800u16, 10_000u16, Some(2800)),
            (0, 2759, 2799, 10_000, None),
            (0, 2761, 2800, 10_000, None),
            (0, 2761, 2801, 10_000, Some(2801)),
            (2800, 2759, 2800, 10_000, None),
            (2801, 2759, 2800, 10_000, None),
            (2800, 2759, 2801, 10_000, Some(2801)),
            (0, 2759, 2800, 9999, None),
            (0, 2759, 2800, 10_001, None),
            (0, 9959, 10_000, 10_000, Some(9999)),
            (0, 9960, 10_000, 10_000, None),
            (9999, 2759, 10_000, 10_000, None),
            (0, 2759, 10_001, 10_000, None),
            (0, 2759, 0x7fff, 10_000, None),
        ] {
            let mut bytes = fan_curve_report();
            for i in 0..14 {
                let at = 0x620 + 2 * i;
                bytes[at..at + 2].copy_from_slice(&(2000 + 50 * i as u16).to_be_bytes());
            }
            for (at, word) in [
                (0x61E, start),
                (0x63C, previous),
                (0x63E, old),
                (0x65E, power),
            ] {
                bytes[at..at + 2].copy_from_slice(&word.to_be_bytes());
            }
            let single = Settings::from_report(&bytes).unwrap();
            let curve = single.controls().unwrap().curves[0];
            assert_eq!(
                curve.point_temperature_range(16).ok(),
                low.map(|min| (min, 10_000))
            );
            bytes[0x231] = 0x58;
            let shared = Settings::from_report(&bytes).unwrap();
            assert!(single.with_fan_point(model, 3, 1, 16, 9999).is_err());
            assert!(
                shared
                    .with_shared_point(model, outputs, 1, 16, 9999)
                    .is_err()
            );
            for value in [2799, 2800, 2801, 2802, 9998, 9999, 10_000, 10_001, u16::MAX] {
                let allowed =
                    low.is_some_and(|min| (min..=10_000).contains(&value) && value != old);
                assert_eq!(
                    single
                        .with_fan_point_temperature(model, 3, 1, 16, value)
                        .is_ok(),
                    allowed
                );
                assert_eq!(
                    shared
                        .with_shared_point_temperature(model, outputs, 1, 16, value)
                        .is_ok(),
                    allowed
                );
            }
        }
    }

    #[test]
    fn shared_curve_edits_and_undo_change_only_the_numbered_word_among_identical_curves() {
        for (model, outputs, curve, point, temperature) in [
            (Model::Aquaero5, [true, false, false, true], 1u16, 2, 0x622),
            (Model::Aquaero6, [true; 4], 2, 7, 0x670),
            (Model::Aquaero5, [false, true, true, true], 3, 8, 0x6B6),
            (Model::Aquaero6, [false, true, true, false], 4, 15, 0x708),
        ] {
            let mut bytes = fan_curve_report();
            bytes[0x26C..0x26E].fill(0xff);
            for (i, selected) in outputs.into_iter().enumerate() {
                bytes[0x21B + 20 * i] = if !selected {
                    MODE_SPEED
                } else if model.can_pwm(i) {
                    MODE_PWM
                } else {
                    MODE_POWER
                };
                let at = 0x21C + 20 * i;
                let id = if selected { 0x57 + curve } else { 0xffff };
                bytes[at..at + 2].copy_from_slice(&id.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            for (offset, edit, gap) in [
                (
                    temperature,
                    Settings::with_shared_point_temperature as fn(&Settings, _, _, _, _, _) -> _,
                    40,
                ),
                (temperature + 32, Settings::with_shared_point, 0),
            ] {
                let value = before.word(offset + 2) - gap;
                let after = edit(&before, model, outputs, curve, point, value).unwrap();
                let mut expected = bytes.clone();
                expected[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
                crate::checksum::assert_report(
                    after.as_report(),
                    &expected,
                    format_args!("curve {curve}, point {point}, offset {offset:#x}"),
                );
                assert_eq!(
                    edit(&after, model, outputs, curve, point, before.word(offset)).as_ref(),
                    Ok(&before)
                );
            }
        }
    }

    #[test]
    fn a_curve_start_changes_only_its_own_word_and_returns_exactly() {
        let model = Model::Aquaero6;
        for (outputs, slots) in [
            (vec![1], vec![]),
            (vec![0, 3], vec![]),
            (vec![2], vec![0, 7]),
            (vec![], vec![4]),
        ] {
            for curve in 1..=4u16 {
                let mut bytes = fan_curve_report();
                for i in 0..12 {
                    bytes[0x21C + 20 * i..0x21E + 20 * i].fill(0xff);
                }
                for i in outputs.iter().copied().chain(slots.iter().map(|i| i + 4)) {
                    bytes[0x21B + 20 * i] = if i < 4 { MODE_PWM } else { MODE_POWER };
                    bytes[0x210 + 20 * i..0x214 + 20 * i].copy_from_slice(&[0, 0, 0x27, 0x10]);
                    bytes[0x21C + 20 * i..0x21E + 20 * i]
                        .copy_from_slice(&(0x57 + curve).to_be_bytes());
                }
                let before = Settings::from_report(&bytes).unwrap();
                let group = Group {
                    outputs: std::array::from_fn(|i| outputs.contains(&i)),
                    aquabus: std::array::from_fn(|i| slots.contains(&i)),
                };
                let offset = 0x61E + 68 * usize::from(curve - 1);
                for start in [1900, 1999, 9999] {
                    let after = before.with_curve_start(model, group, curve, start).unwrap();
                    let mut expected = bytes.clone();
                    expected[offset..offset + 2].copy_from_slice(&start.to_be_bytes());
                    assert_eq!(after.as_report(), expected);
                    assert_eq!(
                        after.with_curve_start(model, group, curve, 10_000),
                        Ok(before.clone())
                    );
                }
                for (start, error) in [
                    (10_000, SettingsError::StartUnchanged),
                    (-1, SettingsError::StartValue),
                    (1899, SettingsError::StartValue),
                    (10_001, SettingsError::StartValue),
                    (0x7fff, SettingsError::StartValue),
                ] {
                    assert_eq!(
                        before.with_curve_start(model, group, curve, start),
                        Err(error)
                    );
                }
                let mut early = bytes.clone();
                early[offset..offset + 2].copy_from_slice(&1899i16.to_be_bytes());
                assert_eq!(
                    Settings::from_report(&early)
                        .unwrap()
                        .with_curve_start(model, group, curve, 2000),
                    Err(SettingsError::StartOutside)
                );
                for source in [0x18u16, 0x19] {
                    let mut on_virtual = bytes.clone();
                    on_virtual[offset - 2..offset].copy_from_slice(&source.to_be_bytes());
                    assert_eq!(
                        Settings::from_report(&on_virtual)
                            .unwrap()
                            .with_curve_start(model, group, curve, 2000),
                        Err(SettingsError::StartVirtual)
                    );
                }
                for wrong in [
                    Group {
                        outputs: group.outputs.map(|used| !used),
                        ..group
                    },
                    Group {
                        aquabus: group.aquabus.map(|used| !used),
                        ..group
                    },
                    Group::local([false; OUTPUT_COUNT]),
                ] {
                    assert!(before.with_curve_start(model, wrong, curve, 2000).is_err());
                }
                for other in [0, curve % 4 + 1, 5] {
                    assert!(before.with_curve_start(model, group, other, 2000).is_err());
                }
            }
        }
    }

    #[test]
    fn shared_points_require_the_exact_local_fans_and_reversible_values() {
        let model = Model::Aquaero5;
        let mut bytes = fan_curve_report();
        let refuse_group = |settings: &Settings, selected, curve| {
            assert_eq!(
                settings.with_shared_point(model, selected, curve, 2, 601),
                Err(SettingsError::SharedCurveAssignment)
            );
            assert_eq!(
                settings.with_shared_point_temperature(model, selected, curve, 2, 2401),
                Err(SettingsError::SharedCurveAssignment)
            );
        };
        refuse_group(
            &Settings::from_report(&bytes).unwrap(),
            [false, false, false, true],
            1,
        );
        bytes[0x231] = 0x58;
        let pair = Settings::from_report(&bytes).unwrap();
        let outputs = [false, true, false, true];
        for (selected, curve) in [
            ([false; 4], 1),
            ([false, true, true, false], 1),
            ([false, true, true, true], 1),
            (outputs, 0),
            (outputs, 4),
            (outputs, 5),
        ] {
            refuse_group(&pair, selected, curve);
        }
        assert_eq!(
            pair.with_fan_point(model, 1, 1, 2, 601),
            Err(SettingsError::CurveAssignment)
        );
        assert_eq!(
            pair.with_fan_point_temperature(model, 1, 1, 2, 2401),
            Err(SettingsError::CurveAssignment)
        );
        for (point, power, temperature) in [
            (1, 1, 2000),
            (2, 0, 1999),
            (2, 600, 2400),
            (2, 1201, 2861),
            (16, 9999, 9900),
        ] {
            assert!(
                pair.with_shared_point(model, outputs, 1, point, power)
                    .is_err()
            );
            assert!(
                pair.with_shared_point_temperature(model, outputs, 1, point, temperature)
                    .is_err()
            );
        }
        let refuse = |bytes: &[u8]| {
            let settings = Settings::from_report(bytes).unwrap();
            assert!(
                settings
                    .with_shared_point(model, outputs, 1, 2, 601)
                    .is_err()
            );
            assert!(
                settings
                    .with_shared_point_temperature(model, outputs, 1, 2, 2401)
                    .is_err()
            );
        };
        for (offset, word) in [
            (0x244, 0x58u16),
            (0x2F8, 0x58),
            (0x244, 0x7C),
            (0x2F8, 0x7C),
            (0x224, 10_000),
            (0x24E, 10_001),
            (0x61C, 0x0C),
            (0x61E, 0x7FFF),
            (0x642, 0),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            refuse(&altered);
        }
        for (offset, mode) in [
            (0x22F, MODE_SPEED),
            (0x257, MODE_SPEED),
            (0x22F, MODE_PWM),
            (0x243, 3),
        ] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            refuse(&altered);
        }
    }

    #[test]
    fn a_temperature_change_leaves_room_for_undo_without_touching_or_crossing_start() {
        let model = Model::Aquaero6;
        let settings = Settings::from_report(&fan_curve_report()).unwrap();
        for (point, value) in [
            (2, 1999),
            (2, 2400),
            (2, 2861),
            (15, 8439),
            (15, 9961),
            (15, 10_001),
            (15, u16::MAX),
        ] {
            assert!(
                settings
                    .with_fan_point_temperature(model, 3, 1, point, value)
                    .is_err()
            );
        }
        for (start, left, old, right, range) in [
            (2400u16, 1900u16, 2400u16, 2900u16, None),
            (2300, 1900, 2400, 2900, Some((2301, 2860))),
            (2500, 1900, 2400, 2900, Some((2000, 2499))),
            (0, 1900, 1999, 2900, None),
            (0, 2361, 2400, 2900, None),
            (0, 1900, 2400, 2439, None),
            (0, 2360, 2400, 2440, None),
            (0, 2360, 2400, 2441, Some((2400, 2401))),
        ] {
            let mut bytes = fan_curve_report();
            for (at, value) in [(0x61E, start), (0x620, left), (0x622, old), (0x624, right)] {
                bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
            }
            let before = Settings::from_report(&bytes).unwrap();
            let curve = before.controls().unwrap().curves[0];
            assert_eq!(curve.point_temperature_range(2).ok(), range);
            bytes[0x231] = 0x58;
            let pair = Settings::from_report(&bytes).unwrap();
            let outputs = [false, true, false, true];
            for value in [2200, 2300, 2301, 2401, 2499, 2500, 2600] {
                let after = before.with_fan_point_temperature(model, 3, 1, 2, value);
                let shared = pair.with_shared_point_temperature(model, outputs, 1, 2, value);
                assert_eq!(shared.is_ok(), after.is_ok());
                assert_eq!(
                    after.is_ok(),
                    range.is_some_and(|(min, max)| (min..=max).contains(&value))
                );
                if let Ok(after) = after {
                    assert_eq!(
                        after.with_fan_point_temperature(model, 3, 1, 2, old),
                        Ok(before.clone())
                    );
                }
            }
            assert!(before.with_fan_point(model, 3, 1, 2, 601).is_ok());
        }
    }

    #[test]
    fn a_point_change_for_one_local_fan_requires_a_valid_curve_and_assignment() {
        let bytes = fan_curve_report();
        let settings = Settings::from_report(&bytes).unwrap();
        let model = Model::Aquaero5;
        for (output, curve) in [
            (4, 1),
            (usize::MAX, 1),
            (1, 1),
            (3, 0),
            (3, 5),
            (3, u16::MAX),
        ] {
            assert_eq!(
                settings.with_fan_point(model, output, curve, 2, 601),
                Err(SettingsError::CurveAssignment)
            );
            assert_eq!(
                settings.with_fan_point_temperature(model, output, curve, 2, 2401),
                Err(SettingsError::CurveAssignment)
            );
        }
        for point in [0, 16, 17, u16::MAX] {
            assert_eq!(
                settings.with_fan_point(model, 3, 1, point, 601),
                Err(SettingsError::PointNumber)
            );
        }
        for point in [0, 1, 17, u16::MAX] {
            assert_eq!(
                settings.with_fan_point_temperature(model, 3, 1, point, 2401),
                Err(SettingsError::PointTemperatureNumber)
            );
        }
        for (point, value) in [
            (1, 1),
            (1, 600),
            (2, 0),
            (2, 1201),
            (3, 599),
            (15, 10_001),
            (15, u16::MAX),
        ] {
            assert_eq!(
                settings.with_fan_point(model, 3, 1, point, value),
                Err(SettingsError::PointPower)
            );
        }
        assert_eq!(
            settings.with_fan_point(model, 3, 1, 2, 600),
            Err(SettingsError::PointUnchanged)
        );
        for (offset, word) in [
            (0x001, 1013u16),
            (0x21C, 0x58),
            (0x2F8, 0x58),
            (0x2F8, 0x7C),
            (0x258, 0xFFFF),
            (0x24C, 10_000),
            (0x24E, 10_001),
            (0x61C, 0x0F),
            (0x61C, 0x1A),
            (0x61C, 0xFFFF),
            (0x61E, 0x7FFF),
            (0x61E, 10_001),
            (0x61E, 0xFFFF),
            (0x620, 0xFFFF),
            (0x622, 0),
            (0x63E, 8399),
            (0x63E, 10_001),
            (0x63E, 0x7FFF),
            (0x642, 0),
            (0x65E, 8399),
            (0x65E, 10_001),
        ] {
            let mut altered = bytes.clone();
            altered[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_point(model, 3, 1, 2, 601).is_err());
            assert!(
                settings
                    .with_fan_point_temperature(model, 3, 1, 2, 2401)
                    .is_err()
            );
        }
        for (offset, mode) in [(0x257, MODE_SPEED), (0x243, 3), (0x22F, MODE_PWM)] {
            let mut altered = bytes.clone();
            altered[offset] = mode;
            let settings = Settings::from_report(&altered).unwrap();
            assert!(settings.with_fan_point(model, 3, 1, 2, 601).is_err());
            assert!(
                settings
                    .with_fan_point_temperature(model, 3, 1, 2, 2401)
                    .is_err()
            );
        }
    }

    #[test]
    fn mode_changes_require_known_modes_and_preserve_speed_regulation() {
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
        let mut report = report();
        report[599] = 0x03;
        let settings = Settings::from_report(&report).unwrap();

        assert_eq!(
            settings.with_modes(&[(0, OutputMode::Dc)], Model::Aquaero6),
            Err(SettingsError::UnknownMode {
                index: 3,
                found: 0x03
            })
        );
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
    }

    #[test]
    fn writing_is_refused_unless_the_descriptor_gives_report_0x0b_as_2707_bytes() {
        assert_eq!(check_writable(&descriptor(0x0a92, 0x0006)), Ok(()));

        assert_eq!(
            check_writable(&descriptor(0x0400, 0x0006)),
            Err(SettingsError::DescribedLength {
                expected: 2707,
                found: Some(1025)
            })
        );
        assert_eq!(
            check_writable(&descriptor(0x0a92, 0x0004)),
            Err(SettingsError::DescribedCommand { found: Some(5) })
        );
    }

    #[test]
    fn a_software_sensor_report_holds_eight_signed_temperatures_and_marks_missing_ones() {
        let mut values = SoftwareValues::default();
        values[0] = Some(383);
        values[1] = Some(-250);
        values[2] = Some(i16::MAX);
        values[3] = Some(i16::MIN);
        values[5] = Some(1639);
        assert_eq!(
            software_sensor_report(&values),
            [
                0x07, 0x01, 0x7F, 0xFF, 0x06, 0x7F, 0xFE, 0x80, 0x02, 0x7F, 0xFF, 0x06, 0x67, 0x7F,
                0xFF, 0x7F, 0xFF
            ]
        );
    }

    #[test]
    fn software_sensors_need_output_report_0x07_as_17_bytes() {
        let bytes = descriptor(0x0a92, 0x0006);
        assert!(takes_software_sensors(&bytes));
        assert!(!takes_software_sensors(&[]));
        let mut longer = bytes;
        let report = [0x85, 0x07, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x96];
        let at = longer
            .windows(report.len())
            .position(|w| w == report)
            .unwrap();
        longer[at + report.len()] = 0x11;
        assert!(!takes_software_sensors(&longer));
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
    }

    #[test]
    fn issue_144_local_and_aquabus_fans_keep_their_controllers_and_curve_points() {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[..3].copy_from_slice(&[0x0B, 0x04, 0xB0]);
        report[0x21C..0x21E].copy_from_slice(&[0x00, 0x5C]);
        report[0x230..0x232].copy_from_slice(&[0x00, 0x5D]);
        report[0x244..0x246].copy_from_slice(&[0x00, 0x40]);
        report[0x258..0x25A].copy_from_slice(&[0xFF, 0xFF]);
        report[0x26C..0x26E].copy_from_slice(&[0x00, 0x59]);
        report[0x280..0x282].copy_from_slice(&[0x00, 0x59]);
        report[0x294..0x296].copy_from_slice(&[0x00, 0x59]);
        report[0x2A8..0x2AA].copy_from_slice(&[0x00, 0x41]);
        report[0x59C..0x5A0].copy_from_slice(&[0x00, 0x10, 0x03, 0x20]);
        report[0x5AC..0x5B0].copy_from_slice(&[0x00, 0x11, 0x05, 0x14]);
        report[0x177..0x17C].copy_from_slice(&hex("01 13 88 01 2c"));
        report[0x660..0x668].copy_from_slice(&hex("00 15 22 f1 07 d0 09 e2"));
        report[0x682..0x688].copy_from_slice(&hex("27 10 07 d0 09 e5"));
        report[0x6A2..0x6A4].copy_from_slice(&hex("27 10"));

        let controls = Settings::from_report(&report).unwrap().controls().unwrap();
        let outputs = controls.outputs;
        assert_eq!(outputs.map(|output| output.id), [0x5C, 0x5D, 0x40, 0xFFFF]);
        let Controller::Pid {
            number,
            source,
            target,
        } = outputs[2].controller
        else {
            panic!("output 3 follows a PID controller");
        };
        assert_eq!(number, 1);
        assert_eq!(
            TemperatureSource::from_raw(source),
            Some(TemperatureSource::Software(1))
        );
        assert_eq!(target, Some(800));
        let curve = Controller::Curve {
            number: 2,
            source: 0x15,
            start: Some(8945),
        };
        assert_eq!(controls.aquabus[..3], [curve; 3]);
        assert_eq!(
            controls.aquabus[3],
            Controller::Pid {
                number: 2,
                source: 0x11,
                target: Some(1300),
            }
        );
        let curve = controls.curves[1];
        assert_eq!(curve.source, 0x15);
        assert_eq!(curve.start, Some(8945));
        for (index, temperature, power) in [(0, 2000, 2000), (1, 2530, 2533), (15, 10000, 10000)] {
            assert_eq!(curve.points[index].temperature, Some(temperature));
            assert_eq!(curve.points[index].power, power);
        }
        let sensor = controls.software[0];
        assert_eq!(sensor.state, 1);
        assert_eq!(sensor.fallback, Some(5000));
        assert_eq!(sensor.timeout, 300);
    }

    fn put_word(report: &mut [u8], offset: usize, word: u16) {
        report[offset..offset + 2].copy_from_slice(&word.to_be_bytes());
    }

    fn issue_144_software_settings() -> Vec<u8> {
        let mut report = vec![0; SETTINGS_REPORT_LEN];
        report[..3].copy_from_slice(&[0x0B, 0x04, 0xB0]);
        for n in 0..VIRTUAL_SENSOR_COUNT {
            let block = VIRTUAL_SETTINGS_START + n * VIRTUAL_SETTINGS_LEN;
            report[block..block + 6].fill(0xFF);
        }
        for n in 0..8 {
            put_word(&mut report, PID_START + PID_LEN * n, 0xFFFF);
        }
        for n in 0..16 {
            put_word(&mut report, TWO_POINT_START + TWO_POINT_LEN * n, 0xFFFF);
        }
        for n in 0..4 {
            put_word(&mut report, CURVE_START + CURVE_LEN * n, 0xFFFF);
        }
        let slots = [
            0x5C, 0x5D, 0x40, 0xFFFF, 0x59, 0x59, 0x59, 0x41, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF,
        ];
        for (n, id) in slots.into_iter().enumerate() {
            let block = FAN_BLOCK_START + FAN_BLOCK_LEN * n;
            put_word(&mut report, block + CONTROLLER_OFFSET, id);
        }
        report[0x15B..0x162].copy_from_slice(&hex("00 00 00 10 ff ff 03"));
        report[0x59C..0x5A0].copy_from_slice(&hex("00 10 03 20"));
        report[0x5AC..0x5B0].copy_from_slice(&hex("00 11 05 14"));
        report[0x5BC..0x5C0].copy_from_slice(&hex("00 10 03 20"));
        report[0x660..0x664].copy_from_slice(&hex("00 15 22 f1"));
        report
    }

    #[test]
    fn issue_144_software_sensors_reach_fan_3_and_aquabus_slots_5_to_8() {
        let controls = Settings::from_report(&issue_144_software_settings())
            .unwrap()
            .controls()
            .unwrap();
        let users = controls.software_users();
        let pid = |number| Controller::Pid {
            number,
            source: 0x10,
            target: Some(800),
        };
        assert_eq!(
            users[0],
            SoftwareUsers {
                virtual_sensors: vec![1],
                controllers: vec![pid(1), pid(3)],
                slots: vec![3],
                unclear: false,
            }
        );
        assert_eq!(
            users[1],
            SoftwareUsers {
                controllers: vec![Controller::Pid {
                    number: 2,
                    source: 0x11,
                    target: Some(1300),
                }],
                slots: vec![8],
                ..SoftwareUsers::default()
            }
        );
        assert_eq!(
            users[5],
            SoftwareUsers {
                controllers: vec![Controller::Curve {
                    number: 2,
                    source: 0x15,
                    start: Some(8945),
                }],
                slots: vec![5, 6, 7],
                ..SoftwareUsers::default()
            }
        );
        for sensor in [2, 3, 4, 6, 7] {
            assert_eq!(users[sensor], SoftwareUsers::default());
        }
    }

    #[test]
    fn firmware_2104_status_readings_keep_the_871_byte_offsets() {
        let mut report = vec![0u8; 903];
        report[0] = STATUS_REPORT_ID;
        let mut put = |offset: usize, words: &[u16]| {
            for (n, word) in words.iter().enumerate() {
                report[offset + 2 * n..offset + 2 * n + 2].copy_from_slice(&word.to_be_bytes());
            }
        };
        put(0x05, &[1200, 0x1234, 0x5678, 2104, 0, 5600]);
        put(
            0x65,
            &[2584, 0x7FFF, 2609, 0x7FFF, 0x7FFF, 2489, 0x7FFF, 2509],
        );
        put(
            0x75,
            &[0x7FFF, 0x7FFF, 2881, 0, 0x7FFF, 0x7FFF, 0x7FFF, 0x7FFF],
        );
        put(0x85, &[5000; 8]);
        put(0x95, &[(-2881i16) as u16, 0x7FFF, 0x7FFF, 0x7FFF]);
        put(0x9D, &[0x7FFF; 16]);
        put(0xBD, &[2685, 2685, 2713, 2713]);
        put(0xC5, &[0x7FFF; 8]);
        put(0xF9, &[0, 0]);
        put(0xFD, &[0x7FFF; 12]);
        put(0x167, &[1447, 10000, 1189, 113, 134, 0]);
        put(0x173, &[0, 10000, 1197, 0, 0, 0]);
        put(0x17F, &[0, 10000, 1193, 0, 0, 0]);
        put(0x18B, &[1723, 10000, 1199, 96, 115, 0]);
        for n in 4..FAN_COUNT {
            put(0x167 + 12 * n, &[0xFFFF, 10000]);
        }
        for n in 0..6 {
            put(0x1F7 + 8 * n, &[0x02FF, 0xFFFF, 0xFFFF, 0xFFFF]);
        }
        put(0x23F, &[10000, 0, 3421, 0, 10000, 10000]);
        report[0x380] = 0x01;

        let readings = Readings::from_report(&report).unwrap();
        assert_eq!(
            readings.status,
            Status {
                structure: 1200,
                firmware: 2104,
                hardware: 5600
            }
        );
        let none = None;
        assert_eq!(
            readings.temperatures,
            [
                Some(2584),
                none,
                Some(2609),
                none,
                none,
                Some(2489),
                none,
                Some(2509)
            ]
        );
        assert_eq!(
            readings.expansion_temperatures,
            [none, none, Some(2881), Some(0), none, none, none, none]
        );
        assert_eq!(readings.software_sensors, [Some(5000); 8]);
        assert_eq!(readings.virtual_sensors, [Some(-2881), none, none, none]);
        let sources = readings.sources();
        assert_eq!(sources[..8], readings.temperatures);
        assert_eq!(sources[8..16], readings.expansion_temperatures);
        assert_eq!(sources[16..24], readings.software_sensors);
        assert_eq!(sources[24..], readings.virtual_sensors);
        assert_eq!(readings.aquabus_sensors, [none; 16]);
        let mut amplifiers = [None; AMPLIFIER_COUNT];
        amplifiers[..4].copy_from_slice(&[Some(2685), Some(2685), Some(2713), Some(2713)]);
        assert_eq!(readings.amplifiers, amplifiers);
        let mut flows = [None; FLOW_COUNT];
        flows[..2].copy_from_slice(&[Some(0), Some(0)]);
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
        fans[0] = fan(1447, 10000, 1189, 113, 134);
        fans[1] = fan(0, 10000, 1197, 0, 0);
        fans[2] = fan(0, 10000, 1193, 0, 0);
        fans[3] = fan(1723, 10000, 1199, 96, 115);
        assert_eq!(readings.fans, fans);
        assert_eq!(readings.pumps, [PumpReading::default(); 6]);
        assert_eq!(readings.led_channels, [10000, 0, 3421]);
        assert_eq!(readings.relay, 0);
        assert_eq!(readings.power_outputs, [10000; 2]);

        let written = readings.to_report(2104, 5600);
        assert_eq!(written.len(), 903);
        assert_eq!(Readings::from_report(&written), Ok(readings));
        assert_eq!(written[0x65..0x24B], report[0x65..0x24B]);
        let short = readings.to_report(2099, 5600);
        assert_eq!(short.len(), 871);
        let mut expected = readings;
        expected.status.firmware = 2099;
        assert_eq!(Readings::from_report(&short), Ok(expected));
    }

    #[test]
    fn aquaero_6_output_words_are_independent_of_the_second_led_triplet_and_presets() {
        let mut report = [0; 903];
        report[0] = 1;
        report[5..7].copy_from_slice(&1200u16.to_be_bytes());
        report[11..13].copy_from_slice(&2104u16.to_be_bytes());
        report[15..17].copy_from_slice(&6000u16.to_be_bytes());
        report[0x23F..0x24B].copy_from_slice(&hex("2710 0000 0629 0000 16FA 16FA"));
        let readings = Readings::from_report(&report).unwrap();
        assert_eq!(readings.led_channels, [10000, 0, 1577]);
        assert_eq!(readings.relay, 0);
        assert_eq!(readings.power_outputs, [5882; 2]);

        report[0x23F..0x24B].fill(0);
        report[11..13].copy_from_slice(&2009u16.to_be_bytes());
        let short = Readings::from_report(&report[..871]).unwrap();
        assert_eq!(short.led_channels, [0; 3]);
        assert_eq!(short.relay, 0);
        assert_eq!(short.power_outputs, [0; 2]);

        report[11..13].copy_from_slice(&2104u16.to_be_bytes());
        report[0x2E3..0x2E5].copy_from_slice(&3500u16.to_be_bytes());
        for triplet in ["2710 0000 2096", "020A 2710 0000"] {
            report[0x31F..0x325].copy_from_slice(&hex(triplet));
            let zero = Readings::from_report(&report).unwrap();
            assert_eq!(zero.led_channels, [0; 3]);
            assert_eq!(zero.relay, 0);
            assert_eq!(zero.power_outputs, [0; 2]);
        }

        for (len, firmware) in [(871, 2009u16), (903, 2104)] {
            report[11..13].copy_from_slice(&firmware.to_be_bytes());
            report[0x23F..0x24B].copy_from_slice(&hex("2710 2711 FFFF 0000 16FA 7FFF"));
            let mut expected = Readings::from_report(&report[..len]).unwrap();
            assert_eq!(expected.led_channels, [10000, 10001, 65535]);
            assert_eq!(expected.power_outputs, [5882, 32767]);
            for (offset, value) in [(0x23E, 0xA5), (0x24B, 0x5A)] {
                report[offset] = value;
                assert_eq!(Readings::from_report(&report[..len]), Ok(expected));
                report[offset] = 0;
            }
            report[0x245..0x247].copy_from_slice(&[0xFF, 0xFF]);
            expected.relay = 65535;
            assert_eq!(Readings::from_report(&report[..len]), Ok(expected));
            let encoded = expected.to_report(firmware, 6000);
            assert_eq!(encoded[0x23F..0x24B], report[0x23F..0x24B]);
        }

        for len in [870, 872, 902, 904] {
            let mut invalid = report.to_vec();
            invalid.resize(len, 0);
            assert!(Readings::from_report(&invalid).is_err());
        }
        report[0] = 3;
        assert!(Readings::from_report(&report).is_err());
        report[0] = 1;
        report[5..7].copy_from_slice(&1013u16.to_be_bytes());
        assert!(Readings::from_report(&report).is_err());
    }
}
