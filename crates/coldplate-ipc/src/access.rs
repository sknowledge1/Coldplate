use std::io::{self, Write as _};
use std::process::{Command, Output, Stdio};

use crate::i18n::{tr, tr_later};
use crate::udev::RULE;

const INSTALL: &str = include_str!("../../../packaging/udev/install-udev-rule.sh");
// i18n: The system's password window shows this. Use at most 60 bytes, or the English text appears.
const REASON: &str = tr_later("Coldplate: allow access to devices");
const LONGEST_REASON: usize = 60;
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

pub(crate) fn reason(english: &'static str) -> String {
    let text = tr(english);
    if text.len() > LONGEST_REASON {
        return english.to_owned();
    }
    text
}

fn script(install: &str) -> String {
    format!("exec 3<<'RULE'\n{RULE}RULE\nset -- /dev/fd/3\n{install}")
}

fn install(mut command: Command) -> Result<(), Refused> {
    let mut child = command
        .args(["sh", "-s", &reason(REASON)])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Refused::NoPkexec,
            _ => Refused::Failed(error.to_string()),
        })?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(script(INSTALL).as_bytes());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_gets_the_rule_and_the_command_line_only_a_short_reason() {
        let mut child = Command::new("sh")
            .args(["-s", REASON])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = script("[ $# -eq 1 ]\ncat <\"$1\"\n");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, RULE.as_bytes());
        assert!(REASON.len() <= LONGEST_REASON);
    }
}
