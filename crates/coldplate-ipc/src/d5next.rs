use coldplate_proto::d5next::{SETTINGS_REPORT_LEN, Settings};
use serde::{Deserialize, Serialize};

use crate::hex;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub firmware: u16,
    pub settings: String,
}

impl Snapshot {
    pub fn new(firmware: u16, settings: &Settings) -> Self {
        Self {
            firmware,
            settings: hex::encode(settings.as_report()),
        }
    }

    pub fn current(&self) -> Option<Settings> {
        if self.settings.len() != 2 * SETTINGS_REPORT_LEN || self.firmware <= 1 {
            return None;
        }
        Settings::from_report(&hex::decode(&self.settings)?).ok()
    }
}
