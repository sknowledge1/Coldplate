use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const PROFILE_COUNT: u8 = 4;

#[derive(Debug, Clone)]
pub struct ProfileStore {
    dir: PathBuf,
}

impl ProfileStore {
    pub fn new(data_dir: &Path, serial: &str) -> Self {
        Self {
            dir: data_dir.join("profiles").join(serial),
        }
    }

    fn path(&self, profile: u8) -> PathBuf {
        self.dir.join(format!("profile{profile}.bin"))
    }

    pub fn load(&self, profile: u8) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path(profile)) {
            Ok(report) => Ok(Some(report)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, profile: u8, report: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let temporary = self.dir.join(format!("profile{profile}.tmp"));
        fs::write(&temporary, report)?;
        fs::rename(temporary, self.path(profile))
    }

    pub fn saved_at(&self, profile: u8) -> Option<u64> {
        let modified = fs::metadata(self.path(profile)).ok()?.modified().ok()?;
        Some(modified.duration_since(UNIX_EPOCH).ok()?.as_secs())
    }

    fn name_path(&self, profile: u8) -> PathBuf {
        self.dir.join(format!("profile{profile}.name"))
    }

    pub fn name(&self, profile: u8) -> String {
        fs::read_to_string(self.name_path(profile))
            .map(|name| name.trim().to_string())
            .unwrap_or_default()
    }

    pub fn rename(&self, profile: u8, name: &str) -> io::Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return match fs::remove_file(self.name_path(profile)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        fs::create_dir_all(&self.dir)?;
        let temporary = self.dir.join(format!("profile{profile}.name.tmp"));
        fs::write(&temporary, name)?;
        fs::rename(temporary, self.name_path(profile))
    }
}
