//! Cached SMART reports for Quick View. Never enable SMART, run a test or
//! request a disk refresh. UDisks owns the sampling schedule and permissions.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::time::Duration;

use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

mod ata;

const SERVICE: &str = "org.freedesktop.UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
type Properties = HashMap<String, OwnedValue>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;

#[derive(Default)]
pub struct Report {
    pub model: String,
    pub updated: u64,
    pub remaining: Option<u8>,
    pub reads: Option<u64>,
    pub writes: Option<u64>,
    pub celsius: Option<i32>,
    pub hours: Option<u64>,
    pub cycles: Option<u64>,
    pub unsafe_shutdowns: Option<u64>,
    pub warnings: Option<Vec<String>>,
}

fn number(values: &Properties, name: &str) -> Option<u64> {
    u64::try_from(values.get(name)?).ok()
}

fn temperature(kelvin: f64) -> Option<i32> {
    (kelvin > 0.0 && kelvin < 65535.0).then(|| (kelvin - 273.15).round() as i32)
}

impl Report {
    fn nvme(&mut self, props: &Properties, attributes: &Properties) {
        self.hours = number(props, "SmartPowerOnHours").filter(|&n| n != 0);
        self.celsius = props
            .get("SmartTemperature")
            .and_then(|v| u16::try_from(v).ok())
            .and_then(|k| temperature(f64::from(k)));
        self.warnings = props
            .get("SmartCriticalWarning")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<String>::try_from(v).ok());
        // Percentage Used can exceed 100. Spare capacity is a different quantity.
        self.remaining = attributes
            .get("percent_used")
            .and_then(|v| u8::try_from(v).ok())
            .map(|used| 100_u8.saturating_sub(used));
        // UDisks has already converted NVMe data units to bytes. Zero means unreported.
        self.reads = number(attributes, "total_data_read").filter(|&n| n != 0);
        self.writes = number(attributes, "total_data_written").filter(|&n| n != 0);
        self.cycles = number(attributes, "power_cycles");
        self.unsafe_shutdowns = number(attributes, "unsafe_shutdowns");
    }

    fn ata(&mut self, props: &Properties, attributes: Vec<ata::Attribute>) {
        self.hours = number(props, "SmartPowerOnSeconds")
            .filter(|&n| n != 0)
            .map(|s| s / 3600);
        self.celsius = props
            .get("SmartTemperature")
            .and_then(|v| f64::try_from(v).ok())
            .and_then(temperature);
        self.warnings = props
            .get("SmartFailing")
            .and_then(|v| bool::try_from(v).ok())
            .map(|failing| {
                if failing {
                    vec!["failing".into()]
                } else {
                    Vec::new()
                }
            });
        ata::apply(self, attributes);
    }
}

/// The key is the kernel block name. Identical models can have very different wear.
pub fn drives() -> zbus::Result<BTreeMap<String, Report>> {
    let bus = Builder::system()?
        .method_timeout(Duration::from_secs(3))
        .build()?;
    let objects: Objects = bus
        .call_method(
            Some(SERVICE),
            "/org/freedesktop/UDisks2",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )?
        .body()
        .deserialize()?;
    let mut reports = BTreeMap::new();
    let mut seen = HashSet::new();
    // Sort namespaces as in host::drive_on. One report per physical controller.
    let mut blocks: Vec<_> = objects
        .iter()
        .filter(|(_, o)| {
            o.contains_key(BLOCK) && !o.contains_key("org.freedesktop.UDisks2.Partition")
        })
        .collect();
    blocks.sort_by_key(|(path, _)| path.as_str());
    for (path, block) in blocks {
        let Some(name) = path
            .as_str()
            .strip_prefix("/org/freedesktop/UDisks2/block_devices/")
        else {
            continue;
        };
        let Some(drive) = block[BLOCK]
            .get("Drive")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| OwnedObjectPath::try_from(v).ok())
        else {
            continue;
        };
        let Some((drive, interfaces)) = objects.get_key_value(&drive) else {
            continue;
        };
        let (interface, props) = if let Some(props) = interfaces.get(NVME) {
            (NVME, props)
        } else if let Some(props) = interfaces.get(ATA) {
            (ATA, props)
        } else {
            continue;
        };
        if !seen.insert(drive) {
            continue;
        }
        let model =
            fs::read_to_string(format!("/sys/class/block/{name}/device/model")).unwrap_or_default();
        let model = if model.trim().is_empty() {
            interfaces
                .get("org.freedesktop.UDisks2.Drive")
                .and_then(|p| p.get("Model"))
                .and_then(|v| <&str>::try_from(v).ok())
                .unwrap_or(name)
                .trim()
        } else {
            model.trim()
        };
        let mut report = Report {
            model: if model.is_empty() {
                name.into()
            } else {
                model.into()
            },
            updated: number(props, "SmartUpdated").unwrap_or_default(),
            ..Report::default()
        };
        if interface == ATA
            && props
                .get("SmartEnabled")
                .and_then(|v| bool::try_from(v).ok())
                != Some(true)
        {
            report.updated = 0;
        }
        if report.updated != 0 {
            let reply = bus
                .call_method(
                    Some(SERVICE),
                    drive.as_str(),
                    Some(interface),
                    "SmartGetAttributes",
                    &(HashMap::from([(
                        "auth.no_user_interaction",
                        zbus::zvariant::Value::from(true),
                    )]),),
                )
                .ok();
            if interface == NVME {
                report.nvme(
                    props,
                    &reply
                        .and_then(|r| r.body().deserialize().ok())
                        .unwrap_or_default(),
                );
            } else {
                report.ata(
                    props,
                    reply
                        .and_then(|r| r.body().deserialize().ok())
                        .unwrap_or_default(),
                );
            }
        }
        reports.insert(name.into(), report);
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A hard drive owner needs to see a failing status even if detailed counters are unavailable.
    #[test]
    fn ata_failure_and_time_do_not_depend_on_vendor_attributes() {
        let mut report = Report::default();
        report.ata(
            &Properties::from([
                ("SmartPowerOnSeconds".into(), 7_200_u64.into()),
                ("SmartTemperature".into(), 301.15_f64.into()),
                ("SmartFailing".into(), true.into()),
            ]),
            vec![],
        );
        assert_eq!(report.hours, Some(2));
        assert_eq!(report.celsius, Some(28));
        assert_eq!(report.warnings, Some(vec!["failing".into()]));
        assert_eq!(report.remaining, None);
    }

    // An SSD owner checks wear and host traffic even after the rated endurance is reached.
    #[test]
    fn nvme_bytes_and_wear() {
        let mut report = Report::default();
        let props = Properties::from([
            ("SmartPowerOnHours".into(), 1234_u64.into()),
            ("SmartTemperature".into(), 311_u16.into()),
        ]);
        for (used, left) in [(0_u8, 100), (13, 87), (100, 0), (112, 0)] {
            report.nvme(
                &props,
                &Properties::from([
                    ("percent_used".into(), used.into()),
                    ("total_data_read".into(), 0_u64.into()),
                    ("total_data_written".into(), 32_000_000_000_000_u64.into()),
                    ("unsafe_shutdowns".into(), 0_u64.into()),
                ]),
            );
            assert_eq!(report.remaining, Some(left));
            assert_eq!(report.writes, Some(32_000_000_000_000));
            assert_eq!(report.celsius, Some(38));
            assert_eq!(report.hours, Some(1234));
            assert_eq!(report.reads, None);
            assert_eq!(report.unsafe_shutdowns, Some(0));
            assert_eq!(report.warnings, None);
        }
    }
}
