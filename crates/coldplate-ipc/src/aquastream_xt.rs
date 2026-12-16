use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use coldplate_proto::aquastream_xt::{Settings, fan_power_byte, original_target, undo_target};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;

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

    pub fn after(self, current: &Settings, dir: &Path) -> Result<Settings, String> {
        match self {
            Self::FanPower { percent, .. } => fan_power_byte(percent)
                .and_then(|byte| current.with_fan_power(byte))
                .map_err(|error| error.to_string()),
            Self::Undo { .. } => recall(dir, current).ok_or_else(|| {
                tr(
                    "Coldplate has no earlier fan power to restore. The pump changed after the last change, or none was saved.",
                )
            }),
            Self::Original { .. } => original(dir, current).ok_or_else(|| {
                tr(
                    "Coldplate has no original fan power to restore. Other settings changed since Coldplate first wrote, or nothing was kept.",
                )
            }),
        }
    }
}

pub fn folder(before_write: &Path, serial: &str) -> PathBuf {
    before_write.join(format!("aquastreamxt-{serial}"))
}

pub fn recall(dir: &Path, current: &Settings) -> Option<Settings> {
    ["fan.pending", "fan.bin"]
        .into_iter()
        .find_map(|name| undo_target(&fs::read(dir.join(name)).ok()?, current))
}

pub fn original(dir: &Path, current: &Settings) -> Option<Settings> {
    original_target(&fs::read(dir.join("original.bin")).ok()?, current)
}

pub fn offers(dir: &Path, current: &Settings) -> (Option<u8>, Option<u8>) {
    let undo = recall(dir, current);
    let original = original(dir, current).filter(|original| Some(original) != undo.as_ref());
    (
        undo.map(|before| before.fan_power_byte()),
        original.map(|original| original.fan_power_byte()),
    )
}

fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    if let Err(error) = fs::write(&temporary, bytes) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    fs::rename(temporary, path)
}

pub fn keep(dir: &Path, before: &Settings, after: &Settings) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let original = dir.join("original.bin");
    if !original.try_exists()? {
        write_whole(&original, before.report())?;
    }
    let pending = dir.join("fan.pending");
    match fs::read(&pending) {
        Ok(pair) if undo_target(&pair, before).is_some() => confirm(dir)?,
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    write_whole(&pending, &[before.report(), after.report()].concat())
}

pub fn confirm(dir: &Path) -> io::Result<()> {
    fs::rename(dir.join("fan.pending"), dir.join("fan.bin"))
}
