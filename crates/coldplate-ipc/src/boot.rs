use std::path::Path;
use std::process::Command;

use crate::access::{Refused, outcome, reason};
use crate::i18n::tr_later;
use crate::package::Kind;
use crate::service_start::beside;

const ACCESS: &str = include_str!("boot-access.sh");
const SETUP: &str = include_str!("boot-unit.sh");
// i18n: The system's password window shows this. Use at most 60 bytes, or the English text appears.
const START: &str = tr_later("Coldplate: start the service before login");
// i18n: The system's password window shows this. Use at most 60 bytes, or the English text appears.
const REMOVE: &str = tr_later("Coldplate: remove startup before login");

pub enum Error {
    Folder,
    NotAllowed,
    Failed(String),
}

pub enum Action {
    Check,
    Package,
    Enable,
    Disable { keep_linger: bool },
}

fn unit(kind: Option<Kind>, path: &Path) -> Option<String> {
    let mut template = include_str!("../../../packaging/systemd/coldplated.service").to_string();
    let command = if kind == Some(Kind::Flatpak) {
        template = template
            .replace("Type=notify", "Type=simple")
            .replace("NotifyAccess=all\n", "")
            .replace("WatchdogSec=90\n", "")
            .replace("Restart=on-failure\nRestartSec=5\n", "");
        format!("flatpak run --command=coldplated {} run", crate::APP_ID)
    } else {
        let name = path.to_str()?;
        if !path.is_absolute() || name.contains('=') || name.chars().any(char::is_control) {
            return None;
        }
        let name = name
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%");
        if kind == Some(Kind::AppImage) {
            format!(":/usr/bin/env -- \"{name}\" coldplated run")
        } else {
            format!(":/usr/bin/env -- \"{name}\" run")
        }
    };
    let body = template.replace("ExecStart=coldplated run", &format!("ExecStart={command}"));
    let package = kind.map_or("native", Kind::slug);
    Some(format!(
        "# Coldplate before login\n# Package {package}\n{}",
        body.trim_end()
    ))
}

fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

pub fn run(action: Action) -> Result<String, Error> {
    let kind = Kind::own();
    let mut command = if kind == Some(Kind::Flatpak) {
        let mut host = Command::new("flatpak-spawn");
        host.args(["--host", "sh"]);
        host
    } else {
        Command::new("sh")
    };
    command.args(["-c", SETUP, "coldplate-start"]);
    let path = match kind {
        Some(Kind::AppImage) => std::env::var_os("APPIMAGE").unwrap_or_default().into(),
        None => beside(),
        Some(Kind::Flatpak) => Default::default(),
    };
    match action {
        Action::Package => {
            command.arg("package");
        }
        Action::Check => {
            command.args(["status", "", &unit(kind, &path).unwrap_or_default()]);
        }
        Action::Enable => {
            if ["COLDPLATE_FOLDER", "COLDPLATE_SOCKET"]
                .iter()
                .any(|name| std::env::var_os(name).is_some())
            {
                return Err(Error::Failed(String::new()));
            }
            let text = unit(kind, &path).ok_or(Error::Folder)?;
            if kind != Some(Kind::Flatpak) && !executable(&path) {
                return Err(Error::Folder);
            }
            command.args(["enable", ACCESS, &text, &reason(START)]);
        }
        Action::Disable { keep_linger } => {
            let mode = if keep_linger { "keep" } else { "disable" };
            command.args([mode, ACCESS, "", &reason(REMOVE)]);
        }
    }
    let output = command
        .output()
        .map_err(|error| Error::Failed(error.to_string()))?;
    if matches!(action, Action::Enable) && output.status.code() == Some(78) {
        return Err(Error::Folder);
    }
    outcome(&output).map_err(|error| match error {
        Refused::NotAllowed => Error::NotAllowed,
        Refused::Failed(reason) => Error::Failed(reason),
        Refused::NoPkexec => Error::Failed(String::new()),
    })?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_start_the_daemon_from_the_selected_package() {
        let flatpak = unit(Some(Kind::Flatpak), Path::new("")).unwrap();
        assert!(flatpak.contains("# Package flatpak\n"));
        assert!(flatpak.contains("Type=simple"));
        assert!(flatpak.contains(
            "ExecStart=flatpak run --command=coldplated io.github.sknowledge1.Coldplate run"
        ));
        for option in ["Restart", "WatchdogSec", "NotifyAccess"] {
            assert!(!flatpak.contains(option));
        }
        let native = unit(None, Path::new("/opt/Coldplate/coldplated")).unwrap();
        assert!(native.contains("ExecStart=:/usr/bin/env -- \"/opt/Coldplate/coldplated\" run"));
        assert!(native.contains("WatchdogSec=90"));
        let image = unit(
            Some(Kind::AppImage),
            Path::new(r#"/home/Mike's apps/"A"\100% $test.AppImage"#),
        )
        .unwrap();
        assert!(image.contains("# Package appimage\n"));
        assert!(image.contains(r#"ExecStart=:/usr/bin/env -- "/home/Mike's apps/\"A\"\\100%% $test.AppImage" coldplated run"#));
        for path in ["relative", "/tmp/name=value", "/tmp/file\nExecStart=/other"] {
            assert!(unit(Some(Kind::AppImage), Path::new(path)).is_none());
        }
    }

    #[test]
    fn prompt_refusal_is_distinct_from_a_missing_program() {
        use std::os::unix::process::ExitStatusExt as _;
        let refused = |code, message: &str| {
            matches!(
                outcome(&std::process::Output {
                    status: std::process::ExitStatus::from_raw(code << 8),
                    stdout: Vec::new(),
                    stderr: message.as_bytes().to_vec(),
                }),
                Err(Refused::NotAllowed)
            )
        };
        assert!(refused(126, "Request dismissed"));
        assert!(refused(127, "Not authorized"));
        assert!(!refused(127, "pkexec: command not found"));
    }

    #[test]
    fn setup_checks_ownership_preserves_linger_and_can_be_undone() {
        let isolated = |script: &str| script.replace("/etc/udev/rules.d", "$HOME/rules");
        let output = Command::new("sh")
            .args([
                "-eu",
                "-c",
                include_str!("boot-test.sh"),
                "test",
                &isolated(SETUP),
                &isolated(ACCESS),
                &unit(None, Path::new("/opt/coldplated")).unwrap(),
            ])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
