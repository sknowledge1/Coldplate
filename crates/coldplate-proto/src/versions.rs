use coldplate_i18n::trf;

pub const UPDATE_MODE: u16 = 1;
pub const FIRST_RUNNING: u16 = 1000;
pub use crate::catalogue::octo::OVERRIDE_FROM as OCTO_OVERRIDE_FROM;
pub use crate::catalogue::octo::USB_FIX as OCTO_USB_FIX;
const ODD_IN_A_ROW: u8 = 3;

pub struct Known {
    pub tested: &'static [u16],
    pub reported: &'static [u16],
}

pub use crate::catalogue::aquaero::FIRMWARE as AQUAERO;
pub use crate::catalogue::aquastream_ultimate::FIRMWARE as AQUASTREAM_ULTIMATE;
pub use crate::catalogue::aquastream_xt::FIRMWARE as AQUASTREAM_XT;
pub use crate::catalogue::d5_next::FIRMWARE as D5_NEXT;
pub use crate::catalogue::farbwerk_360::FIRMWARE as FARBWERK_360;
pub use crate::catalogue::farbwerk_usb::FIRMWARE as FARBWERK_USB;
pub use crate::catalogue::high_flow_next::FIRMWARE as HIGH_FLOW_NEXT;
pub use crate::catalogue::high_flow_usb::FIRMWARE as HIGH_FLOW_USB;
pub use crate::catalogue::octo::FIRMWARE as OCTO;
pub use crate::catalogue::poweradjust_3::FIRMWARE as POWERADJUST_3;
pub use crate::catalogue::quadro::FIRMWARE as QUADRO;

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

    #[test]
    fn three_odd_reports_in_a_row_give_a_verdict_and_a_running_one_resets_the_count() {
        let mut listening = Listening::default();
        let odd = Look::Not(NotRunning::UpdateMode);
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(Look::NotAStatus), None);
        assert_eq!(listening.hear(odd), Some(Err(NotRunning::UpdateMode)));
        assert_eq!(listening.hear(Look::Running(1021)), Some(Ok(1021)));
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(odd), None);
        assert_eq!(listening.hear(Look::Running(1021)), Some(Ok(1021)));
        assert_eq!(listening.hear(odd), None);
    }
}
