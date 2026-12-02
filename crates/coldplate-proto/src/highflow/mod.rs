// Parts of this file are derived from aqdctl (https://github.com/detrophy/aqdctl,
// commit 7283d18), Copyright (C) 2026 detrophy, licensed GPL-3.0-or-later.

mod names;
mod setting;
mod settings;
mod status;

pub use names::{NameSlot, Names, ParseNameSlotError};
pub use setting::{Alarm, Kind, ParseSettingError, Setting, SignalOutput};
pub use settings::{
    AlarmRisk, Difference, Problem, Risk, Settings, SettingsError, ValueError,
    alarms_firing_at_once,
};
pub use status::{Alarms, ParseError, Status};

pub const USB_VENDOR_ID: u16 = 0x0c70;
pub const USB_PRODUCT_ID: u16 = 0xf012;

pub const FIRMWARE_REPORTED: u16 = 1017;

pub const STATUS_REPORT_ID: u8 = 0x01;
pub const STATUS_REPORT_LEN: usize = 164;
pub const STATUS_REPORT_MIN_LEN: usize = 0x75;

pub const SETTINGS_REPORT_ID: u8 = 0x03;
pub const SETTINGS_REPORT_LEN: usize = 682;

pub const NAMES_REPORT_ID: u8 = 0x08;
pub const NAMES_REPORT_LEN: usize = 773;

pub const SAVE_REPORT: [u8; 11] = [0x02, 0, 0, 0, 0x02, 0, 0, 0, 0, 0x34, 0xC6];
pub const VOLUME_RESET_REPORT: [u8; 11] = [0x02, 0, 0, 0, 0x64, 0, 0, 0, 0, 0x3C, 0xCE];

macro_rules! index_type {
    ($name:ident, $count:expr) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(u8);

        impl $name {
            pub const COUNT: usize = $count;

            pub fn new(index: usize) -> Option<Self> {
                (index < Self::COUNT).then_some(Self(index as u8))
            }

            pub fn from_number(number: usize) -> Option<Self> {
                number.checked_sub(1).and_then(Self::new)
            }

            pub fn index(self) -> usize {
                usize::from(self.0)
            }

            pub fn number(self) -> usize {
                self.index() + 1
            }

            pub fn all() -> impl Iterator<Item = Self> {
                (0..Self::COUNT).map(|index| Self(index as u8))
            }
        }
    };
}

index_type!(LedController, 8);
index_type!(SoftwareSensor, 8);
index_type!(Page, 16);
index_type!(Chart, 4);
index_type!(CalibrationPoint, 10);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::{crc16_usb, report_checksum_is_valid};

    #[test]
    fn the_recorded_command_frames_carry_their_checksums() {
        assert!(report_checksum_is_valid(&SAVE_REPORT));
        assert!(report_checksum_is_valid(&VOLUME_RESET_REPORT));
        assert_eq!(crc16_usb(&VOLUME_RESET_REPORT[1..9]), 0x3CCE);
    }
}
