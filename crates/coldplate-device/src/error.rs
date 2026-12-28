use std::fmt;
use std::io;

use coldplate_i18n::{trf, trn};
use coldplate_proto::report::ReportError;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Unsent(io::Error),
    NoStatus(&'static str),
    Unreadable(ReportError),
    NotStored(NotStored),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    Settings,
    Names,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotStored {
    report: Written,
    differing_bytes: usize,
}

pub(crate) fn check_stored(report: Written, sent: &[u8], stored: &[u8]) -> Result<(), NotStored> {
    match sent.iter().zip(stored).filter(|(a, b)| a != b).count() {
        0 => Ok(()),
        differing_bytes => Err(NotStored {
            report,
            differing_bytes,
        }),
    }
}

impl fmt::Display for NotStored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self.report {
            Written::Settings => trn(
                "the device did not take the settings as sent: {n} byte reads back differently",
                "the device did not take the settings as sent: {n} bytes read back differently",
                self.differing_bytes,
                &[],
            ),
            Written::Names => trn(
                "the device did not take the names as sent: {n} byte reads back differently",
                "the device did not take the names as sent: {n} bytes read back differently",
                self.differing_bytes,
                &[],
            ),
        })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) | Self::Unsent(error) => error.fmt(f),
            Self::NoStatus(model) => {
                // i18n: error reason; {0} is a model such as QUADRO
                f.write_str(&trf("the {0} sent no status report in time", &[model]))
            }
            Self::Unreadable(error) => error.fmt(f),
            Self::NotStored(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<ReportError> for Error {
    fn from(error: ReportError) -> Self {
        Self::Unreadable(error)
    }
}

impl From<NotStored> for Error {
    fn from(error: NotStored) -> Self {
        Self::NotStored(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_that_reads_back_differently_is_an_error_naming_how_much() {
        let check = |stored| check_stored(Written::Settings, &[1, 2, 3, 4], stored);
        assert_eq!(check(&[1, 2, 3, 4]), Ok(()));
        assert_eq!(
            check(&[1, 9, 3, 8]).unwrap_err().to_string(),
            "the device did not take the settings as sent: 2 bytes read back differently"
        );
    }
}
