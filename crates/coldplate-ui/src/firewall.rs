use std::collections::HashMap;
use std::fs;
use std::io;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use coldplate_ipc::access::{self, Refused};
use zbus::block_on;
use zbus::fdo::DBusProxy;
use zbus::proxy::MethodFlags;
use zbus::{Connection, Proxy};
use zbus::{OwnedObjectPath, OwnedVariant};

const NAME: &str = "org.fedoraproject.FirewallD1";
const PATH: &str = "/org/fedoraproject/FirewallD1";
const ZONES: &str = "org.fedoraproject.FirewallD1.zone";
const CONFIG_PATH: &str = "/org/fedoraproject/FirewallD1/config";
const CONFIG: &str = "org.fedoraproject.FirewallD1.config";
const CONFIG_ZONE: &str = "org.fedoraproject.FirewallD1.config.zone";
const ROUTES: &str = "/proc/net/route";
const UFW: &str = "/etc/ufw/ufw.conf";

static UFW_OPENED: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Firewall {
    Unknown,
    Open,
    Zone(String),
    Ufw,
}

pub fn ufw_command(port: u16) -> String {
    format!("sudo ufw allow {port}/tcp")
}

fn way_out(routes: &str) -> Option<String> {
    routes
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let metric = fields.get(6)?.parse::<u32>().ok()?;
            (*fields.get(1)? == "00000000").then(|| (metric, fields[0].to_string()))
        })
        .min()
        .map(|(_, interface)| interface)
}

pub fn lets_in(ports: &[Vec<String>], port: u16) -> bool {
    ports.iter().any(|entry| {
        let [range, protocol] = entry.as_slice() else {
            return false;
        };
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let within = matches!(
            (first.trim().parse::<u16>(), last.trim().parse::<u16>()),
            (Ok(first), Ok(last)) if (first..=last).contains(&port)
        );
        protocol == "tcp" && within
    })
}

async fn zone(connection: &Connection) -> zbus::Result<Option<String>> {
    if !DBusProxy::new(connection)
        .await?
        .name_has_owner(NAME.try_into()?)
        .await?
    {
        return Ok(None);
    }
    let zones = Proxy::new(connection, NAME, PATH, ZONES).await?;
    let interface = fs::read_to_string(ROUTES)
        .ok()
        .and_then(|routes| way_out(&routes));
    let mut zone = match interface {
        Some(interface) => {
            zones
                .call::<_, _, String>("getZoneOfInterface", &(interface,))
                .await?
        }
        None => String::new(),
    };
    if zone.is_empty() {
        zone = Proxy::new(connection, NAME, PATH, NAME)
            .await?
            .call("getDefaultZone", &())
            .await?;
    }
    Ok(Some(zone))
}

async fn zone_state(port: u16) -> zbus::Result<Option<Firewall>> {
    let connection = Connection::system().await?;
    let Some(zone) = zone(&connection).await? else {
        return Ok(None);
    };
    let zones = Proxy::new(&connection, NAME, PATH, ZONES).await?;
    let mut settings: HashMap<String, OwnedVariant> =
        zones.call("getZoneSettings2", &(zone.as_str(),)).await?;
    let target = settings
        .remove("target")
        .and_then(|target| String::try_from(target).ok());
    let ports: Vec<Vec<String>> = zones.call("getPorts", &(zone.as_str(),)).await?;
    let open = target.as_deref() == Some("ACCEPT") || lets_in(&ports, port);
    Ok(Some(if open {
        Firewall::Open
    } else {
        Firewall::Zone(zone)
    }))
}

fn ufw_on() -> bool {
    fs::read_to_string(UFW).is_ok_and(|settings| {
        settings
            .lines()
            .any(|line| line.trim().eq_ignore_ascii_case("ENABLED=yes"))
    })
}

pub fn look(port: u16) -> Firewall {
    match block_on(zone_state(port)) {
        Ok(Some(found)) => found,
        Ok(None) | Err(_) if ufw_on() => {
            if UFW_OPENED.load(Ordering::Relaxed) == u32::from(port) {
                Firewall::Open
            } else {
                Firewall::Ufw
            }
        }
        Ok(None) | Err(_) => Firewall::Unknown,
    }
}

fn refusal(error: &zbus::Error) -> Refused {
    let said = error.to_string();
    if said.contains("NotAuthorized") || said.contains("NOT_AUTHORIZED") {
        Refused::NotAllowed
    } else {
        Refused::Failed(said)
    }
}

fn added(outcome: zbus::Result<()>) -> Result<(), Refused> {
    match outcome {
        Err(error) if !error.to_string().contains("ALREADY_ENABLED") => Err(refusal(&error)),
        _ => Ok(()),
    }
}

fn open_zone(zone: &str, port: u16) -> Result<(), Refused> {
    let asking = MethodFlags::ALLOW_INTERACTIVE_AUTH;
    let port = port.to_string();
    let kept = async {
        let connection = Connection::system().await?;
        let config = Proxy::new(&connection, NAME, CONFIG_PATH, CONFIG).await?;
        let path: OwnedObjectPath = config.call("getZoneByName", &(zone,)).await?;
        let kept = Proxy::new(&connection, NAME, path, CONFIG_ZONE).await?;
        kept.call_with_flags::<_, _, ()>("addPort", asking, &(port.as_str(), "tcp"))
            .await?;
        Ok(())
    };
    added(block_on(kept))?;
    let now = async {
        let connection = Connection::system().await?;
        let zones = Proxy::new(&connection, NAME, PATH, ZONES).await?;
        zones
            .call_with_flags::<_, _, String>("addPort", asking, &(zone, port.as_str(), "tcp", 0i32))
            .await?;
        Ok(())
    };
    added(block_on(now))
}

fn open_ufw(port: u16) -> Result<(), Refused> {
    let output = Command::new("pkexec")
        .args(["ufw", "allow", &format!("{port}/tcp")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Refused::NoPkexec,
            _ => Refused::Failed(error.to_string()),
        })?;
    access::outcome(&output)?;
    UFW_OPENED.store(u32::from(port), Ordering::Relaxed);
    Ok(())
}

pub fn open(port: u16) -> Result<(), Refused> {
    match look(port) {
        Firewall::Zone(zone) => open_zone(&zone, port),
        Firewall::Ufw => open_ufw(port),
        Firewall::Open | Firewall::Unknown => Ok(()),
    }
}
