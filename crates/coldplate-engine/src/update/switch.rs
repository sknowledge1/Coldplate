use std::ffi::OsStr;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use semver::Version;

use super::Kind;
use super::trial::{ON_TRIAL, WENT_BACK};

const FLATPAK_UPDATED: &str = "/app/.updated";
pub(super) const PATIENCE: Duration = Duration::from_secs(8);
const GOODBYE: Duration = Duration::from_secs(1);

pub(super) struct Started(Option<(u64, u64)>);

impl Started {
    pub(super) fn now(kind: &Kind) -> Self {
        Self(match kind {
            Kind::AppImage(image) => place(image),
            Kind::Flatpak => None,
        })
    }

    pub(super) fn replaced(&self, kind: &Kind) -> bool {
        match kind {
            Kind::AppImage(image) => place(image).is_some_and(|now| Some(now) != self.0),
            Kind::Flatpak => Path::new(FLATPAK_UPDATED).exists(),
        }
    }
}

fn place(image: &Path) -> Option<(u64, u64)> {
    fs::metadata(image)
        .ok()
        .map(|found| (found.dev(), found.ino()))
}

pub(super) fn outside(command: &mut Command) -> &mut Command {
    if let Some(mounted) = env::var_os("APPDIR") {
        let mounted = PathBuf::from(mounted);
        let paths = env::var_os("LD_LIBRARY_PATH").unwrap_or_default();
        let kept: Vec<PathBuf> = env::split_paths(&paths)
            .filter(|path| !path.as_os_str().is_empty() && !path.starts_with(&mounted))
            .collect();
        match env::join_paths(kept) {
            Ok(paths) if !paths.is_empty() => command.env("LD_LIBRARY_PATH", paths),
            _ => command.env_remove("LD_LIBRARY_PATH"),
        };
    }
    for name in [
        "APPDIR",
        "APPIMAGE",
        "ARGV0",
        "OWD",
        "COLDPLATE_OFF_MOUNT",
        ON_TRIAL,
        WENT_BACK,
    ] {
        command.env_remove(name);
    }
    command
}

fn refusals(socket: &Path) -> PathBuf {
    socket.with_file_name("update-refused")
}

pub(super) fn refused(version: &Version) -> bool {
    coldplate_ipc::socket_path()
        .and_then(|socket| fs::read_to_string(refusals(&socket)).ok())
        .is_some_and(|text| text == version.to_string())
}

pub(super) fn keep_files_here() {
    // SAFETY: the call takes no pointers and only marks open descriptors to close at exec.
    unsafe { libc::close_range(3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC as i32) };
}

pub fn switch(socket: &Path) -> io::Result<()> {
    match super::kind() {
        Some(Kind::AppImage(image)) => {
            let mut command = Command::new(image);
            command.arg("coldplated").args(env::args_os().skip(1));
            outside(&mut command);
            keep_files_here();
            Err(command.exec())
        }
        Some(Kind::Flatpak) => hand_over(socket),
        None => Ok(()),
    }
}

fn hand_over(socket: &Path) -> io::Result<()> {
    let mut command = Command::new("flatpak-spawn");
    command
        .args(["--latest-version", "coldplated"])
        .args(env::args_os().skip(1))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut helper = crate::notify::not_inherited(&mut command).spawn()?;
    let until = Instant::now() + PATIENCE;
    let mut answers = false;
    while !answers && Instant::now() < until && helper.try_wait()?.is_none() {
        thread::sleep(Duration::from_millis(100));
        answers = answering(socket, until).is_ok();
    }
    if !answers {
        end(&mut helper);
    }
    let _ = helper.kill();
    let _ = helper.wait();
    if answers {
        return Ok(());
    }
    if let Some(version) = super::bundle::installed() {
        let _ = fs::write(refusals(socket), version.to_string());
    }
    Err(io::Error::other(
        "the updated service did not start; this one goes on",
    ))
}

fn answering(socket: &Path, until: Instant) -> io::Result<()> {
    let left = until
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1));
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(left))?;
    coldplate_ipc::write_message(&stream, &coldplate_ipc::Request::Subscribe)?;
    stream.read_exact(&mut [0])
}

fn end(helper: &mut Child) {
    if !matches!(helper.try_wait(), Ok(None)) {
        return;
    }
    // SAFETY: the call takes no pointers, and the running child still owns its number.
    unsafe { libc::kill(helper.id().cast_signed(), libc::SIGINT) };
    let until = Instant::now() + GOODBYE;
    while matches!(helper.try_wait(), Ok(None)) && Instant::now() < until {
        thread::sleep(Duration::from_millis(50));
    }
}

pub(super) fn version_of(program: &OsStr, words: &[&str]) -> Option<Version> {
    let mut command = Command::new(program);
    command.args(words).arg("--version").stderr(Stdio::null());
    told(outside(&mut command))
}

pub(super) fn told(command: &mut Command) -> Option<Version> {
    let told = command.output().ok()?;
    let told = std::str::from_utf8(&told.stdout).ok()?;
    Version::parse(told.split_whitespace().last()?).ok()
}
