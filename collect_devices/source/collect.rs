use std::collections::BTreeMap;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

use crate::copy::{self, Source, Tap};
use crate::record::{Fault, Recording};
use crate::{Device, Interface, Sample, demo, layout, platform};

pub(super) trait Reader: Send {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()>;
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault>;
    fn kernel(&self) -> BTreeMap<String, i32> {
        BTreeMap::new()
    }
}

impl Reader for Box<dyn Reader> {
    fn input(&mut self) -> Result<Option<Vec<u8>>, ()> {
        (**self).input()
    }

    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
        (**self).feature(id, len)
    }

    fn kernel(&self) -> BTreeMap<String, i32> {
        (**self).kernel()
    }
}

pub(super) struct Target {
    pub device: Device,
    pub open: Box<dyn FnOnce() -> Result<Box<dyn Reader>, &'static str> + Send>,
    pub copy: Option<Box<dyn FnOnce() -> Source + Send>>,
}

#[cfg_attr(
    not(feature = "desktop"),
    expect(dead_code, reason = "only the window reads pages")
)]
pub(super) type ReadPages = fn(
    recordings: &mut [Recording],
    stop: &AtomicBool,
    tell: &mut (dyn FnMut(String) + Send),
) -> Result<(), String>;

#[derive(Clone, Default)]
pub(super) struct Plan {
    pub demo: bool,
    pub seconds: u64,
    pub copy: bool,
    pub retry: Option<(String, u8)>,
}

enum Update {
    Found(usize),
    Device(usize, Device),
    Seen(usize, Recording),
    Done(usize, Device, Option<Box<Recording>>),
}

pub(super) struct Run {
    start: Instant,
    plan: Plan,
    stop: Arc<AtomicBool>,
    updates: mpsc::Receiver<Update>,
    found: Option<usize>,
    devices: BTreeMap<usize, Device>,
    seen: BTreeMap<usize, Recording>,
    copies: BTreeMap<usize, Recording>,
}

pub(super) struct Finished {
    pub devices: Vec<Device>,
    pub copies: Vec<Recording>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Run {
    pub fn start(plan: Plan) -> Self {
        let plan = Plan {
            seconds: if plan.copy {
                plan.seconds.max(copy::SECONDS)
            } else {
                plan.seconds
            },
            ..plan
        };
        let start = Instant::now();
        let (sender, updates) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let wanted = plan.clone();
        std::thread::spawn(move || {
            let targets = if wanted.demo {
                examples()
            } else {
                platform::discover()
            };
            let targets: Vec<_> = targets
                .into_iter()
                .filter(|t| {
                    wanted
                        .retry
                        .as_ref()
                        .is_none_or(|(key, _)| *key == t.device.key)
                })
                .take(26)
                .collect();
            let _ = sender.send(Update::Found(targets.len()));
            for (index, target) in targets.into_iter().enumerate() {
                if cancelled.load(Ordering::Relaxed) {
                    break;
                }
                let mut device = target.device;
                device.identify(index);
                device.result = "timeout";
                let _ = sender.send(Update::Device(index, device.clone()));
                let tx = sender.clone();
                let stop = cancelled.clone();
                let plan = wanted.clone();
                let place = plan
                    .retry
                    .as_ref()
                    .map_or(index as u8 + 1, |(_, place)| *place);
                let source = target.copy.filter(|_| plan.copy);
                std::thread::spawn(move || {
                    let seen = |recording: &Recording| {
                        let _ = tx.send(Update::Seen(index, recording.clone()));
                    };
                    let copied = read(
                        &mut device,
                        target.open,
                        source,
                        place,
                        start,
                        &plan,
                        &stop,
                        seen,
                    );
                    let _ = tx.send(Update::Done(index, device, copied.map(Box::new)));
                });
            }
        });
        Self {
            start,
            plan,
            stop,
            updates,
            found: None,
            devices: BTreeMap::new(),
            seen: BTreeMap::new(),
            copies: BTreeMap::new(),
        }
    }

    pub fn elapsed(&self) -> u64 {
        if self.plan.demo {
            return self.plan.seconds * 1000;
        }
        self.start.elapsed().as_millis() as u64
    }

    pub fn fraction(&self) -> f32 {
        let seconds = if self.plan.demo {
            0.75
        } else {
            self.plan.seconds as f32
        };
        (self.start.elapsed().as_secs_f32() / seconds).min(1.)
    }

    #[cfg(feature = "desktop")]
    pub fn progress(&self) -> (f32, String) {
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
        (self.fraction(), names)
    }

    pub fn found(&self) -> Option<usize> {
        self.found
    }

    pub fn seen(&self) -> Option<Vec<Recording>> {
        (self.found == Some(self.seen.len())).then(|| self.seen.values().cloned().collect())
    }

    pub fn poll(&mut self) -> Option<Finished> {
        let slack = if self.plan.copy { 90 } else { 15 };
        let limit = Duration::from_secs(self.plan.seconds.max(10) + slack);
        loop {
            match self.updates.try_recv() {
                Ok(Update::Found(count)) => self.found = Some(count),
                Ok(Update::Device(i, device)) => {
                    self.devices.insert(i, device);
                }
                Ok(Update::Seen(i, recording)) => {
                    self.seen.insert(i, recording);
                }
                Ok(Update::Done(i, device, copied)) => {
                    self.devices.insert(i, device);
                    if let Some(copied) = copied {
                        self.seen.entry(i).or_insert_with(|| (*copied).clone());
                        self.copies.insert(i, *copied);
                    }
                }
                Err(mpsc::TryRecvError::Empty) if self.start.elapsed() < limit => return None,
                Err(_) => {
                    self.stop.store(true, Ordering::Relaxed);
                    return Some(Finished {
                        devices: std::mem::take(&mut self.devices).into_values().collect(),
                        copies: std::mem::take(&mut self.copies).into_values().collect(),
                    });
                }
            }
        }
    }
}

type Open = Box<dyn FnOnce() -> Result<Box<dyn Reader>, &'static str> + Send>;

#[expect(
    clippy::too_many_arguments,
    reason = "one call, from the thread of a device"
)]
fn read(
    device: &mut Device,
    open: Open,
    source: Option<Box<dyn FnOnce() -> Source + Send>>,
    place: u8,
    start: Instant,
    plan: &Plan,
    stop: &AtomicBool,
    seen: impl Fn(&Recording) + Send,
) -> Option<Recording> {
    let source = source.map(|source| {
        let mut source = source();
        source.recording.key.clone_from(&device.key);
        source.recording.place = place;
        source
    });
    let Some(Source { recording, reader }) = source else {
        device.result = sample(device, open, start, plan.seconds, plan.demo, stop);
        return None;
    };
    let Some(reader) = reader else {
        seen(&recording);
        device.result = sample(device, open, start, plan.seconds, plan.demo, stop);
        return Some(recording);
    };
    let mut tap = Tap::new(recording, reader, seen);
    let length = Duration::from_secs(plan.seconds);
    device.result = sample(
        device,
        || Ok(&mut tap),
        start,
        plan.seconds,
        plan.demo,
        stop,
    );
    while !stop.load(Ordering::Relaxed) && tap.elapsed() < length {
        if (&mut tap).input().is_err() {
            tap.lost();
            break;
        }
    }
    (!stop.load(Ordering::Relaxed)).then(|| tap.finish(length + Duration::from_secs(30)))
}

fn sample<R: Reader>(
    device: &mut Device,
    open: impl FnOnce() -> Result<R, &'static str>,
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
    fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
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
        .zip(demo::recordings())
        .map(|((product, status, settings), recording)| {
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
                copy: Some(Box::new(move || Source {
                    recording,
                    reader: None,
                })),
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

        fn feature(&self, id: u8, len: usize) -> Result<Vec<u8>, Fault> {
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
            move || Ok(Reports(status, settings)),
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
