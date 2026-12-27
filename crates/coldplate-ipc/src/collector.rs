use std::env;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA256};
use rustix::io::{FdFlags, fcntl_setfd};
use semver::Version;
use serde::Deserialize;

use crate::folders;
use crate::i18n::trf;
use crate::package::{self, Kind};

pub const REPOSITORY: &str = "https://github.com/sknowledge1/Coldplate_collector";
pub const NEWEST: &str = "https://github.com/sknowledge1/Coldplate_collector/releases/latest";
pub const NAMED: &str = "COLDPLATE_COLLECTOR";
const RESTORE: &str = "COLDPLATE_COLLECT_RESTORE";
const GUARD: &str = "COLDPLATE_COLLECT_GUARD";
const BEFORE: &str = "Coldplate-Collect-";
const AFTER: &str = "-x86_64.AppImage";
const CLOSES: Duration = Duration::from_secs(2);
const ANSWERS: Duration = Duration::from_secs(30);

pub fn named() -> Option<PathBuf> {
    env::var_os(NAMED)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn puts_settings_back() -> bool {
    env::var_os(GUARD).is_some() || env::var_os(RESTORE).is_some_and(|value| value == "1")
}

pub fn program_name(version: &Version) -> String {
    format!("{BEFORE}{version}{AFTER}")
}

pub fn sums_name(version: &Version) -> String {
    format!("{BEFORE}{version}-SHA256SUMS")
}

pub fn expected_sum(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == file).then(|| sum.to_ascii_lowercase())
    })
}

pub fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sum_of(mut file: &File) -> io::Result<String> {
    let mut digest = Context::new(&SHA256);
    let mut buffer = vec![0; 256 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(hexadecimal(digest.finish().as_ref()));
        }
        digest.update(&buffer[..count]);
    }
}

fn runs(image: &File) -> bool {
    use std::os::unix::ffi::OsStrExt as _;

    let place = |file: fs::Metadata| (file.dev(), file.ino());
    let Ok(image) = image.metadata().map(place) else {
        return true;
    };
    let is_it = |path: &Path| fs::metadata(path).is_ok_and(|file| place(file) == image);
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().as_bytes()[0].is_ascii_digit())
        .any(|process| {
            let process = process.path();
            is_it(&process.join("exe"))
                || fs::read(process.join("environ")).is_ok_and(|environment| {
                    environment
                        .split(|byte| *byte == 0)
                        .filter_map(|set| set.strip_prefix(b"APPIMAGE="))
                        .any(|path| is_it(Path::new(std::ffi::OsStr::from_bytes(path))))
                })
        })
}

#[derive(Debug, Clone)]
pub struct Shelf {
    folder: PathBuf,
}

impl Shelf {
    pub fn own() -> Option<Self> {
        folders::base("XDG_DATA_HOME", ".local/share")
            .map(|data| Self::at(data.join("coldplate/collector")))
    }

    pub fn at(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    pub fn versions(&self) -> Vec<Version> {
        let mut found: Vec<Version> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let version = name.strip_prefix(BEFORE)?.strip_suffix(AFTER)?;
                Version::parse(version).ok()
            })
            .collect();
        found.sort();
        found
    }

    pub fn newest(&self) -> Option<Version> {
        self.versions().pop()
    }

    pub fn turn(&self) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.file("lock"))?;
        file.lock()?;
        Ok(file)
    }

    pub fn open(&self, version: &Version) -> Result<Program, String> {
        let name = program_name(version);
        let path = self.file(&name);
        let held = self
            .hold(&path)
            // i18n: {0} is a file, {1} what the system said went wrong
            .map_err(|error| trf("Cannot open {0}: {1}", &[&path.display(), &error]))?;
        let sums = fs::read_to_string(self.file(&sums_name(version))).unwrap_or_default();
        if expected_sum(&sums, &name).is_none_or(|sum| !sum_of(&held).is_ok_and(|own| own == sum)) {
            // i18n: {0} is a file name
            return Err(trf(
                "{0} no longer matches its checksum and was not started.",
                &[&name],
            ));
        }
        Ok(Program {
            path,
            held: Some(held),
        })
    }

    pub fn kept(&self) -> Option<Result<(Program, Version), String>> {
        let version = self.newest()?;
        Some(self.open(&version).map(|program| (program, version)))
    }

    fn hold(&self, path: &Path) -> io::Result<File> {
        let file = File::open(path)?;
        file.lock_shared()?;
        if fs::metadata(path)?.ino() == file.metadata()?.ino() {
            Ok(file)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    pub fn remove(&self, version: &Version) -> io::Result<bool> {
        let path = self.file(&program_name(version));
        let file = File::open(&path)?;
        let until = Instant::now() + CLOSES;
        while file.try_lock().is_err() || runs(&file) {
            if Instant::now() > until {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        fs::remove_file(&path)?;
        let _ = fs::remove_file(self.file(&sums_name(version)));
        Ok(true)
    }

    pub fn clear_parts(&self) {
        let parts = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for part in parts.map(|entry| entry.path()) {
            if part.extension().is_some_and(|end| end == "download") {
                let _ = fs::remove_file(part);
            }
        }
    }

    pub fn waits(&self) -> bool {
        self.file("waiting").exists()
    }

    pub fn set_waits(&self, waits: bool) {
        let file = self.file("waiting");
        if waits {
            let _ = fs::create_dir_all(&self.folder).and_then(|()| File::create(file));
        } else {
            let _ = fs::remove_file(file);
        }
    }
}

#[derive(Debug)]
pub struct OwnFolder(PathBuf);

impl OwnFolder {
    fn new() -> io::Result<Self> {
        let mut number = 0_u32;
        loop {
            let folder = env::temp_dir().join(format!("coldplate-collector-{number}"));
            match fs::DirBuilder::new().mode(0o700).create(&folder) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                made => return made.map(|()| Self(folder)),
            }
        }
    }
}

impl Drop for OwnFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug)]
pub struct Program {
    path: PathBuf,
    held: Option<File>,
}

#[derive(Deserialize)]
struct Status {
    unfinished: bool,
}

impl Program {
    pub fn named(path: PathBuf) -> Self {
        Self { path, held: None }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn command(&self) -> io::Result<Command> {
        if let Some(held) = &self.held {
            fcntl_setfd(held, FdFlags::empty())?;
        }
        let mut command = Command::new(&self.path);
        if self.unpacks() {
            command.arg("--appimage-extract-and-run");
        }
        package::outside(&mut command);
        Ok(command)
    }

    pub fn command_apart(&self) -> io::Result<(Command, Option<OwnFolder>)> {
        let mut command = self.command()?;
        let folder = self.unpacks().then(OwnFolder::new).transpose()?;
        if let Some(OwnFolder(path)) = &folder {
            command.env("TMPDIR", path);
        }
        Ok((command, folder))
    }

    fn unpacks(&self) -> bool {
        Kind::own() == Some(Kind::Flatpak) && self.is_appimage()
    }

    fn is_appimage(&self) -> bool {
        let mut start = [0; 11];
        File::open(&self.path).is_ok_and(|mut file| file.read_exact(&mut start).is_ok())
            && start.starts_with(b"\x7fELF")
            && start.ends_with(b"AI\x02")
    }

    pub fn unfinished(&self) -> Option<bool> {
        let (mut command, _folder) = self.command_apart().ok()?;
        let mut child = command
            .arg("--status")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let until = Instant::now() + ANSWERS;
        while child.try_wait().ok()?.is_none() {
            if Instant::now() > until {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut told = String::new();
        child.stdout.take()?.read_to_string(&mut told).ok()?;
        if !child.wait().ok()?.success() {
            return None;
        }
        serde_json::from_str::<Status>(told.trim())
            .ok()
            .map(|status| status.unfinished)
    }
}
