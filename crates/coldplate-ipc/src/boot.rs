use std::path::Path;
use std::process::Command;

use crate::package::Kind;
use crate::service_start::beside;

const ACCESS: &str = include_str!("boot-access.sh");
const SETUP: &str = include_str!("boot-unit.sh");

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
        if !path.is_absolute() || name.chars().any(char::is_control) {
            return None;
        }
        let name = name
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%");
        if kind == Some(Kind::AppImage) {
            format!(":\"{name}\" coldplated run")
        } else {
            format!(":\"{name}\" run")
        }
    };
    let body = template.replace("ExecStart=coldplated run", &format!("ExecStart={command}"));
    let package = kind.map_or("native", Kind::slug);
    Some(format!(
        "# Coldplate before login\n# Package {package}\n{}",
        body.trim_end()
    ))
}

pub fn run(action: Action) -> Result<String, String> {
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
                return Err(String::new());
            }
            let text = unit(kind, &path).ok_or_else(String::new)?;
            command.args(["enable", ACCESS, &text]);
        }
        Action::Disable { keep_linger } => {
            command.args([if keep_linger { "keep" } else { "disable" }, ACCESS]);
        }
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned())
    }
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
        assert!(native.contains("ExecStart=:\"/opt/Coldplate/coldplated\" run"));
        assert!(native.contains("WatchdogSec=90"));
        let image = unit(
            Some(Kind::AppImage),
            Path::new("/home/a/100% $test.AppImage"),
        )
        .unwrap();
        assert!(image.contains("# Package appimage\n"));
        assert!(image.contains("ExecStart=:\"/home/a/100%% $test.AppImage\" coldplated run"));
        for path in ["relative", "/tmp/file\nExecStart=/other"] {
            assert!(unit(Some(Kind::AppImage), Path::new(path)).is_none());
        }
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
