use coldplate_i18n::trf;

pub const UPDATE_MODE: u16 = 1;
pub const FIRST_RUNNING: u16 = 1000;
pub const OCTO_OVERRIDE_FROM: u16 = 1017;
pub const OCTO_USB_FIX: u16 = 1019;
const ODD_IN_A_ROW: u8 = 3;

pub struct Known {
    pub tested: &'static [u16],
    pub reported: &'static [u16],
}

pub const OCTO: Known = Known {
    tested: &[1021],
    reported: &[1020],
};
pub const QUADRO: Known = Known {
    tested: &[],
    reported: &[1028, 1033, 1034],
};
pub const D5_NEXT: Known = Known {
    tested: &[],
    reported: &[1019],
};
pub const HIGH_FLOW_NEXT: Known = Known {
    tested: &[],
    reported: &[1017],
};
pub const FARBWERK_360: Known = Known {
    tested: &[],
    reported: &[1025],
};
pub const AQUAERO: Known = Known {
    tested: &[2009],
    reported: &[2104],
};

impl Known {
    pub fn knows(&self, firmware: u16) -> bool {
        self.tested.contains(&firmware) || self.reported.contains(&firmware)
    }

    pub fn tested_text(&self) -> String {
        listed(self.tested)
    }

    pub fn note(&self, firmware: u16) -> Option<String> {
        if self.knows(firmware) {
            return None;
        }
        Some(if self.tested.is_empty() {
            // i18n: printed by coldplatectl after a device's firmware version; {0} lists version numbers such as "1028, 1033, 1034"
            trf(
                "(other projects' work was done on firmware {0})",
                &[&listed(self.reported)],
            )
        } else {
            // i18n: printed by coldplatectl after a device's firmware version; {0} and {1} list version numbers such as "1020, 1021"
            trf(
                "(Coldplate was tested on firmware {0}; other projects' work was done on {1})",
                &[&listed(self.tested), &listed(self.reported)],
            )
        })
    }
}

fn listed(numbers: &[u16]) -> String {
    numbers
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotRunning {
    UpdateMode,
    NotAVersion(u16),
    Short { len: usize, firmware: Option<u16> },
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Running(u16),
    Not(NotRunning),
    NotAStatus,
}

pub fn look(report: &[u8], report_id: u8, firmware_offset: usize, known_len: usize) -> Look {
    if report.first() != Some(&report_id) {
        return Look::NotAStatus;
    }
    let firmware = report
        .get(firmware_offset..firmware_offset + 2)
        .map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]));
    match firmware {
        Some(UPDATE_MODE) => Look::Not(NotRunning::UpdateMode),
        _ if report.len() < known_len => Look::Not(NotRunning::Short {
            len: report.len(),
            firmware,
        }),
        Some(firmware) => of_firmware(firmware),
        None => Look::Not(NotRunning::Short {
            len: report.len(),
            firmware,
        }),
    }
}

pub fn of_firmware(firmware: u16) -> Look {
    match firmware {
        UPDATE_MODE => Look::Not(NotRunning::UpdateMode),
        firmware if firmware >= FIRST_RUNNING => Look::Running(firmware),
        firmware => Look::Not(NotRunning::NotAVersion(firmware)),
    }
}

#[derive(Debug, Clone, Default)]
pub struct Listening {
    odd: u8,
}

impl Listening {
    pub fn pending(&self) -> bool {
        self.odd > 0
    }

    pub fn hear(&mut self, look: Look) -> Option<Result<u16, NotRunning>> {
        match look {
            Look::Running(firmware) => {
                self.odd = 0;
                Some(Ok(firmware))
            }
            Look::Not(not) => {
                self.odd = self.odd.saturating_add(1);
                (self.odd >= ODD_IN_A_ROW).then_some(Err(not))
            }
            Look::NotAStatus => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::octo::{STATUS_REPORT_ID, STATUS_REPORT_LEN};

    const FIRMWARE: usize = 0x0D;

    fn recorded() -> Vec<u8> {
        let text = include_str!("../testdata/status-firmware-1021.hex");
        let digits: String = text.lines().filter(|line| !line.starts_with('#')).collect();
        (0..digits.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&digits[at..at + 2], 16).unwrap())
            .collect()
    }

    fn with_firmware(firmware: u16) -> Vec<u8> {
        let mut report = recorded();
        report[FIRMWARE..FIRMWARE + 2].copy_from_slice(&firmware.to_be_bytes());
        report
    }

    fn octo(report: &[u8]) -> Look {
        look(report, STATUS_REPORT_ID, FIRMWARE, STATUS_REPORT_LEN)
    }

    #[test]
    fn a_recorded_status_report_shows_a_running_firmware() {
        assert_eq!(octo(&recorded()), Look::Running(1021));
    }

    #[test]
    fn firmware_1_another_number_and_a_short_report_are_not_running() {
        assert_eq!(octo(&with_firmware(1)), Look::Not(NotRunning::UpdateMode));
        assert_eq!(
            octo(&with_firmware(0)),
            Look::Not(NotRunning::NotAVersion(0))
        );
        assert_eq!(
            octo(&recorded()[..300]),
            Look::Not(NotRunning::Short {
                len: 300,
                firmware: Some(1021)
            })
        );
        assert_eq!(
            octo(&with_firmware(1)[..300]),
            Look::Not(NotRunning::UpdateMode)
        );
        assert_eq!(
            octo(&recorded()[..10]),
            Look::Not(NotRunning::Short {
                len: 10,
                firmware: None
            })
        );
        let mut other = recorded();
        other[0] = 0x02;
        assert_eq!(octo(&other), Look::NotAStatus);
    }

    #[test]
    fn three_odd_reports_in_a_row_give_a_verdict_and_a_running_one_resets_the_count() {
        let mut listening = Listening::default();
        let odd = octo(&with_firmware(1));
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(Look::NotAStatus), None);
        assert_eq!(listening.hear(odd), Some(Err(NotRunning::UpdateMode)));
        assert_eq!(listening.hear(octo(&recorded())), Some(Ok(1021)));
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(octo(&recorded())), Some(Ok(1021)));
        assert_eq!(listening.hear(odd), None);
    }
}
