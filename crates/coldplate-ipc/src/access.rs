use std::io::{self, Write as _};
use std::process::{Command, Output, Stdio};

use crate::udev::RULE;

const INSTALL: &str = include_str!("../../../packaging/udev/install-udev-rule.sh");
const PROMPT_CLOSED: i32 = 126;
const NOT_ALLOWED: i32 = 127;
const NOT_AUTHORIZED: &str = "Not authorized";

pub enum Refused {
    NoPkexec,
    NotAllowed,
    Failed(String),
}

pub fn allow(sandboxed: bool) -> Result<(), Refused> {
    if sandboxed {
        let mut command = Command::new("flatpak-spawn");
        command.args(["--host", "pkexec"]);
        install(command)
    } else {
        install(Command::new("pkexec"))
    }
}

pub fn allow_in_terminal() -> Result<(), Refused> {
    match allow(false) {
        Err(Refused::NoPkexec) => install(Command::new("sudo")),
        outcome => outcome,
    }
}

fn install(mut command: Command) -> Result<(), Refused> {
    let mut child = command
        .args(["sh", "-c", INSTALL, "install-udev-rule.sh", "/dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Refused::NoPkexec,
            _ => Refused::Failed(error.to_string()),
        })?;
    if let Some(mut rule) = child.stdin.take() {
        let _ = rule.write_all(RULE.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|error| Refused::Failed(error.to_string()))?;
    outcome(&output)
}

pub fn outcome(output: &Output) -> Result<(), Refused> {
    let said = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => Ok(()),
        Some(PROMPT_CLOSED) => Err(Refused::NotAllowed),
        Some(NOT_ALLOWED) if said.contains(NOT_AUTHORIZED) => Err(Refused::NotAllowed),
        _ => {
            let said = said.lines().rev().find(|line| !line.trim().is_empty());
            Err(Refused::Failed(said.map_or_else(
                || output.status.to_string(),
                |line| line.trim().to_string(),
            )))
        }
    }
}
