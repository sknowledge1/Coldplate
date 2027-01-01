use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use coldplate_device::{hidraw, usbfs};
use coldplate_ipc::package::Kind;
use coldplate_ipc::telemetry::{Due, HOST, enabled};
use coldplate_proto::devices::{self, USB_VENDOR_ID};
use serde::Serialize;
use zbus::OwnedVariant;
use zbus::block_on;
use zbus::proxy::MethodFlags;
use zbus::{Connection, Proxy};

pub const THREAD: &str = "telemetry";
const UNKNOWN: &str = "unknown";

pub fn start(stop: Arc<AtomicBool>, schedule: PathBuf) {
    if HOST.is_empty() {
        return;
    }
    let _ = thread::Builder::new().name(THREAD.into()).spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            if let Ok(Some(due)) = Due::claim(&schedule) {
                send(due, &stop);
            }
            thread::sleep(Duration::from_secs(300));
        }
    });
}

fn send(due: Due, stop: &AtomicBool) {
    let Ok(body) = serde_json::to_vec(&Report::collect()) else {
        return;
    };
    let client: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("Coldplate")
        .build()
        .into();
    if !enabled().unwrap_or(false) || stop.load(Ordering::Relaxed) {
        return;
    }
    let result = client
        .post(format!("https://{HOST}/v1"))
        .header("Content-Type", "application/json")
        .send(body.as_slice());
    if result.is_ok_and(|response| matches!(response.status().as_u16(), 204 | 400 | 413 | 415)) {
        let _ = due.next_week();
    }
}

#[derive(Serialize)]
struct Report {
    models: BTreeSet<&'static str>,
    distro: String,
    distro_version: String,
    desktop: &'static str,
    desktop_version: String,
    kernel: String,
    coldplate: String,
    package: &'static str,
    session: &'static str,
}

impl Report {
    fn collect() -> Self {
        let kind = Kind::own();
        let release = if kind == Some(Kind::Flatpak) {
            fs::read_to_string("/run/host/os-release")
        } else {
            fs::read_to_string("/etc/os-release")
                .or_else(|_| fs::read_to_string("/usr/lib/os-release"))
        };
        let (distro, distro_version) = distribution(&release.unwrap_or_default());
        let desktop = desktop();
        let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        Self {
            models: models(),
            distro,
            distro_version,
            desktop,
            desktop_version: desktop_version(desktop),
            kernel: version(&kernel),
            coldplate: version(env!("CARGO_PKG_VERSION")),
            package: kind.map_or("other", Kind::slug),
            session: session(),
        }
    }
}

fn model(product: u16) -> &'static str {
    match product {
        devices::AQUADUCT_II_III
        | devices::AQUADUCT_IV_V
        | devices::TUBEMETER
        | coldplate_proto::ampinel::USB_PRODUCT_ID => "other",
        _ => devices::lookup(product).map_or("other", |known| known.name),
    }
}

fn models() -> BTreeSet<&'static str> {
    let mut names: BTreeSet<_> = usbfs::usb_devices(USB_VENDOR_ID)
        .map(|seen| seen.iter().map(|device| model(device.product_id)).collect())
        .unwrap_or_default();
    if names.is_empty() {
        if let Ok(seen) = hidraw::list(USB_VENDOR_ID) {
            names.extend(seen.iter().map(|device| model(device.product_id)));
        } else {
            names.insert(UNKNOWN);
        }
    }
    names
}

fn version(text: &str) -> String {
    let mut parts = Vec::new();
    for part in text
        .trim()
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .take(3)
    {
        if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        parts.push(part);
    }
    if parts.is_empty() {
        UNKNOWN.into()
    } else {
        parts.join(".")
    }
}

const DISTROS: &[&str] = &[
    "almalinux",
    "alpine",
    "arch",
    "archarm",
    "archcraft",
    "arcolinux",
    "artix",
    "aurora",
    "bazzite",
    "bluefin",
    "cachyos",
    "centos",
    "chimeraos",
    "debian",
    "elementary",
    "endeavouros",
    "fedora",
    "garuda",
    "gentoo",
    "kali",
    "linuxmint",
    "manjaro",
    "neon",
    "nixos",
    "nobara",
    "opensuse",
    "opensuse-leap",
    "opensuse-slowroll",
    "opensuse-tumbleweed",
    "pika",
    "pop",
    "rhel",
    "rocky",
    "solus",
    "steamos",
    "ubuntu",
    "void",
    "zorin",
];

fn distribution(release: &str) -> (String, String) {
    let field = |name: &str| {
        release
            .lines()
            .rev()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == name).then(|| value.trim().trim_matches(['"', '\'']))
            })
            .unwrap_or_default()
    };
    let id = field("ID").to_ascii_lowercase();
    if DISTROS.contains(&id.as_str()) {
        (id, version(field("VERSION_ID")))
    } else {
        (
            if id.is_empty() { UNKNOWN } else { "other" }.into(),
            UNKNOWN.into(),
        )
    }
}

fn session() -> &'static str {
    match env::var("XDG_SESSION_TYPE")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "wayland" => "wayland",
        "x11" => "x11",
        "" | "unspecified" if env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty()) => {
            "wayland"
        }
        "" | "unspecified" if env::var_os("DISPLAY").is_some_and(|s| !s.is_empty()) => "x11",
        _ => UNKNOWN,
    }
}

fn desktop() -> &'static str {
    let mut fallback = UNKNOWN;
    for key in [
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_SESSION",
    ] {
        let Ok(value) = env::var(key) else { continue };
        for item in value.split(':') {
            match item.trim().to_ascii_lowercase().as_str() {
                "kde" | "plasma" | "plasmawayland" | "plasmax11" => return "KDE Plasma",
                "gnome" | "gnome-classic" | "gnome-xorg" => return "GNOME",
                "x-cinnamon" | "cinnamon" => return "Cinnamon",
                "xfce" | "xfce4" => return "Xfce",
                "mate" => return "MATE",
                "lxqt" => return "LXQt",
                "lxde" => return "LXDE",
                "budgie" | "budgie-desktop" => return "Budgie",
                "cosmic" => return "COSMIC",
                "pantheon" => return "Pantheon",
                "hyprland" => return "Hyprland",
                "sway" => return "Sway",
                "i3" => return "i3",
                "niri" => return "niri",
                "" => {}
                _ => fallback = "other",
            }
        }
    }
    fallback
}

fn desktop_version(desktop: &str) -> String {
    let property = match desktop {
        "MATE" if Kind::own() != Some(Kind::Flatpak) => {
            let xml =
                fs::read_to_string("/usr/share/mate-about/mate-version.xml").unwrap_or_default();
            return mate_version(&xml);
        }
        "KDE Plasma" => (
            "org.kde.plasmashell",
            "/MainApplication",
            "org.qtproject.Qt.QCoreApplication",
            "applicationVersion",
        ),
        "GNOME" => (
            "org.gnome.Shell",
            "/org/gnome/Shell",
            "org.gnome.Shell",
            "ShellVersion",
        ),
        "Cinnamon" => (
            "org.Cinnamon",
            "/org/Cinnamon",
            "org.Cinnamon",
            "CinnamonVersion",
        ),
        _ => return UNKNOWN.into(),
    };
    let value = read_property(property).or_else(|| match desktop {
        "KDE Plasma" => env::var("KDE_SESSION_VERSION").ok(),
        _ => None,
    });
    version(value.as_deref().unwrap_or_default())
}

fn mate_version(xml: &str) -> String {
    let number = |tag: &str| {
        xml.split_once(tag)
            .and_then(|(_, rest)| rest.split_once('<'))
            .map_or("", |(part, _)| part.trim())
    };
    version(&["<platform>", "<minor>", "<micro>"].map(number).join("."))
}

fn read_property((name, path, interface, key): (&str, &str, &str, &str)) -> Option<String> {
    // call_with_flags waits for the raw reply without the connection's method
    // timeout. Bound the whole lookup, including the session bus handshake.
    let read = async {
        let connection = Connection::session().await.ok()?;
        let properties = Proxy::new(&connection, name, path, "org.freedesktop.DBus.Properties")
            .await
            .ok()?;
        let value: OwnedVariant = properties
            .call_with_flags("Get", MethodFlags::NO_AUTO_START, &(interface, key))
            .await
            .ok()??;
        String::try_from(value).ok()
    };
    block_on(futures_lite::future::or(read, async {
        async_io::Timer::after(Duration::from_secs(2)).await;
        None
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_takes_every_device_and_distribution() {
        let server = include_str!("../../../tools/telemetry/worker.js");
        let taken = |list: &str| -> BTreeSet<&'static str> {
            let (_, rest) = server
                .split_once(&format!("const {list} = new Set(["))
                .unwrap();
            rest.split_once(']')
                .unwrap()
                .0
                .split('"')
                .skip(1)
                .step_by(2)
                .collect()
        };
        let sent: BTreeSet<_> = (0..=u16::MAX).map(model).collect();
        assert!(sent.len() > 10);
        let missing: Vec<_> = sent.difference(&taken("models")).copied().collect();
        assert!(missing.is_empty(), "{missing:?}");
        for distro in DISTROS {
            assert!(taken("distros").contains(distro), "{distro}");
        }
    }
}
