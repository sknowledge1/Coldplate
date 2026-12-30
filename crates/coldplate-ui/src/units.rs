//! The user's own systemd services and timers, only read.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};

fn systemctl(arguments: &[&str]) -> Option<String> {
    let mut command = if std::env::var_os("FLATPAK_ID").is_some() {
        let mut outside = Command::new("flatpak-spawn");
        outside.args(["--host", "systemctl"]);
        outside
    } else {
        Command::new("systemctl")
    };
    let output = command
        .args(["--user", "--no-pager"])
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Names and descriptions, sorted by name.
pub fn own() -> Vec<(String, String)> {
    let files = systemctl(&[
        "list-unit-files",
        "--no-legend",
        "--plain",
        "--type=service,timer",
    ])
    .unwrap_or_default();
    let names = startable(&files);
    if names.is_empty() {
        return Vec::new();
    }
    let mut show = vec!["show", "--property=Id", "--property=Description", "--"];
    show.extend(&names);
    let told = described(&systemctl(&show).unwrap_or_default());
    if told.is_empty() {
        return names
            .iter()
            .map(|name| ((*name).to_string(), String::new()))
            .collect();
    }
    told
}

/// A template needs a name after its @, and a masked unit never starts.
fn startable(files: &str) -> Vec<&str> {
    files
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (name, state) = (words.next()?, words.next()?);
            let fits = !name.contains("@.") && !name.starts_with('-');
            (fits && !state.starts_with("masked")).then_some(name)
        })
        .collect()
}

fn described(shown: &str) -> Vec<(String, String)> {
    let mut units = BTreeMap::new();
    for unit in shown.split("\n\n") {
        let of = |key: &str| {
            unit.lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        };
        if let Some(id) = of("Id") {
            let description = of("Description").filter(|text| *text != id);
            units.insert(id.to_string(), description.unwrap_or_default().to_string());
        }
    }
    units.into_iter().collect()
}
