use std::fmt;

use coldplate_i18n::{tr, tr_later, trf, trn};

use crate::checksum::report_checksum_is_valid;

const STRUCTURE_VERSION_OFFSET: usize = 0x01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportError {
    WrongLength {
        expected: &'static [usize],
        found: usize,
    },
    TooShort {
        minimum: usize,
        found: usize,
    },
    WrongReportId {
        expected: u8,
        found: u8,
    },
    WrongChecksum {
        id: u8,
    },
    UnknownStructure {
        expected: u16,
        found: u16,
    },
    WrongSerial(&'static str),
}

impl fmt::Display for ReportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&match self {
            Self::WrongLength { expected, found } => {
                let known: Vec<_> = expected.iter().map(usize::to_string).collect();
                let text = if known.len() == 1 {
                    tr_later("expected a report of {0} bytes, found {1}")
                } else {
                    // i18n: {0} is several numbers of bytes, such as "51, 52, 66"
                    tr_later(
                        "expected a report of {0} bytes, found {1}. Coldplate shows only the lengths it knows.",
                    )
                };
                trf(text, &[&known.join(", "), found])
            }
            Self::TooShort { minimum, found } => trn(
                "expected a report of at least {n} byte, found {0}",
                "expected a report of at least {n} bytes, found {0}",
                *minimum,
                &[found],
            ),
            Self::WrongReportId { expected, found } => trf(
                "expected report ID {0}, found {1}",
                &[&format!("{expected:#04x}"), &format!("{found:#04x}")],
            ),
            Self::WrongChecksum { id } => {
                // i18n: {0} is a report ID such as 0x03
                trf("report {0} has a wrong checksum", &[&format!("{id:#04x}")])
            }
            // i18n: {0} and {1} are numbers
            Self::UnknownStructure { expected, found } => trf(
                "the report uses structure version {0}, but only version {1} is understood",
                &[found, expected],
            ),
            Self::WrongSerial(text) => tr(text),
        })
    }
}

impl std::error::Error for ReportError {}

pub(crate) fn check(report: &[u8], id: u8, lengths: &'static [usize]) -> Result<(), ReportError> {
    if !lengths.contains(&report.len()) {
        return Err(ReportError::WrongLength {
            expected: lengths,
            found: report.len(),
        });
    }
    check_id(report, id)
}

pub(crate) fn check_at_least(report: &[u8], id: u8, minimum: usize) -> Result<(), ReportError> {
    if report.len() < minimum {
        return Err(ReportError::TooShort {
            minimum,
            found: report.len(),
        });
    }
    check_id(report, id)
}

fn check_id(report: &[u8], id: u8) -> Result<(), ReportError> {
    if report[0] != id {
        return Err(ReportError::WrongReportId {
            expected: id,
            found: report[0],
        });
    }
    Ok(())
}

pub(crate) fn check_structure(report: &[u8], expected: u16) -> Result<(), ReportError> {
    let found = u16::from_be_bytes([
        report[STRUCTURE_VERSION_OFFSET],
        report[STRUCTURE_VERSION_OFFSET + 1],
    ]);
    if found != expected {
        return Err(ReportError::UnknownStructure { expected, found });
    }
    Ok(())
}

pub(crate) fn check_sealed(
    report: &[u8],
    id: u8,
    length: &'static [usize],
    structure: Option<u16>,
) -> Result<(), ReportError> {
    check(report, id, length)?;
    if !report_checksum_is_valid(report) {
        return Err(ReportError::WrongChecksum { id });
    }
    structure.map_or(Ok(()), |expected| check_structure(report, expected))
}
