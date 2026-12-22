use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

use crate::{Device, Interface, Sample, layout, platform};

pub(super) trait Reader: Send {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()>;
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, ()>;
    fn kernel(&self) -> BTreeMap<String, i32> {
        BTreeMap::new()
    }
}

pub(super) struct Target {
    pub device: Device,
    pub open: Box<dyn FnOnce() -> Result<Box<dyn Reader>, &'static str> + Send>,
}

pub(super) struct Run {
    start: Instant,
    seconds: u64,
    stop: Arc<AtomicBool>,
    updates: mpsc::Receiver<(usize, Device)>,
    devices: BTreeMap<usize, Device>,
    demo: bool,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Run {
    pub fn start(demo: bool, seconds: u64, retry: Option<String>) -> Self {
        let start = Instant::now();
        let (sender, updates) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        std::thread::spawn(move || {
            let targets = if demo {
                examples()
            } else {
                platform::discover()
            };
            for (index, target) in targets
                .into_iter()
                .filter(|t| retry.as_ref().is_none_or(|k| *k == t.device.key))
                .take(26)
                .enumerate()
            {
                if cancelled.load(Ordering::Relaxed) {
                    break;
                }
                let mut device = target.device;
                device.identify(index);
                device.result = "timeout";
                let _ = sender.send((index, device.clone()));
                let tx = sender.clone();
                let stop = cancelled.clone();
                std::thread::spawn(move || {
                    let result = sample(&mut device, target.open, start, seconds, demo, &stop);
                    device.result = result;
                    let _ = tx.send((index, device));
                });
            }
        });
        Self {
            start,
            seconds,
            stop,
            updates,
            devices: BTreeMap::new(),
            demo,
        }
    }

    pub fn elapsed(&self) -> u64 {
        if self.demo {
            return self.seconds * 1000;
        }
        self.start.elapsed().as_millis() as u64
    }

    #[cfg(feature = "desktop")]
    pub fn progress(&self) -> (f32, String) {
        let fraction =
            self.start.elapsed().as_secs_f32() / if self.demo { 0.75 } else { self.seconds as f32 };
        let names = self
            .devices
            .values()
            .map(|d| {
                format!(
                    "{} · {}{}",
                    d.id,
                    d.model,
                    if d.result == "timeout" { "…" } else { " ✓" }
                )
            })
            .collect::<Vec<_>>()
            .join("     ");
        (fraction.min(1.), names)
    }

    pub fn poll(&mut self) -> Option<Vec<Device>> {
        let limit = Duration::from_secs(self.seconds.max(10) + 15);
        loop {
            match self.updates.try_recv() {
                Ok((i, d)) => {
                    self.devices.insert(i, d);
                }
                Err(mpsc::TryRecvError::Empty) if self.start.elapsed() < limit => return None,
                Err(_) => {
                    self.stop.store(true, Ordering::Relaxed);
                    return Some(std::mem::take(&mut self.devices).into_values().collect());
                }
            }
        }
    }
}

fn sample(
    device: &mut Device,
    open: Box<dyn FnOnce() -> Result<Box<dyn Reader>, &'static str> + Send>,
    start: Instant,
    seconds: u64,
    demo: bool,
    stop: &AtomicBool,
) -> &'static str {
    let mut candidates = device
        .interfaces
        .iter()
        .filter_map(|i| Some((i, i.status_size(device.product_id)?)));
    let Some((interface, size)) = candidates.next() else {
        return match device.product_id {
            0xf003 | 0xf0b6 | 0xf0bd => "requires_request",
            _ if device.interfaces.iter().any(|i| i.kind == "denied") => "access_denied",
            _ => "inventory_only",
        };
    };
    if candidates.next().is_some() {
        return "ambiguous";
    }
    let request = layout::request(device.product_id);
    let allowed = request
        .filter(|(id, len)| interface.descriptor.get(&format!("feature_{id:02x}")) == Some(len));
    if stop.load(Ordering::Relaxed) {
        return "cancelled";
    }
    let mut reader = match open() {
        Ok(reader) => reader,
        Err(reason) => return reason,
    };
    let mut result = "no_status";
    let mut next_sample = 0;
    let mut count = 0;
    let mut last_alarm = None;
    while !stop.load(Ordering::Relaxed) && start.elapsed().as_secs() < seconds {
        let bytes = match reader.input() {
            Err(()) => return "disconnected",
            Ok(None) => continue,
            Ok(Some(bytes)) => bytes,
        };
        let Some(&id) = bytes.first() else {
            return "unexpected_layout";
        };
        let key = format!("input_{id:02x}");
        if device.observed.len() < 32 || device.observed.contains_key(&key) {
            let len = device.observed.entry(key).or_insert(bytes.len());
            if *len != bytes.len() {
                return "unexpected_layout";
            }
        }
        if id != 1 {
            continue;
        }
        if bytes.len() != size {
            return "unexpected_layout";
        }
        let Some(readings) = layout::decode(device, &bytes) else {
            return "unknown_firmware";
        };
        let ms = if demo {
            count * seconds * 300
        } else {
            start.elapsed().as_millis() as u64
        };
        let alarm = readings.get("alarms").and_then(|v| v[0]);
        if (ms >= next_sample || last_alarm != alarm) && device.samples.len() < 20 {
            let kernel = reader.kernel();
            device.samples.push(Sample {
                ms,
                readings,
                kernel,
            });
            next_sample = ms + (seconds * 1000 / 12).max(250);
            last_alarm = alarm;
        }
        if count == 0 {
            result = match allowed {
                None if request.is_some() => "settings_skipped",
                None => "readings",
                Some((id, len)) => {
                    if stop.load(Ordering::Relaxed) {
                        return "cancelled";
                    }
                    let Ok(data) = reader.feature(id, len) else {
                        return "settings_unavailable";
                    };
                    device.settings_bytes = Some(data.len());
                    if data.len() != len || data.first() != Some(&id) {
                        return "settings_unrecognised";
                    }
                    let Some(settings) = layout::settings(device.product_id, &data) else {
                        return "settings_unrecognised";
                    };
                    device.settings = settings;
                    "readings_and_settings"
                }
            };
        }
        count += 1;
        if demo && count == 3 {
            break;
        }
    }
    result
}

struct Example {
    product: u16,
}

impl Reader for Example {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        std::thread::sleep(Duration::from_millis(240));
        let mut data = vec![0; if self.product == 0xf00d { 220 } else { 327 }];
        data[0] = 1;
        data[3..7].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
        let (fw, flow, temp) = if self.product == 0xf00d {
            (1034u16, 0x6e, 0x34)
        } else {
            (1021, 0x7b, 0x3d)
        };
        data[13..15].copy_from_slice(&fw.to_be_bytes());
        data[flow..flow + 2].copy_from_slice(&1234u16.to_be_bytes());
        data[temp..temp + 2].copy_from_slice(&3125u16.to_be_bytes());
        Ok(Some(data))
    }
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, ()> {
        let mut data = vec![0; len];
        data[0] = id;
        data[2] = if self.product == 0xf00d { 3 } else { 2 };
        data[3] = 28;
        data[7] = 167;
        coldplate_proto::checksum::seal_report(&mut data);
        Ok(data)
    }
}

fn examples() -> Vec<Target> {
    [(0xf00d, 220, 961), (0xf011, 327, 1631)]
        .into_iter()
        .map(|(product, status, settings)| {
            let mut device = Device::new(product);
            device.key = format!("demo-{product}");
            device.interfaces.push(Interface {
                number: Some(1),
                kind: "vendor",
                endpoints: vec!["interrupt_in"],
                descriptor: BTreeMap::from([
                    ("input_01".into(), status),
                    ("feature_03".into(), settings),
                ]),
            });
            Target {
                device,
                open: Box::new(move || Ok(Box::new(Example { product }))),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Reports(Vec<u8>, Option<usize>);

    impl Reader for Reports {
        fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
            Ok(Some(self.0.clone()))
        }

        fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, ()> {
            assert_eq!((id, Some(len)), (3, self.1));
            let mut data = vec![0; len];
            data[0] = id;
            data[2] = if len == 809 { 1 } else { 2 };
            coldplate_proto::checksum::seal_report(&mut data);
            Ok(data)
        }
    }

    fn report(pid: u16, len: usize, fw: u16, settings: Option<usize>) -> Device {
        let mut device = Device::new(pid);
        let mut descriptor = BTreeMap::from([("input_01".into(), len)]);
        if let Some((_, size)) = layout::request(pid) {
            descriptor.insert("feature_03".into(), size);
        }
        device.interfaces.push(Interface {
            number: Some(1),
            kind: "vendor",
            descriptor,
            ..Default::default()
        });
        let mut status = vec![0; len];
        status[0] = 1;
        status[13..15].copy_from_slice(&fw.to_be_bytes());
        device.result = sample(
            &mut device,
            Box::new(move || Ok(Box::new(Reports(status, settings)))),
            Instant::now(),
            10,
            true,
            &AtomicBool::new(false),
        );
        device
    }

    #[test]
    fn octo_1020_includes_controller_settings() {
        let device = report(0xf011, 327, 1020, Some(1631));
        assert_eq!(device.result, "readings_and_settings");
        assert_eq!(device.settings["modes"].len(), 8);
    }

    #[test]
    fn longer_pump_and_pressure_reports_include_readings() {
        let pump = report(0xf00e, 162, 1019, Some(809));
        assert_eq!(pump.result, "readings_and_settings");
        assert_eq!(pump.samples[0].readings["rpm"].len(), 2);
        let shield = report(0xf014, 837, 1018, None);
        assert_eq!(shield.result, "readings");
        assert!(shield.samples[0].readings.contains_key("pressure_decimbar"));
    }

    #[test]
    fn unfamiliar_firmware_is_reported_without_requesting_settings() {
        for (pid, len) in [(0xf011, 327), (0xf00e, 162)] {
            let device = report(pid, len, 1100, None);
            assert_eq!(device.result, "unknown_firmware");
            assert_eq!(device.firmware, Some(1100));
            assert!(device.samples.is_empty());
        }
    }
}
