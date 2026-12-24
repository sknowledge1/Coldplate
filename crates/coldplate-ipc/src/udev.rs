use std::env;
use std::ffi::OsString;

use crate::i18n::{tr, trf};
use crate::package::Kind;

pub const RULE: &str = include_str!("../../../packaging/udev/70-coldplate.rules");
pub const RULE_FILE: &str = "/etc/udev/rules.d/70-coldplate.rules";

pub fn commands() -> String {
    let rules: Vec<&str> = RULE
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .collect();
    format!(
        "sudo tee {RULE_FILE} >/dev/null <<'EOF'\n{}\nEOF\n\
         sudo udevadm control --reload-rules && sudo udevadm trigger",
        rules.join("\n")
    )
}

pub fn how_to_install() -> String {
    if Kind::own() == Some(Kind::Flatpak) {
        // i18n: the commands follow on the next lines; keep them as they are
        trf(
            "To install it, run these commands in a terminal outside the Flatpak:\n{0}",
            &[&commands()],
        )
    } else if let Some(appimage) = appimage() {
        run_appimage(&appimage)
    } else {
        how_to_install_by_hand()
    }
}

pub fn how_to_install_by_hand() -> String {
    // i18n: the commands follow on the next lines; keep them as they are
    trf(
        "To install it, run these commands in a terminal:\n{0}",
        &[&commands()],
    )
}

pub fn how_to_install_briefly() -> String {
    match appimage() {
        Some(appimage) => run_appimage(&appimage),
        // i18n: follows "Install the Coldplate udev rule, then try again."
        None => tr("Coldplate's README shows how to install it"),
    }
}

fn run_appimage(appimage: &OsString) -> String {
    // i18n: {0} is the AppImage's file; --install-udev-rule is an option, keep it as it is
    trf(
        "To install it, run {0} --install-udev-rule",
        &[&quoted(&appimage.to_string_lossy())],
    )
}

fn appimage() -> Option<OsString> {
    (Kind::own() == Some(Kind::AppImage))
        .then(|| env::var_os("APPIMAGE"))
        .flatten()
}

fn quoted(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%".contains(c))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}
