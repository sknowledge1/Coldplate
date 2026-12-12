use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::trf;

const WORK: &str = ".coldplate-stage";
const PENDING: &str = ".coldplate-pending";
const NEWER: &str = "newer-settings";

pub fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn incomplete(folder: &Path, error: io::Error) -> io::Error {
    // i18n: {0} is a folder of settings, {1} is a file error
    io::Error::other(trf(
        "Recovery of the settings in {0} is incomplete. Leave the files in place, fix the file error and restart Coldplate. {1}",
        &[&folder.display(), &error],
    ))
}

pub fn read(folder: &Path) -> io::Result<Option<File>> {
    let file = match File::open(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    file.try_lock_shared().map_err(io::Error::from)?;
    if pending(folder) {
        return Err(incomplete(folder, io::Error::other(PENDING)));
    }
    Ok(Some(file))
}

pub(crate) fn pending(folder: &Path) -> bool {
    !matches!(folder.join(PENDING).symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

pub struct Locked {
    folder: PathBuf,
    directory: File,
}

#[derive(Serialize, Deserialize)]
struct Undo {
    newer: bool,
    files: Vec<Previous>,
}

#[derive(Serialize, Deserialize)]
struct Previous {
    name: Vec<u8>,
    mode: Option<u32>,
}

fn filename(bytes: &[u8]) -> io::Result<&OsStr> {
    let name = OsStr::from_bytes(bytes);
    if Path::new(name).file_name() != Some(name) || name == WORK || name == PENDING || name == NEWER
    {
        return Err(io::Error::other("invalid settings file name"));
    }
    Ok(name)
}

fn regular(path: &Path) -> io::Result<Option<u32>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(Some(meta.permissions().mode() & 0o777)),
        Ok(_) => Err(io::Error::other(format!(
            "{} is not a regular file",
            path.display()
        ))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let mut file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.set_permissions(Permissions::from_mode(mode))?;
    file.sync_all()
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn private(folder: &Path) -> io::Result<()> {
    let meta = folder.symlink_metadata()?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::other(format!(
            "{} is not a private folder",
            folder.display()
        )));
    }
    Ok(())
}

fn clean(work: &Path) -> io::Result<()> {
    if !work.try_exists()? {
        return Ok(());
    }
    private(work)?;
    remove(&work.join("index"))?;
    remove(&work.join("restore"))?;
    for i in 0..3 {
        remove(&work.join(format!("old-{i}")))?;
        remove(&work.join(format!("new-{i}")))?;
    }
    fs::remove_dir(work)
}

impl Locked {
    pub fn open(folder: &Path) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let directory = File::open(folder)?;
        directory.try_lock().map_err(io::Error::from)?;
        let locked = Self {
            folder: folder.to_owned(),
            directory,
        };
        if pending(folder) {
            locked.undo().map_err(|error| incomplete(folder, error))?;
        } else if folder.join(WORK).try_exists()? {
            locked.directory.sync_all()?;
            let _ = clean(&folder.join(WORK));
        }
        Ok(locked)
    }

    fn destination(&self, newer: bool) -> io::Result<PathBuf> {
        if !newer {
            return Ok(self.folder.clone());
        }
        let folder = self.folder.join(NEWER);
        fs::create_dir_all(&folder)?;
        if !folder.symlink_metadata()?.is_dir() {
            return Err(io::Error::other(format!(
                "{} is not a folder",
                folder.display()
            )));
        }
        Ok(folder)
    }

    pub fn publish(&mut self, newer: bool, files: &[(PathBuf, Option<Vec<u8>>)]) -> io::Result<()> {
        if pending(&self.folder) {
            return Err(incomplete(&self.folder, io::Error::other(PENDING)));
        }
        let target = self.destination(newer)?;
        match self.stage(&target, newer, files) {
            Ok(changes) if changes.is_empty() => Ok(()),
            Ok(changes) => self.apply(&target, &changes),
            Err(error) => {
                let _ = clean(&self.folder.join(WORK));
                Err(error)
            }
        }
    }

    fn stage(
        &self,
        target: &Path,
        newer: bool,
        files: &[(PathBuf, Option<Vec<u8>>)],
    ) -> io::Result<Vec<(PathBuf, bool)>> {
        let work = self.folder.join(WORK);
        let mut undo = Undo {
            newer,
            files: Vec::new(),
        };
        let mut replacements = Vec::new();
        for (index, (path, bytes)) in files.iter().enumerate() {
            if index >= 3
                || files[..index]
                    .iter()
                    .any(|(other, _)| other.file_name() == path.file_name())
            {
                return Err(io::Error::other("overlapping settings files"));
            }
            let name = path
                .file_name()
                .ok_or_else(|| io::Error::other("missing settings file name"))?;
            let path = target.join(filename(name.as_bytes())?);
            let mode = regular(&path)?;
            let old = mode.map(|_| fs::read(&path)).transpose()?;
            let wanted_mode = if name == "accounts.json" {
                0o600
            } else {
                mode.unwrap_or(0o600)
            };
            if old == *bytes && mode.is_none_or(|m| m == wanted_mode) {
                continue;
            }
            let i = undo.files.len();
            if i == 0 {
                DirBuilder::new().mode(0o700).create(&work)?;
            }
            if let Some(old) = old {
                write(&work.join(format!("old-{i}")), &old, 0o600)?;
            }
            if let Some(bytes) = bytes {
                write(&work.join(format!("new-{i}")), bytes, wanted_mode)?;
            }
            undo.files.push(Previous {
                name: name.as_bytes().to_vec(),
                mode,
            });
            replacements.push((path, bytes.is_some()));
        }
        if !replacements.is_empty() {
            write(&work.join("index"), &serde_json::to_vec(&undo)?, 0o600)?;
            File::open(&work)?.sync_all()?;
            fs::rename(&work, self.folder.join(PENDING))?;
        }
        Ok(replacements)
    }

    fn apply(&self, target: &Path, replacements: &[(PathBuf, bool)]) -> io::Result<()> {
        let work = self.folder.join(WORK);
        let pending = self.folder.join(PENDING);
        let apply = || -> io::Result<()> {
            self.directory.sync_all()?;
            for (i, (path, put)) in replacements.iter().enumerate() {
                if *put {
                    fs::rename(pending.join(format!("new-{i}")), path)?;
                } else {
                    remove(path)?;
                }
            }
            File::open(target)?.sync_all()?;
            fs::rename(&pending, &work)?;
            if let Err(error) = self.directory.sync_all() {
                if let Err(why) = fs::rename(&work, &pending) {
                    if let Err(retry) = self.directory.sync_all() {
                        eprintln!(
                            "settings saved but durability is uncertain: {error}. Cannot roll back: {why}. Cannot sync: {retry}"
                        );
                    }
                    return Ok(());
                }
                return Err(error);
            }
            let _ = clean(&work);
            Ok(())
        };
        if let Err(error) = apply() {
            self.undo().map_err(|why| incomplete(&self.folder, why))?;
            return Err(error);
        }
        Ok(())
    }

    fn undo(&self) -> io::Result<()> {
        let pending = self.folder.join(PENDING);
        private(&pending)?;
        self.directory.sync_all()?;
        let undo: Undo = serde_json::from_slice(&fs::read(pending.join("index"))?)?;
        if !(1..=3).contains(&undo.files.len()) {
            return Err(io::Error::other("invalid settings recovery list"));
        }
        let target = self.destination(undo.newer)?;
        let restore = pending.join("restore");
        for (i, previous) in undo.files.iter().enumerate().rev() {
            let path = target.join(filename(&previous.name)?);
            if let Some(mode) = previous.mode {
                let old = pending.join(format!("old-{i}"));
                let bytes = fs::read(&old)?;
                if regular(&path)? == Some(mode) && fs::read(&path)? == bytes {
                    continue;
                }
                remove(&restore)?;
                write(&restore, &bytes, mode & 0o777)?;
                fs::rename(&restore, path)?;
            } else {
                remove(&path)?;
            }
        }
        File::open(target)?.sync_all()?;
        let work = self.folder.join(WORK);
        fs::rename(&pending, &work)?;
        self.directory.sync_all()?;
        let _ = clean(&work);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUMP: &[u8] = b"# custom settings\n[pump_outputs.TEST0001]\nfan7 = true\n";
    const BEFORE: &[u8] = b"{ \"version\": 5 }\n";

    fn stage(name: &str) -> (Locked, Vec<(PathBuf, bool)>) {
        let dir = std::env::temp_dir().join(format!("coldplate-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let locked = Locked::open(&dir).unwrap();
        write(&dir.join("automation.json"), BEFORE, 0o600).unwrap();
        write(&dir.join("custom.toml"), PUMP, 0o640).unwrap();
        let changes = locked
            .stage(
                &dir,
                false,
                &[
                    ("automation.json".into(), Some(b"{}".to_vec())),
                    ("custom.toml".into(), Some(Vec::new())),
                    ("accounts.json".into(), Some(b"{}".to_vec())),
                ],
            )
            .unwrap();
        locked.directory.sync_all().unwrap();
        (locked, changes)
    }

    fn old_set(dir: &Path) {
        assert_eq!(fs::read(dir.join("automation.json")).unwrap(), BEFORE);
        assert_eq!(fs::read(dir.join("custom.toml")).unwrap(), PUMP);
        assert_eq!(regular(&dir.join("custom.toml")).unwrap(), Some(0o640));
        assert!(!dir.join("accounts.json").exists());
        assert!(!pending(dir));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_lost_replacement_keeps_the_old_pump_marks_and_automation() {
        for broken in 0..3 {
            let (locked, changes) = stage(&format!("failed-rename-{broken}"));
            let pending = locked.folder.join(PENDING);
            fs::remove_file(pending.join(format!("new-{broken}"))).unwrap();
            assert!(locked.apply(&locked.folder, &changes).is_err());
            old_set(&locked.folder);
        }
    }

    #[test]
    fn recovery_of_the_pump_marks_can_itself_be_interrupted() {
        let (locked, changes) = stage("interrupted");
        let dir = locked.folder.clone();
        let journal = dir.join(PENDING);
        for (i, (path, _)) in changes.iter().enumerate() {
            fs::rename(journal.join(format!("new-{i}")), path).unwrap();
        }
        assert_eq!(regular(&dir.join("accounts.json")).unwrap(), Some(0o600));
        assert!(Locked::open(&dir).is_err());
        assert!(read(&dir).is_err());
        drop(locked);
        assert!(read(&dir).is_err());

        let saved = journal.join("old-0");
        fs::rename(&saved, journal.join("held")).unwrap();
        assert!(Locked::open(&dir).is_err());
        assert!(read(&dir).is_err());
        assert_eq!(fs::read(dir.join("custom.toml")).unwrap(), PUMP);
        fs::rename(journal.join("held"), &saved).unwrap();
        drop(Locked::open(&dir).unwrap());
        old_set(&dir);
    }

    #[test]
    fn moving_the_pump_marks_recovers_the_old_set_first() {
        use crate::{folders::Folders, taking};

        let base = std::env::temp_dir().join(format!("coldplate-pump-move-{}", std::process::id()));
        let old = Folders::under(&base.join("old"));
        let new = Folders::under(&base.join("new"));
        let locked = Locked::open(&old.settings).unwrap();
        write(&old.engine_file(), PUMP, 0o600).unwrap();
        let files = [(old.engine_file(), Some(Vec::new()))];
        locked.stage(&old.settings, false, &files).unwrap();
        let journal = old.settings.join(PENDING);
        fs::rename(journal.join("new-0"), old.engine_file()).unwrap();
        assert!(taking::take(&old, &new, "source").is_err());
        assert!(!new.engine_file().exists());
        drop(locked);
        taking::take(&old, &new, "source").unwrap();
        assert_eq!(fs::read(new.engine_file()).unwrap(), PUMP);
        assert!(!pending(&new.settings));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_restart_after_the_commit_keeps_the_new_pump_marks() {
        let (locked, changes) = stage("committed");
        let dir = locked.folder.clone();
        let journal = dir.join(PENDING);
        for (i, (path, _)) in changes.iter().enumerate() {
            fs::rename(journal.join(format!("new-{i}")), path).unwrap();
        }
        locked.directory.sync_all().unwrap();
        fs::rename(journal, dir.join(WORK)).unwrap();
        locked.directory.sync_all().unwrap();
        drop(locked);
        drop(Locked::open(&dir).unwrap());
        assert!(fs::read(dir.join("custom.toml")).unwrap().is_empty());
        assert_eq!(fs::read(dir.join("automation.json")).unwrap(), b"{}");
        assert_eq!(regular(&dir.join("accounts.json")).unwrap(), Some(0o600));
        assert!(!dir.join(WORK).exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
