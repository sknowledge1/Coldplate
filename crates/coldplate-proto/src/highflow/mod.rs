pub use crate::catalogue::high_flow_next::SAVE_KIND;
pub use crate::catalogue::high_flow_next::{
    NAMES_REPORT_ID, NAMES_REPORT_LEN, SAVE_REPORT, SETTINGS_REPORT_ID, SETTINGS_REPORT_LEN,
    STATUS_REPORT_ID, STATUS_REPORT_LEN, STATUS_REPORT_MIN_LEN, USB_PRODUCT_ID,
};
mod names;
mod setting;
mod settings;
mod status;

pub use names::{NameSlot, Names, ParseNameSlotError};
pub use setting::{
    Alarm, Kind, LED_SOURCES, ParseSettingError, Setting, SignalOutput, USB_SPEC_LIMIT, strip_leds,
};
pub use settings::{
    AlarmRisk, Difference, Problem, Risk, Settings, SettingsError, ValueError,
    alarms_firing_at_once,
};
pub use status::{Alarms, ParseError, Status};

pub use crate::devices::USB_VENDOR_ID;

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
