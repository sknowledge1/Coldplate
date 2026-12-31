use super::{
    COMMAND_REPORT_ID, COMMAND_REPORT_LEN, FIRMWARE_OFFSET, HARDWARE_AQUAERO_5, HARDWARE_AQUAERO_6,
    HARDWARE_OFFSET, OUTPUT_COUNT, STRUCTURE_OFFSET, STRUCTURE_VERSION, SettingsError,
};
use crate::catalogue::aquaero::{
    SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN, STATUS_REPORT_ID,
    STATUS_REPORT_MIN_LEN as STATUS_MIN_LEN,
};
use crate::hid_descriptor::{self, ReportKind};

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

#[cfg(test)]
mod tests {
    use super::super::SettingsError;
    use super::super::tests::descriptor;
    use super::*;
    use crate::catalogue::aquaero::STATUS_REPORT_ID;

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
}
