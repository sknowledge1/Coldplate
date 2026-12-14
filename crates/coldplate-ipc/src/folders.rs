use std::env;
use std::fs::{self, File, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const NAMED: &str = "COLDPLATE_FOLDER";
const SHARED: &str = "Coldplate";
const TAKING: &str = "taking";
const COPIED: &str = "copied";
const NOTE: &str = "folder.toml";

pub(crate) const BACKUP_LIMIT: u64 = 8192;

pub(crate) fn read_backup(path: &Path, invalid: impl Fn() -> String) -> Result<Vec<u8>, String> {
    if !path.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err(invalid());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let info = file.metadata().map_err(|e| e.to_string())?;
    if !info.is_file() || info.len() > BACKUP_LIMIT {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(BACKUP_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > BACKUP_LIMIT {
        return Err(invalid());
    }
    Ok(bytes)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Named,
    Shared,
    Own,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    pub path: PathBuf,
    #[serde(default)]
    pub since: u64,
}

impl Note {
    pub fn file(own: &Folders) -> PathBuf {
        own.settings.join(NOTE)
    }

    pub fn read(own: &Folders) -> Option<Self> {
        let text = fs::read_to_string(Self::file(own)).ok()?;
        toml::from_str(&text).ok()
    }

    pub fn write(own: &Folders, shared: &Folders) -> io::Result<()> {
        if Self::read(own).is_some_and(|note| note.path == shared.root) {
            return Ok(());
        }
        let note = Self {
            path: shared.root.clone(),
            since: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
        };
        fs::create_dir_all(&own.settings)?;
        let file = Self::file(own);
        let partial = file.with_extension(format!("toml.{}", std::process::id()));
        fs::write(&partial, toml::to_string(&note).map_err(io::Error::other)?)?;
        fs::rename(&partial, &file)
    }
}

pub(crate) fn write_synced(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut partial = file.as_os_str().to_owned();
    partial.push(format!(".{}", std::process::id()));
    let partial = PathBuf::from(partial);
    let written = File::create(&partial)
        .and_then(|mut out| {
            io::Write::write_all(&mut out, bytes)?;
            out.sync_all()
        })
        .and_then(|()| fs::rename(&partial, file));
    if written.is_err() {
        let _ = fs::remove_file(&partial);
    }
    written?;
    sync_folder(file);
    Ok(())
}

pub(crate) fn sync_folder(file: &Path) {
    if let Some(folder) = file.parent() {
        sync_dir(folder);
    }
}

pub(crate) fn sync_dir(folder: &Path) {
    let _ = File::open(folder).and_then(|folder| folder.sync_all());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub root: PathBuf,
    pub settings: PathBuf,
    pub profiles: PathBuf,
    pub baselines: PathBuf,
    pub found: PathBuf,
    pub before_write: PathBuf,
    pub logs: PathBuf,
    pub events: PathBuf,
    pub exports: PathBuf,
    pub screenshots: PathBuf,
    pub state: PathBuf,
    pub window: PathBuf,
    pub lock: PathBuf,
}

pub struct Held {
    _file: File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Machine {
    This,
    Unmarked,
    Other,
}

const MACHINE_ID: &str = "/etc/machine-id";

pub fn own_mark() -> Option<String> {
    let id = fs::read_to_string(MACHINE_ID).ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| format!("{:08x}", crate::short_hash(id)))
}

fn compared(file: &Path, own: Option<&str>) -> Machine {
    let Some(own) = own else {
        return Machine::This;
    };
    match fs::read_to_string(file) {
        Ok(mark) if mark.trim() == own => Machine::This,
        Ok(mark) if !mark.trim().is_empty() => Machine::Other,
        Ok(_) => Machine::Unmarked,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Machine::Unmarked,
        Err(_) => Machine::This,
    }
}

impl Folders {
    pub fn apart(settings: &Path, data: &Path, state: &Path) -> Self {
        Self {
            root: data.to_path_buf(),
            settings: settings.to_path_buf(),
            profiles: data.join("profiles"),
            baselines: data.join("baselines"),
            found: data.join("found"),
            before_write: data.join("before-write"),
            logs: data.join("log"),
            events: data.to_path_buf(),
            exports: data.join("exports"),
            screenshots: data.join("screenshots"),
            state: data.join("state.json"),
            window: state.join("window.json"),
            lock: data.join("service.lock"),
        }
    }

    pub fn under(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            settings: root.join("settings"),
            profiles: root.join("profiles"),
            baselines: root.join("baselines"),
            found: root.join("found"),
            before_write: root.join("before-write"),
            logs: root.join("logs"),
            events: root.join("events"),
            exports: root.join("exports"),
            screenshots: root.join("screenshots"),
            state: root.join("state").join("state.json"),
            window: root.join("state").join("window.json"),
            lock: root.join("state").join("service.lock"),
        }
    }

    pub fn own() -> Option<Self> {
        Some(Self::apart(
            &base("XDG_CONFIG_HOME", ".config")?.join("coldplate"),
            &base("XDG_DATA_HOME", ".local/share")?.join("coldplate"),
            &base("XDG_STATE_HOME", ".local/state")?.join("coldplate"),
        ))
    }

    pub fn shared_root() -> Option<PathBuf> {
        Some(documents()?.join(SHARED))
    }

    pub fn shared() -> Option<Self> {
        let shared = Self::under(&Self::shared_root()?);
        (crate::sandbox::folder_open(&shared.root)
            || Self::own().is_some_and(|own| Note::read(&own).is_some()))
        .then_some(shared)
    }

    pub fn place() -> Place {
        if named().is_some() {
            Place::Named
        } else if Self::shared()
            .is_none_or(|shared| crate::taking::own_first(Self::own().as_ref(), &shared))
        {
            Place::Own
        } else {
            Place::Shared
        }
    }

    pub fn current() -> Option<Self> {
        match Self::place() {
            Place::Named => Some(Self::under(&named()?)),
            Place::Shared => Self::shared(),
            Place::Own => Self::own(),
        }
    }

    pub fn taking_file(&self) -> PathBuf {
        self.root.join(TAKING)
    }

    pub fn copied_file(&self) -> PathBuf {
        self.settings.join(COPIED)
    }

    pub fn missing(&self, own: &Self) -> bool {
        Note::read(own).is_some()
            && !(self.settings.is_dir() && crate::sandbox::folder_open(&self.root))
    }

    pub fn octo_instance(&self, serial: &str) -> Option<Self> {
        coldplate_proto::octo::valid_serial(serial)
            .then(|| Self::under(&self.root.join("octos").join(serial)))
    }

    pub fn engine_file(&self) -> PathBuf {
        self.settings.join("engine.toml")
    }

    pub fn machine_file(&self) -> PathBuf {
        self.settings.join("machine")
    }

    pub fn machine(&self) -> Machine {
        compared(&self.machine_file(), own_mark().as_deref())
    }

    pub fn mark_machine(&self) -> io::Result<()> {
        let Some(mark) = own_mark() else {
            return Ok(());
        };
        fs::create_dir_all(&self.settings)?;
        let file = self.machine_file();
        let partial = file.with_extension(std::process::id().to_string());
        fs::write(&partial, format!("{mark}\n"))?;
        fs::rename(&partial, &file)
    }

    pub fn held(&self) -> bool {
        File::open(&self.lock)
            .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    pub fn hold(&self) -> io::Result<Option<Held>> {
        if let Some(folder) = self.lock.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.lock)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Held { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

pub fn named() -> Option<PathBuf> {
    env::var_os(NAMED)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub fn documents() -> Option<PathBuf> {
    user_folder("XDG_DOCUMENTS_DIR", "Documents")
}

pub fn named_documents() -> Option<PathBuf> {
    named_folder("XDG_DOCUMENTS_DIR")
}

pub fn user_folder(key: &str, fallback: &str) -> Option<PathBuf> {
    named_folder(key).or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(fallback)))
}

fn named_folder(key: &str) -> Option<PathBuf> {
    let home = PathBuf::from(env::var_os("HOME")?);
    let config = base("XDG_CONFIG_HOME", ".config")?;
    [config, home.join(".config")].iter().find_map(|folder| {
        let text = fs::read_to_string(folder.join("user-dirs.dirs")).ok()?;
        named_in(&text, key, &home)
    })
}

fn named_in(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let prefix = format!("{key}=");
    let line = text
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix(prefix.as_str()))?;
    let value = line.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    (path.is_absolute() && path != home).then_some(path)
}

pub fn runtime() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub fn base(key: &str, fallback: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(fallback)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_starting_service_gets_the_folder_only_once_the_stopping_one_has_let_go() {
        let folder = env::temp_dir().join(format!("coldplate-folder-{}", std::process::id()));
        let folders = Folders::under(&folder.join("one"));
        let stopping = folders.hold().unwrap();
        assert!(stopping.is_some());
        assert!(folders.hold().unwrap().is_none());
        drop(stopping);
        assert!(folders.hold().unwrap().is_some());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_folder_in_use_that_is_not_there_is_missing_and_never_taken_for_new() {
        let base = env::temp_dir().join(format!("coldplate-missing-{}", std::process::id()));
        let own = Folders::apart(&base.join("config"), &base.join("data"), &base);
        let shared = Folders::under(&base.join("documents/Coldplate"));
        assert!(!shared.missing(&own));
        fs::create_dir_all(&shared.settings).unwrap();
        Note::write(&own, &shared).unwrap();
        assert!(!shared.missing(&own));
        fs::remove_dir_all(&shared.root).unwrap();
        assert!(shared.missing(&own));
        fs::create_dir_all(&shared.root).unwrap();
        assert!(shared.missing(&own));
        fs::remove_dir_all(&base).unwrap();
    }
}
