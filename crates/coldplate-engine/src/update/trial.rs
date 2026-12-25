use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

use coldplate_ipc::folders::Folders;
use coldplate_ipc::taking::Kept;
use semver::Version;

use super::Kind;
use super::switch::{PATIENCE, keep_files_here, outside};
use crate::notify::Notify;

const SETTLES: Duration = Duration::from_secs(5);
const GOODBYE: Duration = Duration::from_secs(10);
const HEARD: Duration = Duration::from_secs(1);
const LOOKS: Duration = Duration::from_millis(100);
const OWN: &str = env!("CARGO_PKG_VERSION");
pub(super) const ON_TRIAL: &str = "COLDPLATE_ON_TRIAL";
pub(super) const WENT_BACK: &str = "COLDPLATE_WENT_BACK";

fn beside(image: &Path, what: &str) -> PathBuf {
    let name = image.file_name().unwrap_or_default().to_string_lossy();
    image.with_file_name(format!(".{name}.{what}"))
}

pub(super) fn refused(kind: &Kind, version: &Version) -> bool {
    matches!(kind, Kind::AppImage(image) if fs::read_to_string(beside(image, "refused"))
        .is_ok_and(|text| text == version.to_string()))
}

pub(super) fn replace(image: &Path, new: &Path) -> io::Result<()> {
    let previous = beside(image, "previous");
    if !previous.exists() {
        let _ = fs::hard_link(image, previous);
    }
    fs::rename(new, image)?;
    let _ = fs::remove_file(beside(image, "refused"));
    Ok(())
}

pub fn run(socket: Option<&Path>) -> io::Result<bool> {
    let Some(Kind::AppImage(image)) = super::kind() else {
        return Ok(false);
    };
    let socket = socket
        .map(Path::to_owned)
        .or_else(coldplate_ipc::socket_path);
    let (Some(socket), Some(folders)) = (socket, Folders::current()) else {
        return Ok(false);
    };
    if env::var_os(ON_TRIAL).is_some()
        || !beside(&image, "previous").exists()
        || UnixStream::connect(&socket).is_ok()
    {
        return Ok(false);
    }
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(&stop))?;
    }
    keep_files_here();
    match watch(&image, &socket, &folders, &stop)? {
        Some(mut old) => Err(old.args(env::args_os().skip(1)).exec()),
        None => Ok(true),
    }
}

fn service_in(image: &Path) -> Command {
    let mut command = Command::new(image);
    outside(command.arg("coldplated"));
    command
}

fn watch(
    image: &Path,
    socket: &Path,
    folders: &Folders,
    stop: &AtomicBool,
) -> io::Result<Option<Command>> {
    let kept = Kept::now(folders)?;
    let mut service = service_in(image)
        .args(env::args_os().skip(1))
        .env(ON_TRIAL, "1")
        .env_remove("WATCHDOG_PID")
        .stdin(Stdio::null())
        .process_group(0)
        .spawn()?;
    let passed = proves_itself(&mut service, socket, stop);
    let stopped = stop.load(Ordering::Relaxed);
    if stopped {
        signal(&mut service, libc::SIGTERM);
        let until = Instant::now() + GOODBYE;
        while service.try_wait()?.is_none() && Instant::now() < until {
            thread::sleep(LOOKS);
        }
    } else if passed {
        Notify::from_env().successor(service.id());
        thread::sleep(HEARD);
        let _ = fs::remove_file(beside(image, "previous"));
        return Ok(None);
    }
    if service.try_wait()?.is_some_and(|status| status.success()) {
        return Ok(None);
    }
    signal(&mut service, libc::SIGKILL);
    service.wait()?;
    if stopped {
        return Ok(None);
    }
    fs::rename(beside(image, "previous"), image)?;
    let _ = fs::write(beside(image, "refused"), OWN);
    if let Err(error) = kept.put_back() {
        eprintln!("coldplated: cannot put the settings back: {error}");
    }
    let mut old = service_in(image);
    old.env(WENT_BACK, OWN);
    Ok(Some(old))
}

fn signal(service: &mut Child, signal: libc::c_int) {
    if matches!(service.try_wait(), Ok(None)) {
        // SAFETY: the call takes no pointers, and the running child still owns its number.
        unsafe { libc::kill(-service.id().cast_signed(), signal) };
    }
}

fn proves_itself(service: &mut Child, socket: &Path, stop: &AtomicBool) -> bool {
    let mut goes_on = || !stop.load(Ordering::Relaxed) && matches!(service.try_wait(), Ok(None));
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until && goes_on() {
        thread::sleep(LOOKS);
        if answers(socket, until, SETTLES, &mut goes_on).unwrap_or(false) {
            let until = Instant::now() + SETTLES;
            return answers(socket, until, Duration::ZERO, &mut goes_on).unwrap_or(false);
        }
    }
    false
}

fn answers(
    socket: &Path,
    until: Instant,
    stays: Duration,
    goes_on: &mut impl FnMut() -> bool,
) -> io::Result<bool> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(LOOKS))?;
    coldplate_ipc::write_message(&stream, &coldplate_ipc::Request::Subscribe)?;
    let mut settled = None;
    while goes_on() {
        if Instant::now() >= settled.unwrap_or(until) {
            return Ok(settled.is_some());
        }
        match stream.read(&mut [0; 4096]) {
            Ok(0) => return Ok(false),
            Ok(_) => {
                settled.get_or_insert_with(|| Instant::now() + stays);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::server;

    const SOCKET: &str = "COLDPLATE_TEST_NEW_VERSION";

    #[test]
    #[ignore = "the new version, started by the test below"]
    fn new_version() {
        let Some(socket) = env::var_os(SOCKET).map(PathBuf::from) else {
            return;
        };
        let (sender, commands) = server::channel();
        server::accept_clients(server::bind(&socket).unwrap(), sender).unwrap();
        let hangs = env::var_os("HANGS").map(|_| Instant::now() + Duration::from_secs(2));
        server::hold_back(&commands, "starting", || {
            if hangs.is_some_and(|hangs| Instant::now() > hangs) {
                server::Waiting::Go
            } else {
                server::Waiting::Wait
            }
        });
        thread::sleep(Duration::from_secs(60));
    }

    fn after_a_trial(mode: &str) -> [String; 4] {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::under(&dir.path().join("Coldplate"));
        fs::create_dir_all(&folders.settings).unwrap();
        fs::write(folders.engine_file(), "old").unwrap();
        let [image, new, process, socket] =
            ["image", "new", "process", "socket"].map(|name| dir.path().join(name));
        let added = folders.settings.join("accounts.json");
        fs::write(&image, "old").unwrap();
        let script = format!(
            "#!/bin/sh\necho $$ > '{}'\nprintf new | tee '{}' > '{}'\n{mode}\n\
             {SOCKET}='{}' exec '{}' --exact update::trial::tests::new_version --ignored > /dev/null\n",
            process.display(),
            folders.engine_file().display(),
            added.display(),
            socket.display(),
            env::current_exe().unwrap().display(),
        );
        fs::write(&new, &script).unwrap();
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).unwrap();
        replace(&image, &new).unwrap();

        let old = watch(&image, &socket, &folders, &AtomicBool::new(false)).unwrap();
        if old.is_none() {
            let process = fs::read_to_string(process).unwrap().trim().parse().unwrap();
            // SAFETY: the call takes no pointers, and the number is that of the running child.
            assert_eq!(unsafe { libc::kill(process, libc::SIGKILL) }, 0);
        }
        let refusal = refused(
            &Kind::AppImage(image.clone()),
            &Version::parse(OWN).unwrap(),
        );
        assert_eq!(old.is_some(), refusal);
        let previous = beside(&image, "previous");
        [image, previous, folders.engine_file(), added].map(|file| match fs::read_to_string(file) {
            Ok(text) if text == script => "new".into(),
            Ok(text) => text,
            Err(_) => "none".into(),
        })
    }

    #[test]
    fn a_new_version_stays_or_gives_way_to_the_last_one_and_its_settings() {
        let mut trials = Command::new(env::current_exe().unwrap());
        trials
            .args(["--exact", "update::trial::tests::trials", "--ignored"])
            .stdout(Stdio::piped());
        let started = loop {
            if let Ok(_no_lock_is_held) = crate::PROGRAM_STARTS.try_write() {
                break trials.spawn();
            }
            thread::sleep(Duration::from_millis(1));
        };
        let output = started.unwrap().wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{said}"
        );
    }

    #[test]
    #[ignore = "started by the test above, away from other tests' locks"]
    fn trials() {
        assert_eq!(after_a_trial(""), ["new", "none", "new", "new"]);
        for mode in ["exit 1", "export HANGS=1"] {
            assert_eq!(
                after_a_trial(mode),
                ["old", "none", "old", "none"],
                "{mode}"
            );
        }
    }
}
