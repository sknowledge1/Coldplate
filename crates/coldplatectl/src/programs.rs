use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use coldplate_device::hidraw::Found;
use coldplate_i18n::{tr, trf};
use coldplate_ipc::FAN_PROGRAMS;

use crate::{CommandResult, print};

struct Seen {
    running: Vec<(String, String)>,
    holding: Vec<(String, String, PathBuf)>,
    unreadable: usize,
}

fn in_flatpak() -> bool {
    env::var_os("FLATPAK_ID").is_some()
}

fn look_around(watched: &[PathBuf]) -> Option<Seen> {
    let own = std::process::id().to_string();
    let mut seen = Seen {
        running: Vec::new(),
        holding: Vec::new(),
        unreadable: 0,
    };
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.filter_map(Result::ok) {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == own {
            continue;
        }
        let process = entry.path();
        let Ok(comm) = fs::read_to_string(process.join("comm")) else {
            continue;
        };
        let comm = comm.trim().to_string();
        let arguments = fs::read(process.join("cmdline")).unwrap_or_default();
        let program = arguments
            .split(|&b| b == 0)
            .take(2)
            .filter_map(|argument| Path::new(std::str::from_utf8(argument).ok()?).file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .chain([comm.clone()])
            .find(|name| FAN_PROGRAMS.contains(&name.as_str()));
        if let Some(program) = program {
            seen.running.push((program, pid.clone()));
        }
        let Ok(fds) = fs::read_dir(process.join("fd")) else {
            seen.unreadable += 1;
            continue;
        };
        for fd in fds.filter_map(Result::ok) {
            if let Ok(target) = fs::read_link(fd.path())
                && watched.contains(&target)
            {
                seen.holding.push((comm.clone(), pid.clone(), target));
            }
        }
    }
    seen.running.sort();
    seen.holding.sort();
    seen.holding.dedup();
    Some(seen)
}

fn watched_nodes(hidraw: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut watched: Vec<PathBuf> = hidraw.into_iter().collect();
    let usb: Vec<PathBuf> = watched
        .iter()
        .filter_map(|node| coldplate_device::usbfs::node_of_hidraw(node).ok())
        .collect();
    watched.extend(usb);
    watched
}

fn aquaero_chip() -> bool {
    fs::read_dir("/sys/class/hwmon").is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            fs::read_to_string(entry.path().join("name")).is_ok_and(|name| name.trim() == "aquaero")
        })
    })
}

pub(crate) fn other_programs(found: &[Found]) -> String {
    let watched = watched_nodes(found.iter().filter_map(|f| f.node.clone()));
    let Some(seen) = look_around(&watched) else {
        return "\n== Other programs ==\n/proc cannot be read\n".to_string();
    };
    let sandboxed = in_flatpak();
    let mut text = String::from("\n== Other programs ==\n");
    if sandboxed {
        text.push_str("Run from inside the Flatpak: programs outside it cannot be seen.\n");
    }
    let running: Vec<String> = seen
        .running
        .iter()
        .map(|(program, pid)| format!("{program} (pid {pid})"))
        .collect();
    let _ = writeln!(
        text,
        "Fan control programs running: {}",
        match (running.is_empty(), sandboxed) {
            (false, _) => running.join(", "),
            (true, false) => "none".to_string(),
            (true, true) => "none seen".to_string(),
        }
    );
    if !running.is_empty() && aquaero_chip() {
        text.push_str(
            "A fan program writing the aquaero's pwm files changes controller presets, and one \
             preset can drive several outputs. From the driver's source, a fan program driving \
             pwmN also points output N at preset N, with minimum power 0 %.\n",
        );
    }
    if seen.holding.is_empty() {
        text.push_str(if sandboxed {
            "No other program seen holding an Aqua Computer device node.\n"
        } else {
            "No other program holds an Aqua Computer device node.\n"
        });
    }
    for (comm, pid, target) in &seen.holding {
        let _ = writeln!(text, "{comm} (pid {pid}) holds {}", target.display());
    }
    if seen.unreadable > 0 {
        let _ = writeln!(
            text,
            "The open files of {} processes of other users cannot be read without root.",
            seen.unreadable
        );
    }
    text
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DriverPwm {
    Apart,
    Outputs,
    Presets,
}

pub(crate) fn before_write_notice(node: &Path, driver: DriverPwm) -> CommandResult {
    let mut text = String::new();
    let mut driver_writers = false;
    if let Some(seen) = look_around(&watched_nodes([node.to_path_buf()])) {
        if !seen.running.is_empty() {
            let running: Vec<String> = seen
                .running
                .iter()
                .map(|(program, pid)| format!("{program} (pid {pid})"))
                .collect();
            // i18n: coldplatectl, before it writes to a device; {0} is a list of programs such as "fan2go (pid 812)"
            let line = trf("Fan programs running: {0}.", &[&running.join(", ")]);
            writeln!(text, "{line}")?;
        }
        let mut holders: Vec<(&String, &String)> = seen
            .holding
            .iter()
            .map(|(comm, pid, _)| (comm, pid))
            .collect();
        holders.dedup();
        for (comm, pid) in holders {
            // i18n: coldplatectl, before it writes to a device; {0} is a program's name, {1} its process number
            let line = trf("{0} (pid {1}) holds this device.", &[comm, pid]);
            writeln!(text, "{line}")?;
        }
        if driver != DriverPwm::Apart && !seen.running.is_empty() {
            // i18n: coldplatectl, after the line naming the fan programs running
            let line = tr(
                "Through the kernel driver they can set this device too. Let one program own it.",
            );
            writeln!(text, "{line}")?;
            driver_writers = true;
        }
    }
    if in_flatpak() {
        // i18n: coldplatectl run from the Flatpak, before it writes to a device
        let line = tr("From inside the Flatpak, fan programs outside it cannot be seen.");
        writeln!(text, "{line}")?;
        driver_writers = true;
    }
    if driver == DriverPwm::Presets && driver_writers {
        // i18n: coldplatectl, before it writes to an aquaero; pwm is the name of the kernel driver's files
        let line = tr(
            "On an aquaero, the driver's source shows that a write to its pwm files changes a controller preset, which may drive several outputs.",
        );
        writeln!(text, "{line}")?;
    }
    print(&text)
}
