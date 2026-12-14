use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Target;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Settings,
    Names,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    format: String,
    device: Target,
    before: String,
    after: String,
}

const FORMAT: &str = "coldplate-quadro-undo-1";

impl Target {
    pub fn undo_file(&self, before_write: &Path, part: Part) -> PathBuf {
        let profile = self
            .profile
            .map_or_else(|| "unknown".to_owned(), |p| p.to_string());
        let part = match part {
            Part::Settings => "settings",
            Part::Names => "names",
        };
        before_write
            .join(self.folder())
            .join(format!("undo-{}-{profile}-{part}.json", self.firmware))
    }

    pub fn undo_pair(&self, before: &[u8], after: &[u8]) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(&Pair {
            format: FORMAT.into(),
            device: self.clone(),
            before: crate::hex::encode(before),
            after: crate::hex::encode(after),
        })
        .map_err(|e| e.to_string())
    }

    pub fn undone(&self, pair: &[u8], live: &[u8]) -> Option<Vec<u8>> {
        let pair: Pair = serde_json::from_slice(pair).ok()?;
        if pair.format != FORMAT || pair.device != *self || self.demo || self.serial.is_empty() {
            return None;
        }
        let before = crate::hex::decode(&pair.before)?;
        (crate::hex::decode(&pair.after)? == live && before.len() == live.len() && before != live)
            .then_some(before)
    }
}
