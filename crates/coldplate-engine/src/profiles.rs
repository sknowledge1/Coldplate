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
    pub fn new(profiles: &Path, serial: &str) -> Self {
        Self {
            dir: profiles.join(serial),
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

const FOUND_KEPT: usize = 20;

pub(crate) fn write_whole(path: &Path, report: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    if let Err(error) = fs::write(&temporary, report) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    fs::rename(temporary, path)
}

pub fn keep_baseline(
    baselines: &Path,
    serial: &str,
    firmware: u16,
    settings: &[u8],
    names: &[u8],
) -> io::Result<bool> {
    let dir = baselines.join(serial).join(format!("firmware-{firmware}"));
    let mut kept = false;
    for (file, report) in [("feature-03.bin", settings), ("feature-08.bin", names)] {
        let path = dir.join(file);
        if path.try_exists()? {
            continue;
        }
        fs::create_dir_all(&dir)?;
        write_whole(&path, report)?;
        kept = true;
    }
    Ok(kept)
}

pub fn keep_found(found: &Path, serial: &str, settings: &[u8]) -> io::Result<Option<PathBuf>> {
    keep_report(found, serial, "-feature-03.bin", settings)
}

pub(crate) fn keep_names(found: &Path, serial: &str, names: &[u8]) -> io::Result<Option<PathBuf>> {
    keep_report(found, serial, "-feature-08.bin", names)
}

fn keep_report(
    found: &Path,
    serial: &str,
    kind: &str,
    settings: &[u8],
) -> io::Result<Option<PathBuf>> {
    let dir = found.join(serial);
    fs::create_dir_all(&dir)?;
    let mut older: Vec<PathBuf> = fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(kind))
        })
        .collect();
    older.sort();
    let same = older
        .iter()
        .rposition(|path| fs::read(path).is_ok_and(|report| report == settings));
    let mut time = chrono::Utc::now();
    let mut path;
    loop {
        path = dir.join(format!("{}{kind}", time.format("%Y-%m-%dT%H-%M-%S%.3fZ")));
        if older.last().is_none_or(|newest| path > *newest) && !path.exists() {
            break;
        }
        time += chrono::Duration::milliseconds(1);
    }
    if let Some(same) = same {
        if same + 1 < older.len() {
            fs::rename(&older[same], &path)?;
        }
        return Ok(None);
    }
    write_whole(&path, settings)?;
    let surplus = older.len().saturating_sub(FOUND_KEPT - 1);
    for old in &older[..surplus] {
        let _ = fs::remove_file(old);
    }
    Ok(Some(path))
}
