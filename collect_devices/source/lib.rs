#![deny(unsafe_code)]

use std::collections::BTreeMap;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

use coldplate_proto::devices;
use serde::Serialize;

#[cfg(target_os = "linux")]
#[path = "Linux/access.rs"]
mod access;
#[cfg(windows)]
#[path = "Windows/access.rs"]
mod access;
mod ask;
mod backup;
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "claiming a USB device and guarding it need calls the standard library lacks"
)]
#[path = "Linux/claim.rs"]
mod claim;
mod collect;
#[cfg(target_os = "linux")]
#[path = "Linux/comfort.rs"]
mod comfort;
mod copy;
mod demo;
mod families;
mod folder;
#[cfg(feature = "desktop")]
mod gui;
mod layout;
mod mask;
#[cfg(any(windows, test))]
#[path = "Windows/outline.rs"]
mod outline;
#[cfg(target_os = "linux")]
#[path = "Linux/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "Windows/windows.rs"]
mod platform;
#[cfg(any(windows, test))]
#[path = "Windows/rebuild.rs"]
mod rebuild;
#[cfg_attr(
    windows,
    expect(dead_code, reason = "only Linux tests devices by writing")
)]
mod record;
#[expect(dead_code, reason = "the window and the terminal follow")]
mod send;
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "the standard library neither handles signals nor empties the terminal's input"
)]
#[path = "Linux/signals.rs"]
mod signals;
mod terminal;
#[cfg(target_os = "linux")]
#[path = "Linux/testing.rs"]
mod testing;
#[cfg(target_os = "linux")]
mod trial;
#[cfg(feature = "desktop")]
pub use gui::window;

const ISSUE: &str = "https://github.com/sknowledge1/Coldplate/issues/68";
const LIMIT: usize = 60_000;

#[derive(clap::Args, Default)]
pub struct Options {
    #[arg(long, help = "Use made-up devices without opening hardware")]
    pub demo: bool,
    #[arg(
        long,
        help = "Listen together for 10 seconds by default (1 to 600)",
        value_parser = clap::value_parser!(u64).range(1..=600)
    )]
    seconds: Option<u64>,
    #[arg(
        long,
        help = "Include only the structure of an existing device backup",
        conflicts_with = "demo"
    )]
    backup: Option<PathBuf>,
    #[arg(skip)]
    wanted: Option<String>,
}

#[derive(Default, Clone, Serialize)]
struct Interface {
    number: Option<u8>,
    kind: &'static str,
    endpoints: Vec<&'static str>,
    descriptor: BTreeMap<String, usize>,
}

#[derive(Clone, Default, Serialize)]
struct Device {
    #[serde(skip)]
    key: String,
    id: char,
    product_id: u16,
    model: &'static str,
    power_before_open: Option<&'static str>,
    interfaces: Vec<Interface>,
    result: &'static str,
    observed: BTreeMap<String, usize>,
    firmware: Option<u16>,
    settings_bytes: Option<usize>,
    settings: Values,
    samples: Vec<Sample>,
    owner: BTreeMap<&'static str, &'static str>,
    observations: Vec<&'static str>,
}

type Values = BTreeMap<&'static str, Vec<Option<i32>>>;

#[derive(Clone, Default, Serialize)]
struct Sample {
    ms: u64,
    readings: Values,
    kernel: BTreeMap<String, i32>,
}

impl Device {
    fn new(product_id: u16) -> Self {
        Self {
            product_id,
            model: devices::lookup(product_id).map_or("Unknown model", |d| d.name),
            result: "inventory_only",
            ..Self::default()
        }
    }

    fn identify(&mut self, index: usize) {
        self.id = char::from(b'A' + index as u8);
        self.observations = vec!["usb.inventory"];
        if self.samples.is_empty() {
            return;
        }
        self.observations.push(match self.product_id {
            0xf00d => "quadro.readings",
            0xf011 => "octo.controllers",
            0xf012 => "highflow.readings",
            0xf001 => "aquaero.readings",
            0xf00e => "d5next.readings",
            0xf010 => "farbwerk360.readings",
            _ => "leakshield.state",
        });
        if self.settings.contains_key("pulses_per_litre") {
            self.observations.push(if self.product_id == 0xf00d {
                "quadro.flow.calibration"
            } else {
                "octo.flow.calibration"
            });
        }
        if !self.settings.is_empty() {
            self.observations.push("device.settings");
        }
    }
}

#[derive(Serialize)]
struct Report {
    schema: u8,
    collector: &'static str,
    example: bool,
    platform: &'static str,
    package: &'static str,
    vendor_id: u16,
    elapsed_ms: u64,
    event_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wanted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_aquabus: Option<[char; 2]>,
    devices: Vec<Device>,
    backup: Option<backup::Outline>,
}

impl Report {
    fn new(example: bool) -> Self {
        Self {
            schema: 1,
            collector: env!("CARGO_PKG_VERSION"),
            example,
            platform: std::env::consts::OS,
            package: if cfg!(windows) {
                "portable"
            } else if std::env::var_os("FLATPAK_ID").is_some() {
                "flatpak"
            } else if std::env::var_os("APPIMAGE").is_some() {
                "appimage"
            } else {
                "native"
            },
            vendor_id: devices::USB_VENDOR_ID,
            elapsed_ms: 0,
            event_ms: None,
            wanted: None,
            owner_aquabus: None,
            devices: vec![],
            backup: None,
        }
    }

    fn render(&mut self) -> io::Result<String> {
        let mut text = String::from("**Coldplate device report**");
        if self.example {
            text.push_str(" · EXAMPLE ONLY");
        }
        text.push_str(" · ");
        text.push_str(self.platform);
        text.push_str("\n\n");
        if let Some(page) = &self.wanted {
            text.push_str(&format!("**Page wanted:** {page}\n\n"));
        }
        for (index, d) in self.devices.iter_mut().enumerate() {
            d.identify(index);
            text.push_str(&format!("- {} · {}", d.id, d.model));
            if let Some(version) = d.firmware {
                text.push_str(&format!(" · firmware {version}"));
            }
            text.push_str(&format!(" · {}\n", d.result.replace('_', " ")));
        }
        if let Some([a, b]) = self.owner_aquabus {
            text.push_str(&format!(
                "- Owner confirmed an aquabus connection between {a} and {b}\n"
            ));
        }
        if self.backup.is_some() {
            text.push_str("- Backup structure included\n");
        }
        text.push_str("\n<details><summary>Technical details</summary>\n\n```json\n");
        let mut data = serde_json::to_string_pretty(&self)?;
        if data.len() + text.len() + 20 > LIMIT {
            data = serde_json::to_string(&self)?;
        }
        text.push_str(&data);
        text.push_str("\n```\n\n</details>\n");
        if text.len() > LIMIT {
            return Err(io::Error::other(
                "Too many devices for one comment. Select fewer devices in the window.",
            ));
        }
        Ok(text)
    }
}

fn restore_instead() {
    #[cfg(target_os = "linux")]
    if let Some(done) = claim::started_for_restore() {
        std::process::exit(i32::from(!done));
    }
}

pub fn print_report(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    restore_instead();
    let mut report = Report::new(options.demo);
    report.backup = options.backup.as_deref().map(backup::read).transpose()?;
    report.wanted.clone_from(&options.wanted);
    if platform::COPIES && io::stdin().is_terminal() && io::stdout().is_terminal() {
        let mut talk = terminal::Talk {
            input: io::stdin().lock(),
            output: io::stderr(),
            ended: false,
        };
        return talk.run(options, report, io::stdout());
    }
    let seconds = options.seconds.unwrap_or(10);
    eprintln!("Reading devices for up to {seconds} seconds. Nothing will be sent.");
    let mut run = collect::Run::start(collect::Plan {
        demo: options.demo,
        seconds,
        ..Default::default()
    });
    loop {
        if let Some(done) = run.poll() {
            report.devices = done.devices;
            report.elapsed_ms = run.elapsed();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    print(&mut report, &mut io::stdout().lock())
}

fn print(report: &mut Report, out: &mut impl Write) -> Result<(), Box<dyn std::error::Error>> {
    if report.devices.is_empty() && report.backup.is_none() {
        return Err(format!("No accessible USB devices. Check the connection and device permissions. You can also describe your device at {ISSUE}").into());
    }
    if report.devices.iter().any(|d| d.result == "access_denied") {
        eprintln!("Some readings were unavailable. Check USB access.");
    }
    out.write_all(report.render()?.as_bytes())?;
    if !report.example {
        eprintln!("Review this text before sharing it in a comment at {ISSUE}");
    }
    Ok(())
}

impl Options {
    pub fn new(demo: bool) -> Self {
        Self {
            demo,
            ..Default::default()
        }
    }

    pub fn wanting(self, wanted: Option<String>) -> Self {
        Self { wanted, ..self }
    }
}
