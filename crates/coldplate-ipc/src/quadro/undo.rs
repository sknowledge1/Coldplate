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

    /// The copies of every profile, the newest first.
    pub fn undo_files(&self, before_write: &Path, part: Part) -> Vec<PathBuf> {
        let mut files: Vec<_> = [None, Some(1), Some(2), Some(3), Some(4)]
            .into_iter()
            .chain([self.profile])
            .map(|profile| {
                let target = Self {
                    profile,
                    ..self.clone()
                };
                target.undo_file(before_write, part)
            })
            .flat_map(|file| [file.with_extension("pending"), file])
            .collect();
        files.sort();
        files.dedup();
        let changed = |file: &PathBuf| std::fs::metadata(file).ok()?.modified().ok();
        files.sort_by_key(|file| std::cmp::Reverse(changed(file)));
        files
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
        if pair.format != FORMAT
            || !pair.device.same_device(self)
            || self.demo
            || self.serial.is_empty()
        {
            return None;
        }
        let before = crate::hex::decode(&pair.before)?;
        (crate::hex::decode(&pair.after)? == live && before.len() == live.len() && before != live)
            .then_some(before)
    }
}
