use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const INFO: &str = "/.flatpak-info";
const HOST: &str = "org.freedesktop.Flatpak";

pub fn host_closed() -> bool {
    static CLOSED: OnceLock<bool> = OnceLock::new();
    *CLOSED.get_or_init(|| {
        std::env::var_os("FLATPAK_ID").is_some()
            && std::fs::read_to_string(INFO).is_ok_and(|info| !reaches_host(&info))
    })
}

pub fn allow_folder(folder: &Path) -> String {
    let place = crate::folders::named_documents()
        .and_then(|documents| {
            let within = folder.strip_prefix(documents).ok()?;
            Some(format!("xdg-documents/{}", within.display()))
        })
        .unwrap_or_else(|| folder.display().to_string());
    format!(
        "flatpak override --user --filesystem={place}:create {}",
        crate::APP_ID
    )
}

pub fn folder_open(folder: &Path) -> bool {
    static TEXT: OnceLock<Option<String>> = OnceLock::new();
    if std::env::var_os("FLATPAK_ID").is_none() {
        return true;
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return false;
    };
    TEXT.get_or_init(|| std::fs::read_to_string(INFO).ok())
        .as_deref()
        .is_some_and(|info| {
            reaches_folder(
                info,
                folder,
                &home,
                crate::folders::named_documents().as_deref(),
            )
        })
}

fn reaches_folder(info: &str, folder: &Path, home: &Path, documents: Option<&Path>) -> bool {
    let mut section = "";
    let mut closest: Option<(usize, bool)> = None;
    for line in info.lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if section != "Context" || key.trim() != "filesystems" {
            continue;
        }
        for entry in value.split(';').map(str::trim) {
            let (entry, denied) = match entry.strip_prefix('!') {
                Some(rest) => (rest, true),
                None => (entry, false),
            };
            let (place, mode) = entry
                .rsplit_once(':')
                .filter(|(_, mode)| matches!(*mode, "ro" | "rw" | "create" | "reset"))
                .unwrap_or((entry, "rw"));
            let path = match place {
                "host" => PathBuf::from("/"),
                "home" | "~" => home.to_path_buf(),
                _ => {
                    if let Some(rest) = place.strip_prefix("~/") {
                        home.join(rest)
                    } else if let (Some(rest), Some(documents)) =
                        (place.strip_prefix("xdg-documents"), documents)
                        && (rest.is_empty() || rest.starts_with('/'))
                    {
                        documents.join(rest.trim_start_matches('/'))
                    } else if place.starts_with('/') {
                        PathBuf::from(place)
                    } else {
                        continue;
                    }
                }
            };
            if !folder.starts_with(&path) {
                continue;
            }
            let depth = path.components().count();
            if closest.is_none_or(|(known, _)| depth >= known) {
                closest = Some((depth, !denied && matches!(mode, "rw" | "create")));
            }
        }
    }
    closest.is_some_and(|(_, open)| open)
}

fn reaches_host(info: &str) -> bool {
    let mut section = "";
    for line in info.lines().map(str::trim) {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let reaches = match section {
            "Context" => key == "sockets" && value.split(';').any(|socket| socket == "session-bus"),
            "Session Bus Policy" => covers(key) && matches!(value, "talk" | "own"),
            _ => false,
        };
        if reaches {
            return true;
        }
    }
    false
}

fn covers(name: &str) -> bool {
    match name.strip_suffix(".*") {
        Some(prefix) => HOST
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('.')),
        None => name == HOST,
    }
}
