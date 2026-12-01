// Parts of this file are derived from aquacontrol (https://github.com/raffaele-90/aquacontrol,
// commit 2299824), Copyright Raffaele Schiavone, licensed GPL-3.0.

use std::fmt;

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf001;

pub const SETTINGS_REPORT_ID: u8 = 0x0B;
pub const SETTINGS_REPORT_LEN: usize = 1025;

pub const OUTPUT_COUNT: usize = 4;

const OUTPUT_MODE_OFFSETS: [usize; OUTPUT_COUNT] = [539, 559, 579, 599];
const MODE_DC: u8 = 0x00;
const MODE_PWM: u8 = 0x02;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputMode {
    Dc,
    Pwm,
}

impl OutputMode {
    fn byte(self) -> u8 {
        match self {
            Self::Dc => MODE_DC,
            Self::Pwm => MODE_PWM,
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            MODE_DC => Some(Self::Dc),
            MODE_PWM => Some(Self::Pwm),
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
pub enum SettingsError {
    WrongLength { expected: usize, found: usize },
    WrongReportId { expected: u8, found: u8 },
    NoSuchOutput { index: usize },
    UnknownMode { index: usize, found: u8 },
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongLength { expected, found } => write!(
                f,
                "the aquaero sent a report 0x0b of {found} bytes, but aquacontrol's \
                 layout is for {expected} bytes"
            ),
            Self::WrongReportId { expected, found } => {
                write!(f, "expected report ID {expected:#04x}, found {found:#04x}")
            }
            Self::NoSuchOutput { index } => {
                write!(
                    f,
                    "there is no output{}: the aquaero has output1 to output{OUTPUT_COUNT}",
                    index + 1
                )
            }
            Self::UnknownMode { index, found } => write!(
                f,
                "output{} holds {found:#04x} where aquacontrol's layout has {MODE_DC:#04x} \
                 (DC) or {MODE_PWM:#04x} (PWM)",
                index + 1
            ),
        }
    }
}

impl std::error::Error for SettingsError {}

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

    pub fn mode_byte(&self, index: usize) -> Option<u8> {
        OUTPUT_MODE_OFFSETS
            .get(index)
            .map(|&offset| self.report[offset])
    }

    pub fn mode(&self, index: usize) -> Result<OutputMode, SettingsError> {
        let found = self
            .mode_byte(index)
            .ok_or(SettingsError::NoSuchOutput { index })?;
        OutputMode::from_byte(found).ok_or(SettingsError::UnknownMode { index, found })
    }

    pub fn with_modes(&self, changes: &[(usize, OutputMode)]) -> Result<Self, SettingsError> {
        for index in 0..OUTPUT_COUNT {
            self.mode(index)?;
        }
        let mut after = self.clone();
        for &(index, mode) in changes {
            let offset = *OUTPUT_MODE_OFFSETS
                .get(index)
                .ok_or(SettingsError::NoSuchOutput { index })?;
            after.report[offset] = mode.byte();
        }
        Ok(after)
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
        for offset in OUTPUT_MODE_OFFSETS {
            report[offset] = MODE_PWM;
        }
        report
    }

    #[test]
    fn a_mode_change_writes_only_that_outputs_byte() {
        let before = Settings::from_report(&report()).unwrap();

        let after = before
            .with_modes(&[(1, OutputMode::Dc), (3, OutputMode::Pwm)])
            .unwrap();

        let changed: Vec<(usize, u8)> = before
            .as_report()
            .iter()
            .zip(after.as_report())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(offset, (_, &b))| (offset, b))
            .collect();
        assert_eq!(changed, [(559, 0x00)]);
        assert_eq!(after.as_report().len(), SETTINGS_REPORT_LEN);
    }

    #[test]
    fn a_report_unlike_aquacontrols_is_refused() {
        let mut longer = report();
        longer.resize(2707, 0);
        assert_eq!(
            Settings::from_report(&longer),
            Err(SettingsError::WrongLength {
                expected: 1025,
                found: 2707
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
            settings.with_modes(&[(0, OutputMode::Dc)]),
            Err(SettingsError::UnknownMode {
                index: 2,
                found: 0x05
            })
        );
        assert_eq!(
            settings.with_modes(&[(4, OutputMode::Pwm)]),
            Err(SettingsError::UnknownMode {
                index: 2,
                found: 0x05
            })
        );
        let known = Settings::from_report(&report()).unwrap();
        assert_eq!(
            known.with_modes(&[(4, OutputMode::Pwm)]),
            Err(SettingsError::NoSuchOutput { index: 4 })
        );
    }
}
