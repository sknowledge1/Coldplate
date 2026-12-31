use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use coldplate_ipc::d5next::{PROFILE_NAME_LEN, Profile};
use coldplate_ipc::hex;
use coldplate_ipc::i18n::trf;
use coldplate_proto::octo::{Setting, Settings};

pub const PROFILE_COUNT: u8 = 4;

pub fn moves_to(now: &Settings, backup: &Settings) -> Option<u8> {
    let profile = backup.get(Setting::ActiveProfile);
    u8::try_from(profile)
        .ok()
        .filter(|number| (1..=PROFILE_COUNT).contains(number))
        .filter(|_| now.get(Setting::ActiveProfile) != profile)
}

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

    /// All profiles, without the settings of a file the device could not take.
    pub fn list(&self, fits: impl Fn(&[u8]) -> bool) -> Vec<Profile> {
        (1..=PROFILE_COUNT)
            .map(|number| Profile {
                name: self.name(number),
                saved_at: self.saved_at(number),
                settings: self
                    .load(number)
                    .ok()
                    .flatten()
                    .filter(|report| fits(report))
                    .map(|report| hex::encode(&report)),
            })
            .collect()
    }

    pub fn keep(&self, profile: u8, report: &[u8]) -> Result<(), String> {
        self.save(profile, report).map_err(|error| cannot(&error))
    }

    /// Gives each profile without a file its first settings.
    pub fn fill(&self, first: impl Fn(u8) -> Option<Vec<u8>>) -> Result<(), String> {
        for number in 1..=PROFILE_COUNT {
            if self.load(number).map_err(|error| cannot(&error))?.is_none()
                && let Some(report) = first(number)
            {
                self.keep(number, &report)?;
            }
        }
        Ok(())
    }

    pub fn call(&self, profile: u8, name: &str) -> Result<(), String> {
        if name.chars().count() > PROFILE_NAME_LEN {
            // i18n: {0} is a number of characters
            return Err(trf(
                "Choose a profile name of at most {0} characters.",
                &[&PROFILE_NAME_LEN],
            ));
        }
        self.rename(profile, name).map_err(|error| cannot(&error))
    }

    pub fn remove(&self) -> io::Result<()> {
        for profile in 1..=PROFILE_COUNT {
            for path in [self.path(profile), self.name_path(profile)] {
                match fs::remove_file(path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            }
        }
        Ok(())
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

fn cannot(error: &io::Error) -> String {
    trf("Cannot save the profile: {0}", &[error])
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

pub(crate) fn recall<T>(
    last: &Path,
    extensions: &[&str],
    fits: impl Fn(&[u8]) -> Option<T>,
) -> Option<T> {
    extensions
        .iter()
        .find_map(|extension| fits(&fs::read(last.with_extension(extension)).ok()?))
}

pub(crate) fn stage<T>(
    last: &Path,
    copy: &[u8],
    fits: impl FnOnce(&[u8]) -> Option<T>,
) -> io::Result<()> {
    let pending = last.with_extension("pending");
    if pending.try_exists()? && fits(&fs::read(&pending)?).is_some() {
        fs::rename(&pending, last)?;
    }
    write_whole(&pending, copy)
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
    keep_report(
        &found.join(serial),
        "-feature-03.bin",
        settings,
        Equal::Newest,
    )
}

pub(crate) fn keep_names(found: &Path, serial: &str, names: &[u8]) -> io::Result<Option<PathBuf>> {
    keep_report(&found.join(serial), "-feature-08.bin", names, Equal::Newest)
}

pub(crate) fn keep_octo(
    folder: &Path,
    report: &[u8],
    names: bool,
    automatic: bool,
) -> io::Result<Option<PathBuf>> {
    let feature = if names { "-feature-08" } else { "-feature-03" };
    let requested = format!("{feature}-requested.bin");
    if automatic {
        keep_report(
            folder,
            &format!("{feature}-automatic.bin"),
            report,
            Equal::Any {
                earlier: format!("{feature}.bin"),
                requested,
            },
        )
    } else {
        keep_report(folder, &requested, report, Equal::Newest)
    }
}

enum Equal {
    Newest,
    Any { earlier: String, requested: String },
}

const STAMP: &str = "%Y-%m-%dT%H-%M-%S%.3fZ";
const NAME_TRIES: i64 = 8;

fn stamped(path: &Path, kind: &str) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(kind))
        .is_some_and(|stamp| chrono::NaiveDateTime::parse_from_str(stamp, STAMP).is_ok())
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

fn keep_report(dir: &Path, kind: &str, report: &[u8], equal: Equal) -> io::Result<Option<PathBuf>> {
    fs::create_dir_all(dir)?;
    let matches = |path: &Path| fs::read(path).is_ok_and(|kept| kept == report);
    let mut older = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        if !entry.file_type().is_ok_and(|ty| ty.is_file()) {
            continue;
        }
        let path = entry.path();
        let own = stamped(&path, kind);
        if let Equal::Any { earlier, requested } = &equal
            && (own || stamped(&path, earlier) || stamped(&path, requested))
            && matches(&path)
        {
            return Ok(None);
        }
        if own {
            older.push(path);
        }
    }
    older.sort();
    if matches!(equal, Equal::Newest) && older.last().is_some_and(|path| matches(path)) {
        return Ok(None);
    }
    let path = write_copy(dir, kind, report, chrono::Utc::now())?;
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
        let kind = "-feature-03-requested.bin";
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
