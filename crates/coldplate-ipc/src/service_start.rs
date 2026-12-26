use std::ffi::{OsStr, OsString};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::package;

pub const RETRY: Duration = Duration::from_millis(700);
const RETRY_STARTING: Duration = Duration::from_millis(50);
const STARTING: Duration = Duration::from_secs(3);
const UNIT: &str = "coldplated-app.service";
const UNITS: [&str; 2] = ["coldplated-app*.service", "coldplated.service"];
const PACKAGED: &str = include_str!("../../../packaging/systemd/coldplated.service");
const PASSED_ON: [&str; 26] = [
    "COLDPLATE_DISABLE_AUTO_UPDATE",
    "COLDPLATE_FOLDER",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_DATA_DIRS",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "XDG_SESSION_TYPE",
    "DESKTOP_SESSION",
    "KDE_SESSION_VERSION",
    "SWAYSOCK",
    "I3SOCK",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "PATH",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_MESSAGES",
    "LC_NUMERIC",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Asked,
    Running,
    Stopping,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Off,
    Stopping,
    Starting,
    Running,
}

pub fn pause(started: Option<Instant>, now: Instant) -> Duration {
    if started.is_some_and(|at| now.saturating_duration_since(at) < STARTING) {
        RETRY_STARTING
    } else {
        RETRY
    }
}

pub fn beside() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("coldplated")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| "coldplated".into())
}

pub fn by_systemd(safe_mode: bool) -> Start {
    let Some(program) = program().filter(|_| login_session()) else {
        return Start::Unavailable;
    };
    match unit() {
        Some(Unit::Off) => {}
        Some(Unit::Stopping) => return Start::Stopping,
        Some(Unit::Starting) if safe_mode => {
            for unit in UNITS {
                quiet("systemctl", ["--user", "stop", unit]);
            }
        }
        Some(Unit::Starting | Unit::Running) => return Start::Running,
        None => return Start::Unavailable,
    }
    let run = |name: &str| {
        quiet(
            "systemd-run",
            arguments(name, &program, safe_mode, |name| std::env::var_os(name)),
        )
    };
    if run(UNIT) {
        return Start::Asked;
    }
    match unit() {
        Some(Unit::Stopping) => Start::Stopping,
        Some(Unit::Starting | Unit::Running) => Start::Running,
        Some(Unit::Off) if run(&format!("coldplated-app-{}.service", std::process::id())) => {
            Start::Asked
        }
        Some(Unit::Off) | None => Start::Unavailable,
    }
}

fn quiet(program: &str, words: impl IntoIterator<Item = impl AsRef<OsStr>>) -> bool {
    Command::new(program)
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn program() -> Option<Vec<OsString>> {
    match package::Kind::own() {
        Some(package::Kind::Flatpak) => None,
        Some(package::Kind::AppImage) => {
            let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
            (image.is_file() && mounted(Path::new(&std::env::var_os("APPDIR")?)))
                .then(|| vec![image.into(), "coldplated".into()])
        }
        None => Some(vec![beside().into()]),
    }
}

fn mounted(folder: &Path) -> bool {
    let device = |path: &Path| std::fs::metadata(path).map(|found| found.dev()).ok();
    device(folder) != folder.parent().and_then(device)
}

fn login_session() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let own = std::fs::metadata("/proc/self").map(|own| format!("/run/user/{}", own.uid()));
    !set("COLDPLATE_SOCKET")
        && !set("NOTIFY_SOCKET")
        && !Path::new("/run/.containerenv").exists()
        && own.is_ok_and(|own| std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| dir == *own))
}

fn unit() -> Option<Unit> {
    let shown = Command::new("systemctl")
        .args(["--user", "show", "--property=ActiveState", "--value"])
        .args(UNITS)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|shown| shown.status.success())?;
    Some(unit_in(&String::from_utf8_lossy(&shown.stdout)))
}

fn unit_in(states: &str) -> Unit {
    let mut found = Unit::Off;
    for state in states.split_whitespace() {
        match state {
            "inactive" | "failed" => {}
            "deactivating" => found = Unit::Stopping,
            "activating" => return Unit::Starting,
            _ => return Unit::Running,
        }
    }
    found
}

fn arguments(
    unit: &str,
    program: &[OsString],
    safe_mode: bool,
    read: impl Fn(&str) -> Option<OsString>,
) -> Vec<OsString> {
    let mut words: Vec<OsString> = [
        "--user",
        "--collect",
        "--no-block",
        "--quiet",
        "--description=Coldplate background service",
        "--property=PartOf=graphical-session.target",
    ]
    .map(OsString::from)
    .to_vec();
    words.push(format!("--unit={unit}").into());
    words.extend(
        PACKAGED
            .lines()
            .take_while(|line| *line != "[Install]")
            .filter(|line| {
                line.split_once('=').is_some_and(|(key, _)| {
                    !matches!(key, "Description" | "Documentation" | "ExecStart")
                        && !(safe_mode && key == "Restart")
                })
            })
            .map(|line| format!("--property={line}").into()),
    );
    for name in PASSED_ON {
        if let Some(value) = read(name).filter(|value| !value.is_empty()) {
            let mut word = OsString::from(format!("--setenv={name}="));
            word.push(value);
            words.push(word);
        }
    }
    words.push("--".into());
    words.extend_from_slice(program);
    words.push("run".into());
    if safe_mode {
        words.push("--safe-mode".into());
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unit_restarts_failures_like_the_packaged_one() {
        let words = |safe_mode| -> Vec<String> {
            arguments(UNIT, &["/opt/coldplated".into()], safe_mode, |name| {
                (name == "COLDPLATE_FOLDER").then(|| "/home/a b".into())
            })
            .into_iter()
            .map(|word| word.into_string().unwrap())
            .collect()
        };
        let safe = words(true);
        assert!(safe.ends_with(&["run".into(), "--safe-mode".into()]));
        assert!(!safe.iter().any(|word| word.contains("Restart=")));
        let words = words(false);
        for wanted in [
            "--unit=coldplated-app.service",
            "--property=Type=notify",
            "--property=Restart=on-failure",
            "--property=StartLimitBurst=5",
            "--property=WatchdogSec=90",
            "--property=KillMode=process",
            "--setenv=COLDPLATE_FOLDER=/home/a b",
        ] {
            assert!(words.iter().any(|word| word == wanted), "{wanted}");
        }
        assert!(!words.iter().any(|word| word.contains("ExecStart")));
        let end = words.iter().position(|word| word == "--").unwrap();
        assert_eq!(words[end + 1..], ["/opt/coldplated", "run"]);
    }

    #[test]
    fn a_unit_waiting_for_its_restart_is_told_from_a_running_one() {
        assert_eq!(unit_in("inactive\n\nfailed\n"), Unit::Off);
        assert_eq!(unit_in("deactivating\n\ninactive\n"), Unit::Stopping);
        assert_eq!(unit_in("activating\n\ninactive\n"), Unit::Starting);
        assert_eq!(unit_in("deactivating\n\nactive\n"), Unit::Running);
    }

    #[test]
    fn the_window_asks_more_often_only_right_after_it_started_the_service() {
        let now = Instant::now();
        assert_eq!(pause(None, now), RETRY);
        assert_eq!(pause(Some(now), now), RETRY_STARTING);
        assert_eq!(pause(Some(now), now + STARTING), RETRY);
    }
}
