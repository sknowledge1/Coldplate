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
    keep_report(found, serial, "-feature-03.bin", settings, Equal::Newest)
}

pub(crate) fn keep_names(found: &Path, serial: &str, names: &[u8]) -> io::Result<Option<PathBuf>> {
    keep_report(found, serial, "-feature-08.bin", names, Equal::Newest)
}

pub(crate) fn keep_octo(
    folder: &Path,
    report: &[u8],
    names: bool,
    automatic: bool,
) -> io::Result<Option<PathBuf>> {
    let kind = if names {
        "-feature-08.bin"
    } else {
        "-feature-03.bin"
    };
    let (destination, equal) = if automatic {
        for dir in [folder, &folder.join("requested")] {
            if let Ok(paths) = reports(dir, kind)
                && has_copy(&paths, report)
            {
                return Ok(None);
            }
        }
        ("automatic", Equal::Any)
    } else {
        ("requested", Equal::Newest)
    };
    if folder.join(destination).is_symlink() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    keep_report(folder, destination, kind, report, equal)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Equal {
    Newest,
    Any,
}

const STAMP: &str = "%Y-%m-%dT%H-%M-%S%.3fZ";
const NAME_TRIES: i64 = 8;

fn stamped(path: &Path, kind: &str) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(kind))
        .is_some_and(|stamp| chrono::NaiveDateTime::parse_from_str(stamp, STAMP).is_ok())
}

fn reports(dir: &Path, kind: &str) -> io::Result<Vec<PathBuf>> {
    Ok(fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|ty| ty.is_file()))
        .map(|entry| entry.path())
        .filter(|path| stamped(path, kind))
        .collect())
}

fn has_copy(paths: &[PathBuf], report: &[u8]) -> bool {
    paths
        .iter()
        .any(|path| fs::read(path).is_ok_and(|kept| kept == report))
}

fn write_copy(
    dir: &Path,
    kind: &str,
    report: &[u8],
    now: chrono::DateTime<chrono::Utc>,
) -> io::Result<PathBuf> {
    for step in 0..NAME_TRIES {
        let time = now + chrono::Duration::milliseconds(step);
        let path = dir.join(format!("{}{kind}", time.format(STAMP)));
        match path.symlink_metadata() {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                write_whole(&path, report)?;
                return Ok(path);
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "every name for a copy at this time is taken in {}",
            dir.display()
        ),
    ))
}

fn keep_report(
    found: &Path,
    serial: &str,
    kind: &str,
    report: &[u8],
    equal: Equal,
) -> io::Result<Option<PathBuf>> {
    let dir = found.join(serial);
    fs::create_dir_all(&dir)?;
    let mut older = reports(&dir, kind)?;
    older.sort();
    let compared = match equal {
        Equal::Newest => older.len().saturating_sub(1),
        Equal::Any => 0,
    };
    if has_copy(&older[compared..], report) {
        return Ok(None);
    }
    let path = write_copy(&dir, kind, report, chrono::Utc::now())?;
    let surplus = older.len().saturating_sub(FOUND_KEPT - 1);
    for old in &older[..surplus] {
        let _ = fs::remove_file(old);
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_set_of_copy_names_is_left_intact() {
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
        let kind = "-feature-03.bin";
        let mut kept = Vec::new();
        for i in 0..8u8 {
            kept.push(write_copy(dir.path(), kind, &[i], now).unwrap());
        }
        let err = write_copy(dir.path(), kind, b"next", now).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        for (i, path) in kept.iter().enumerate() {
            assert_eq!(fs::read(path).unwrap(), [i as u8]);
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 8);
    }
}
