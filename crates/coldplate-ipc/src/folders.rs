use std::env;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

pub const NAMED: &str = "COLDPLATE_FOLDER";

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

    pub fn current() -> Option<Self> {
        match named() {
            Some(root) => Some(Self::under(&root)),
            None => Self::own(),
        }
    }

    pub fn engine_file(&self) -> PathBuf {
        self.settings.join("engine.toml")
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
        for folders in [
            Folders::under(&folder.join("one")),
            Folders::apart(&folder.join("settings"), &folder.join("data"), &folder),
        ] {
            let stopping = folders.hold().unwrap();
            assert!(stopping.is_some());
            assert!(folders.hold().unwrap().is_none());
            drop(stopping);
            assert!(folders.hold().unwrap().is_some());
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
