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
