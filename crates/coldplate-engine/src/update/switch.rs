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
    for name in [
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

pub fn keep_mount_to_itself() {
    for (name, value) in coldplate_ipc::package::environment_for_others() {
        // SAFETY: called at the start of main, before any other thread starts.
        unsafe {
            match value {
                Some(value) => env::set_var(name, value),
                None => env::remove_var(name),
            }
        }
    }
}

pub fn keep_files_here() {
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

#[cfg(test)]
mod tests {
    use coldplate_ipc::package;

    use super::*;

    fn told(who: &str, mut command: Command) {
        let words = "echo \"$0: mount [$APPDIR], libraries [$LD_LIBRARY_PATH]\"";
        assert!(command.args(["-c", words, who]).status().unwrap().success());
    }

    #[test]
    #[ignore = "a program on a mount, started by the tests below"]
    fn program_on_a_mount() {
        let Some(copy) = env::var_os("COPY") else {
            return;
        };
        keep_mount_to_itself();
        package::leave_mount(|| {
            keep_files_here();
            if copy == "fails" {
                let runtime = env::var_os("XDG_RUNTIME_DIR").unwrap();
                fs::remove_dir_all(Path::new(&runtime).join("coldplate")).unwrap();
            }
        });
        println!(
            "holds the mount: {}, AppImage: {}",
            Path::new("/proc/self/fd/9").exists(),
            package::Kind::own() == Some(package::Kind::AppImage)
        );
        told("other", Command::new("sh"));
        told("own", package::own_program("sh"));
    }

    fn runtime() -> tempfile::TempDir {
        tempfile::tempdir_in(env::current_exe().unwrap().parent().unwrap()).unwrap()
    }

    fn on_a_mount(copy: &str, runtime: &Path) -> (String, String) {
        let program = env::current_exe().unwrap();
        let mounted = program.parent().unwrap();
        let libraries = format!("{}/usr/lib:/kept", mounted.display());
        let mut shell = Command::new("sh");
        shell
            .args(["-c", "exec 9< /dev/null; exec \"$0\" \"$@\""])
            .arg(&program)
            .args(["--exact", "update::switch::tests::program_on_a_mount"])
            .args(["--ignored", "--nocapture"])
            .env_remove("FLATPAK_ID")
            .env("COPY", copy)
            .env("APPDIR", mounted)
            .env("APPIMAGE", "/image")
            .env("LD_LIBRARY_PATH", &libraries)
            .env("XDG_RUNTIME_DIR", runtime)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let started = crate::start_while_no_lock_is_held(&mut shell);
        let output = started.wait_with_output().unwrap();
        let own = format!(
            "own: mount [{}], libraries [{libraries}]\n",
            mounted.display()
        );
        (String::from_utf8_lossy(&output.stdout).into_owned(), own)
    }

    const OTHER: &str = "other: mount [], libraries [/kept]\n";

    #[test]
    fn a_service_that_left_the_mount_holds_nothing_of_it() {
        let runtime = runtime();
        let (said, _) = on_a_mount("starts", runtime.path());
        assert!(
            said.contains("holds the mount: false, AppImage: true\n"),
            "{said}"
        );
        assert!(said.contains(OTHER), "{said}");
    }

    #[test]
    fn a_program_that_stays_on_the_mount_keeps_it_to_itself() {
        let runtime = runtime();
        for (copy, runtime) in [
            ("fails", runtime.path()),
            ("impossible", Path::new("/dev/null")),
        ] {
            let (said, own) = on_a_mount(copy, runtime);
            assert!(
                said.contains("holds the mount: true, AppImage: true\n"),
                "{copy}: {said}"
            );
            assert!(said.contains(OTHER), "{copy}: {said}");
            assert!(said.contains(&own), "{copy}: {said}");
        }
    }
}
