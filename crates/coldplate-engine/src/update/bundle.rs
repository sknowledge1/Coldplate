use std::path::{Path, PathBuf};
use std::process::Command;

use coldplate_ipc::APP_ID;
use coldplate_ipc::i18n::tr;
use semver::Version;

const BRANCH: &str = "master";

pub(super) fn installed() -> Option<Version> {
    let told = flatpak()
        .args(["run", "--user", "--command=coldplated"])
        .arg(format!("--branch={BRANCH}"))
        .args([APP_ID, "--version"])
        .output()
        .ok()?;
    let told = std::str::from_utf8(&told.stdout).ok()?;
    Version::parse(told.split_whitespace().last()?).ok()
}

fn flatpak() -> Command {
    let mut command = Command::new("flatpak-spawn");
    command.args(["--host", "flatpak"]);
    command
}

pub(super) fn download_path() -> Option<PathBuf> {
    if coldplate_ipc::sandbox::host_closed() {
        return None;
    }
    let info = std::fs::read_to_string("/.flatpak-info").ok()?;
    let running = info
        .lines()
        .find_map(|line| line.strip_prefix("app-path="))?;
    let location = flatpak()
        .args([
            "info",
            "--user",
            "--show-location",
            &format!("{APP_ID}//{BRANCH}"),
        ])
        .output()
        .ok()?;
    let installed = std::str::from_utf8(&location.stdout).ok()?.trim_end();
    let branch = Path::new(running).ancestors().nth(2)?;
    if !location.status.success() || Path::new(installed).parent() != Some(branch) {
        return None;
    }
    let cache = PathBuf::from(std::env::var_os("XDG_CACHE_HOME")?);
    cache
        .is_absolute()
        .then(|| cache.join("Coldplate-update.flatpak"))
}

pub(super) fn install(path: &Path) -> Result<(), String> {
    if download_path().as_deref() == Some(path)
        && flatpak()
            .args([
                "install",
                "--user",
                "--noninteractive",
                "--or-update",
                "--bundle",
            ])
            .arg(path)
            .status()
            .is_ok_and(|status| status.success())
    {
        Ok(())
    } else {
        Err(tr(
            "Could not update the Flatpak. Install the bundle from the release page.",
        ))
    }
}
