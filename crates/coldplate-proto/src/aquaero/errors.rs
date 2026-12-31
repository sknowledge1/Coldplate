use std::fmt;

use coldplate_i18n::{tr, trf, trn};

use super::{Model, Setting};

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
    SoftwareValues {
        model: Model,
    },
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
    SettingTwice {
        setting: Setting,
    },
    SettingModel {
        setting: Setting,
        model: Model,
    },
    SettingValue {
        setting: Setting,
    },
    SettingOrder {
        low: Setting,
        high: Setting,
    },
    ControllerWithoutSource,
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
            Self::SoftwareValues { model } => {
                let limits = model.software_limits();
                let degrees = |hundredths: i16| hundredths / 100;
                // i18n: {0} and {1} are times in seconds, {2} and {3} temperatures, such as 1, 600, -40 and 120
                trf(
                    "Coldplate changes only a timeout between {0} and {1} s and a fallback between {2} °C and {3} °C.",
                    &[
                        &limits.timeout.0,
                        &limits.timeout.1,
                        &degrees(limits.fallback.0),
                        &degrees(limits.fallback.1),
                    ],
                )
            }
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
            Self::SettingTwice { setting } => {
                // i18n: error reason; {0} is the name of a setting such as "fan1.maximum-power"
                trf("the change names {0} more than once", &[&setting])
            }
            // i18n: error reason; {0} is a model name such as "aquaero 5", {1} the name of a setting such as "fan1.fuse"
            Self::SettingModel { setting, model } => trf(
                "Coldplate does not change {1} on an {0}",
                &[&model.name(), &setting],
            ),
            // i18n: error reason; {0} is the name of a setting such as "fan1.maximum-power"
            Self::SettingValue { setting } => trf("{0} does not take this value", &[&setting]),
            // i18n: error reason; {0} and {1} are names of settings such as "fan1.minimum-power"
            Self::SettingOrder { low, high } => trf("{0} must stay below {1}", &[&low, &high]),
            Self::ControllerWithoutSource => {
                tr("Choose a temperature source for this controller first.")
            }
        };
        f.write_str(&text)
    }
}

impl std::error::Error for SettingsError {}
