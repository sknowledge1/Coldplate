use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edit {
    FanPower { read: u32, percent: u8 },
    Undo { read: u32 },
    Original { read: u32 },
}

impl Edit {
    pub fn read(self) -> u32 {
        match self {
            Self::FanPower { read, .. } | Self::Undo { read } | Self::Original { read } => read,
        }
    }
}
