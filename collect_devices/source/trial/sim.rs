use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use coldplate_proto::aquastream_xt::SECONDARY_REPORT;
use coldplate_proto::checksum::report_checksum_is_valid;
use coldplate_proto::octo::SAVE_REPORT;

use super::{
    AQUAERO, AQUASTREAM_XT, BOOST, CONTROL, D5_NEXT, FALLBACK, FARBWERK_360, FLAGS, FULL, GAINS,
    HIGH_FLOW, HOLD, LEAKSHIELD, MAXIMUM, MINIMUM, MISSING, MODE, NO_SOURCE, OCTO, POINTS, POWERS,
    PRESET, QUADRO, SOURCE, STARTUP, TARGET, VISION, WARMTHS, board, forms, put, seal, word,
};
use crate::record::{Fault, Link, Time, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Load {
    Fan,
    Pump,
    Stuck,
    Weak,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    Hang,
    Gone,
    Refuse,
    PowerCut,
}

#[derive(Clone, Copy, Debug, Default)]
struct Spin {
    power: u16,
    rpm: u16,
    runs: bool,
    pushed: u8,
    sum: i64,
}

#[derive(Clone, Debug)]
pub(super) struct Device {
    pub product: u16,
    pub firmware: u16,
    pub serial: (u16, u16),
    pub settings: Vec<u8>,
    pub names: Vec<u8>,
    pub saved: (Vec<u8>, Vec<u8>),
    pub overrides: [[i16; 3]; 10],
    pub loads: Vec<Load>,
    pub warm: i32,
    pub flow: u16,
    pub flows_from: u16,
    dry: bool,
    pub pressure: i16,
    pub alarm: u16,
    pub expires: Duration,
    pub starts: u32,
    pub trouble: Option<Trouble>,
    pub least: Vec<u16>,
    fed: [(i16, u8, Duration); 16],
    spins: Vec<Spin>,
    names_open: bool,
    next: Duration,
    queue: VecDeque<Vec<u8>>,
}

pub(super) fn settings(product: u16) -> Vec<u8> {
    let len = match product {
        AQUASTREAM_XT => 66,
        _ => forms(product).and_then(|f| f.settings).map_or(0, |s| s.1),
    };
    let mut report = vec![0; len];
    if len == 0 {
        return report;
    }
    report[0] = forms(product).and_then(|f| f.settings).map_or(3, |s| s.0);
    report[2] = match product {
        OCTO => 2,
        QUADRO | D5_NEXT => 3,
        _ => 1,
    };
    if let Some(board) = board(product) {
        for out in board.outs {
            report[out.setup + FLAGS] = HOLD;
            put(&mut report, out.setup + MINIMUM, 2_000);
            put(&mut report, out.setup + MAXIMUM, 9_000);
            put(&mut report, out.setup + FALLBACK, 5_000);
            put(&mut report, out.setup + 7, 2_000);
            report[out.control + MODE] = 2;
            put(&mut report, out.control + PRESET, 4_000);
            put(&mut report, out.control + SOURCE, 0);
            put(&mut report, out.control + TARGET, 3_500);
            put(&mut report, out.control + 17, 1);
            put(&mut report, out.control + STARTUP, 2_000);
            for i in 0..POINTS {
                put(
                    &mut report,
                    out.control + WARMTHS + 2 * i,
                    2_000 + 200 * i as u16,
                );
                put(
                    &mut report,
                    out.control + POWERS + 2 * i,
                    3_000 + 400 * i as u16,
                );
            }
        }
        let (first, count) = board.lights;
        for n in 0..count {
            put(&mut report, first + 70 * n + 6, NO_SOURCE);
        }
    }
    match product {
        D5_NEXT => report[0xED] = 200,
        HIGH_FLOW => {
            put(&mut report, 0x29E, 300);
            put(&mut report, 0x2A0, 4_000);
        }
        FARBWERK_360 => report[0x10] = 200,
        AQUASTREAM_XT => {
            report[0x1A] = 1;
            report[0x1B] = 60;
        }
        AQUAERO => {
            put(&mut report, 1, 1_200);
            for n in 0..12 {
                let block = 0x20C + 20 * n;
                put(&mut report, block + 6, FULL);
                put(
                    &mut report,
                    block + 0x10,
                    if n < 4 { 0x5C + n as u16 } else { NO_SOURCE },
                );
                report[block + 0x0F] = 2;
            }
            for n in 0..32 {
                put(&mut report, 0x55C + 2 * n, 5_000);
            }
            for n in 0..8 {
                put(&mut report, 0x59C + 16 * n, NO_SOURCE);
            }
            for n in 0..16 {
                put(&mut report, 0x4FC + 6 * n, NO_SOURCE);
            }
            for n in 0..4 {
                put(&mut report, 0x61C + 68 * n, NO_SOURCE);
                for k in 0..3 {
                    put(&mut report, 0x15B + 7 * n + 2 * k, NO_SOURCE);
                }
            }
        }
        _ => {}
    }
    seal(product, &mut report);
    report
}

fn names(product: u16) -> Vec<u8> {
    let Some((id, len)) = forms(product).and_then(|f| f.names) else {
        return Vec::new();
    };
    let mut report = vec![0; len];
    report[0] = id;
    report[2] = 3;
    for n in 0..4 {
        let at = 3 + 24 * n;
        report[at..at + 6].copy_from_slice(format!("Name {n}").as_bytes());
    }
    seal(product, &mut report);
    report
}

impl Device {
    pub fn new(product: u16, firmware: u16) -> Self {
        let loads = match product {
            OCTO => vec![
                Load::Fan,
                Load::Fan,
                Load::Fan,
                Load::Fan,
                Load::Fan,
                Load::Fan,
                Load::Pump,
                Load::Nothing,
            ],
            QUADRO | AQUAERO => vec![Load::Fan, Load::Fan, Load::Pump, Load::Nothing],
            D5_NEXT => vec![Load::Fan, Load::Pump],
            AQUASTREAM_XT => vec![Load::Fan],
            _ => Vec::new(),
        };
        let (settings, names) = (settings(product), names(product));
        Self {
            product,
            firmware,
            serial: (1_234, 56_789),
            saved: (settings.clone(), names.clone()),
            settings,
            names,
            overrides: [[0, 0, 1_000]; 10],
            spins: vec![
                Spin {
                    runs: true,
                    ..Spin::default()
                };
                loads.len()
            ],
            least: vec![u16::MAX; loads.len()],
            loads,
            warm: 3_000,
            flow: 0,
            flows_from: 0,
            dry: false,
            pressure: 0,
            alarm: 0,
            expires: Duration::from_secs(if product == QUADRO { 7 } else { 15 }),
            starts: 5,
            trouble: None,
            fed: [(MISSING, 0, Duration::ZERO); 16],
            names_open: false,
            next: Duration::ZERO,
            queue: VecDeque::new(),
        }
    }

    pub fn serial(&self) -> String {
        format!("{:05}-{:05}", self.serial.0, self.serial.1)
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Vec<u8>)) {
        change(&mut self.settings);
        seal(self.product, &mut self.settings);
        self.saved.0.clone_from(&self.settings);
    }

    pub fn power_cut(&mut self) {
        (self.settings, self.names) = self.saved.clone();
        if self.names_open && self.product == OCTO {
            self.names[3..1_011].fill(0);
            self.names[3..11].copy_from_slice(b"Sensor 1");
            seal(self.product, &mut self.names);
            self.saved.1.clone_from(&self.names);
        }
        self.names_open = false;
        self.overrides = [[0, 0, 1_000]; 10];
        self.fed = [(MISSING, 0, Duration::ZERO); 16];
        self.starts += 1;
        self.queue.clear();
        self.trouble = None;
    }

    fn source(&self, source: u16, now: Duration) -> Option<i32> {
        if source == 0 {
            return Some(self.warm);
        }
        let (value, _, until) = *self.fed.get(usize::from(source).checked_sub(5)?)?;
        (value != MISSING && now < until).then_some(value.into())
    }

    fn demand(&self, n: usize, now: Duration, spin: &mut Spin) -> u16 {
        let Some(board) = board(self.product) else {
            return self.simple(n);
        };
        let out = board.outs[n];
        let setup = &self.settings[out.setup..];
        let control = &self.settings[out.control..out.control + CONTROL];
        let [input, output, scale] = self.overrides[n].map(i32::from);
        let limit = |v: i32| (v.clamp(0, 10_000) * scale / 1_000).clamp(0, 10_000) as u16;
        let mode = control[MODE];
        if mode == 0 {
            return limit(i32::from(word(control, PRESET)) + input + output);
        }
        if mode >= 3 {
            return self.spins[usize::from(mode) - 3].power;
        }
        let Some(value) = self.source(word(control, SOURCE), now) else {
            return word(setup, FALLBACK);
        };
        let value = value + input;
        let part = if mode == 1 {
            let e = i64::from(value) - i64::from(word(control, TARGET) as i16);
            let [p, i, _] = [0, 2, 4].map(|k| i64::from(word(control, GAINS + k)));
            spin.sum = (spin.sum + i * e * 40 / 131_072).clamp(0, 10_000);
            (p * e / 256 + spin.sum).clamp(0, 10_000) as i32
        } else {
            let at = |i: usize| {
                (
                    i32::from(word(control, WARMTHS + 2 * i) as i16),
                    i32::from(word(control, POWERS + 2 * i)),
                )
            };
            let next = (0..POINTS).find(|&i| at(i).0 >= value);
            let part = match next {
                Some(0) => at(0).1,
                None => at(POINTS - 1).1,
                Some(i) => {
                    let ((t0, p0), (t1, p1)) = (at(i - 1), at(i));
                    p0 + (p1 - p0) * (value - t0) / (t1 - t0)
                }
            };
            if part == 0 {
                spin.runs = false;
            } else if value >= i32::from(word(control, STARTUP) as i16) {
                spin.runs = true;
            }
            if spin.runs { part } else { 0 }
        };
        let (least, most) = (word(setup, MINIMUM).into(), i32::from(word(setup, MAXIMUM)));
        if part == 0 {
            let held = setup[FLAGS] & HOLD != 0;
            return limit(if held { least } else { 0 } + output);
        }
        limit(least + part * (most - least) / 10_000 + output)
    }

    fn simple(&self, n: usize) -> u16 {
        if self.product == AQUASTREAM_XT {
            return (u32::from(self.settings[0x1B]) * 10_000 / 255) as u16;
        }
        let block = 0x20C + 20 * n;
        let id = word(&self.settings, block + 0x10);
        let part = if (0x5C..0x7C).contains(&id) {
            word(&self.settings, 0x55C + 2 * usize::from(id - 0x5C))
        } else {
            FULL
        };
        let (least, most) = (
            word(&self.settings, block + 4),
            word(&self.settings, block + 6),
        );
        least + (u32::from(part) * u32::from(most - least) / 10_000) as u16
    }

    fn turn(&mut self, now: Duration) {
        for n in 0..self.loads.len() {
            let mut spin = self.spins[n];
            let mut power = self.demand(n, now, &mut spin);
            let boost = board(self.product)
                .is_some_and(|b| self.settings[b.outs[n].setup + FLAGS] & BOOST != 0);
            if boost && power > 0 && spin.rpm == 0 {
                power = FULL;
            }
            spin.power = power;
            let share = u32::from(power);
            spin.rpm = match self.loads[n] {
                Load::Fan if share < 800 => 0,
                Load::Fan => (share / 5) as u16,
                Load::Pump if share == 0 => 0,
                Load::Pump => (800 + share * 2 / 5) as u16,
                Load::Stuck if spin.rpm == 0 || power == 0 => 0,
                Load::Stuck => (800 + share * 2 / 5) as u16,
                Load::Weak if spin.rpm == 0 && spin.pushed < 3 => 0,
                Load::Weak if share <= 2_000 => 0,
                Load::Weak => (800 + share * 2 / 5) as u16,
                Load::Nothing => 0,
            };
            spin.pushed = if power == FULL {
                spin.pushed.saturating_add(1)
            } else {
                0
            };
            self.spins[n] = spin;
            self.least[n] = self.least[n].min(power);
        }
    }

    fn slow(&self) -> bool {
        let mut loads = self.loads.iter().zip(&self.spins);
        loads.any(|(l, s)| *l == Load::Pump && s.power < self.flows_from)
    }

    fn status(&mut self, now: Duration) -> Vec<u8> {
        let len = match self.product {
            OCTO => 327,
            QUADRO => 220,
            D5_NEXT => 162,
            HIGH_FLOW => 164,
            LEAKSHIELD => 410,
            AQUAERO => 903,
            AQUASTREAM_XT => 66,
            _ => 200,
        };
        let mut r = vec![0; len];
        r[0] = 1;
        if self.product != AQUASTREAM_XT {
            let at = if self.product == AQUAERO { 7 } else { 3 };
            put(&mut r, at, self.serial.0);
            put(&mut r, at + 2, self.serial.1);
            put(&mut r, 0x0D, self.firmware);
        }
        put(&mut r, 0x1A, self.starts as u16);
        let warm = self.warm as u16;
        let pumps: u32 = self
            .loads
            .iter()
            .zip(&self.spins)
            .filter(|(l, _)| matches!(l, Load::Pump | Load::Stuck | Load::Weak))
            .map(|(_, s)| u32::from(s.rpm))
            .sum();
        let flow = if self.slow() {
            0
        } else {
            (u32::from(self.flow) * pumps / 4_800) as u16
        };
        if let Some(board) = board(self.product) {
            for (out, (spin, load)) in board.outs.iter().zip(self.spins.iter().zip(&self.loads)) {
                put(&mut r, out.status, spin.power);
                let current = if *load == Load::Fan {
                    spin.power / 50
                } else {
                    0
                };
                put(&mut r, out.status + 4, current);
                put(&mut r, out.status + 8, spin.rpm);
            }
            if let Some(sensors) = board.sensors {
                for (n, (value, unit, until)) in self.fed.into_iter().enumerate() {
                    let alive = now < until;
                    put(
                        &mut r,
                        sensors.values + 2 * n,
                        if alive { value } else { MISSING } as u16,
                    );
                    r[sensors.units + n] = if alive { unit } else { 0 };
                }
            }
        }
        match self.product {
            OCTO => {
                for (at, value) in [(0x3D, warm), (0x3F, 0x7FFF), (0x41, 0x7FFF), (0x43, 0x7FFF)] {
                    put(&mut r, at, value);
                }
                put(&mut r, 0x7B, flow);
                for (n, words) in self.overrides.iter().enumerate() {
                    for (k, value) in words.iter().enumerate() {
                        put(&mut r, 0xE5 + 8 * n + 2 * k, *value as u16);
                    }
                }
                put(&mut r, 0x137, self.alarm);
            }
            QUADRO => {
                for (at, value) in [(0x34, warm), (0x36, 0x7FFF), (0x38, 0x7FFF), (0x3A, 0x7FFF)] {
                    put(&mut r, at, value);
                }
                put(&mut r, 0x6E, flow);
            }
            D5_NEXT => {
                let shift = i32::from(word(&self.settings, 0x2D) as i16);
                put(&mut r, 0x57, (self.warm + shift) as u16);
                put(&mut r, 0x59, flow);
                put(&mut r, 0x8D, self.alarm);
            }
            HIGH_FLOW => {
                let flow = if self.dry { 0 } else { self.flow };
                put(&mut r, 0x51, flow);
                put(&mut r, 0x53, flow);
                put(&mut r, 0x55, warm);
                put(&mut r, 0x57, 0x7FFF);
            }
            LEAKSHIELD => {
                put(&mut r, 285, self.pressure as u16);
                put(&mut r, 291, -3_000i16 as u16);
                put(&mut r, 295, 1_000);
                put(&mut r, 265, 0x7FFF);
                put(&mut r, 287, 0x7FFF);
            }
            AQUAERO => {
                put(&mut r, 5, 1_200);
                put(&mut r, 0x0B, self.firmware);
                put(&mut r, 0x0F, 6_000);
                for at in (0x65..0x167).step_by(2) {
                    put(&mut r, at, 0x7FFF);
                }
                put(&mut r, 0x65, warm);
                for n in 0..12 {
                    let at = 0x167 + 12 * n;
                    let spin = self.spins.get(n).copied();
                    put(&mut r, at, spin.map_or(0xFFFF, |s| s.rpm));
                    put(&mut r, at + 2, spin.map_or(0, |s| s.power));
                }
            }
            AQUASTREAM_XT => {
                r[0] = 4;
                r[0x0D..0x0F].copy_from_slice(&0x7FFFu16.to_le_bytes());
                r[0x0F..0x11].copy_from_slice(&0x7FFFu16.to_le_bytes());
                r[0x11..0x13].copy_from_slice(&warm.to_le_bytes());
                r[0x1F] = self.settings[0x1B];
                r[0x32..0x34].copy_from_slice(&self.firmware.to_le_bytes());
                r[0x3A..0x3C].copy_from_slice(&self.serial.1.to_le_bytes());
            }
            FARBWERK_360 => {
                for n in 0..4 {
                    let shift = i32::from(word(&self.settings, 8 + 2 * n) as i16);
                    put(&mut r, 0x32 + 2 * n, (self.warm + shift) as u16);
                }
            }
            _ => {}
        }
        r
    }

    fn pass(&mut self, now: Duration) {
        if now < self.next {
            return;
        }
        self.next = now + Duration::from_millis(1_010);
        self.turn(now);
        if self.trouble.is_none_or(|t| t == Trouble::Refuse) && self.product != AQUASTREAM_XT {
            let status = self.status(now);
            self.queue.push_back(status);
            if self.queue.len() > 64 {
                self.queue.pop_front();
            }
        }
    }

    pub fn accept(&mut self, write: &Write) {
        _ = self.take(write, Duration::from_secs(100));
    }

    fn take(&mut self, write: &Write, now: Duration) -> Result<(), Fault> {
        let forms = forms(self.product).ok_or(Fault::Refused)?;
        let id = |known: Option<(u8, usize)>| known.map(|(id, _)| id);
        match write {
            Write::Feature(r) | Write::Output(r) if r[..] == SAVE_REPORT => {
                self.saved = (self.settings.clone(), self.names.clone());
                self.names_open = false;
            }
            Write::Feature(r) if forms.sealed && !report_checksum_is_valid(r) => {
                return Err(Fault::Refused);
            }
            Write::Feature(r) if r.first().copied() == id(forms.settings) => {
                self.settings.clone_from(r);
            }
            Write::Feature(r) if r.first().copied() == id(forms.names) => {
                self.names.clone_from(r);
                self.names_open = true;
            }
            Write::Bulk(r) if r[0] == 4 => {
                for n in 0..16 {
                    let value = word(r, 1 + 2 * n) as i16;
                    if value != MISSING {
                        self.fed[n] = (value, r[33 + n], now + self.expires);
                    }
                }
            }
            Write::Bulk(r) if r[0] == 0x0C => {
                for (n, one) in self.overrides.iter_mut().enumerate() {
                    *one = [1, 21, 41].map(|at| word(r, at + 2 * n) as i16);
                }
            }
            Write::Feature(r) if self.product == AQUASTREAM_XT && r[..] == SECONDARY_REPORT => {}
            Write::Output(r) if self.product == AQUAERO && r[0] == 7 => {}
            _ => return Err(Fault::Refused),
        }
        Ok(())
    }
}

pub(super) type Hook = Box<dyn FnMut(usize, &Device, &Write) -> Option<Trouble> + Send>;

pub(super) struct Inner {
    pub now: Duration,
    pub devices: Vec<Device>,
    pub hook: Option<Hook>,
}

#[derive(Clone)]
pub(super) struct World(Arc<Mutex<Inner>>);

impl World {
    pub fn new(devices: Vec<Device>) -> Self {
        let mut inner = Inner {
            now: Duration::from_secs(100),
            devices,
            hook: None,
        };
        let now = inner.now;
        for device in &mut inner.devices {
            device.next = Duration::ZERO;
            device.queue.clear();
            device.fed = [(MISSING, 0, Duration::ZERO); 16];
            device.turn(now);
        }
        Self(Arc::new(Mutex::new(inner)))
    }

    pub fn open(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap()
    }

    pub fn link(&self, index: usize) -> Box<dyn Link> {
        Box::new(Wire {
            world: self.clone(),
            index,
        })
    }

    pub fn device(&self, index: usize) -> Device {
        self.open().devices[index].clone()
    }
}

impl Time for World {
    fn now(&self) -> Duration {
        self.open().now
    }

    fn wait(&self, time: Duration) {
        let mut inner = self.open();
        let end = inner.now + time;
        while inner.now < end {
            inner.now = end.min(inner.now + Duration::from_millis(250));
            let now = inner.now;
            let dry = inner.devices.iter().any(Device::slow);
            for device in &mut inner.devices {
                device.dry = dry;
                device.pass(now);
            }
        }
    }
}

struct Wire {
    world: World,
    index: usize,
}

impl Wire {
    fn write(&self, write: Write) -> Result<(), Fault> {
        let mut inner = self.world.open();
        let now = inner.now;
        let trouble = match inner.hook.take() {
            Some(mut hook) => {
                let trouble = hook(self.index, &inner.devices[self.index], &write);
                inner.hook = Some(hook);
                trouble
            }
            None => None,
        };
        let device = &mut inner.devices[self.index];
        if trouble == Some(Trouble::PowerCut) {
            device.power_cut();
        } else if trouble.is_some() {
            device.trouble = trouble;
        }
        match device.trouble {
            Some(Trouble::Hang) => Err(Fault::NoAnswer),
            Some(Trouble::Gone) => Err(Fault::Gone),
            Some(Trouble::Refuse) => Err(Fault::Refused),
            _ => device.take(&write, now),
        }
    }
}

impl Link for Wire {
    fn feature(&mut self, id: u8, _: usize) -> Result<Vec<u8>, Fault> {
        let mut inner = self.world.open();
        let now = inner.now;
        let device = &mut inner.devices[self.index];
        match device.trouble {
            Some(Trouble::Hang) => return Err(Fault::NoAnswer),
            Some(Trouble::Gone) => return Err(Fault::Gone),
            _ => {}
        }
        if device.product == AQUASTREAM_XT && id == 4 {
            return Ok(device.status(now));
        }
        if device.product == VISION && id != 3 {
            return Err(Fault::Refused);
        }
        for report in [&device.settings, &device.names] {
            if report.first() == Some(&id) {
                return Ok(report.clone());
            }
        }
        Err(Fault::Refused)
    }

    fn set_feature(&mut self, report: &[u8]) -> Result<(), Fault> {
        self.write(Write::Feature(report.to_vec()))
    }

    fn output(&mut self, report: &[u8]) -> Result<(), Fault> {
        self.write(Write::Output(report.to_vec()))
    }

    fn bulk(&mut self, packet: &[u8]) -> Result<(), Fault> {
        self.write(Write::Bulk(packet.to_vec()))
    }

    fn input(&mut self, _: Duration) -> Result<Option<Vec<u8>>, Fault> {
        let mut inner = self.world.open();
        let device = &mut inner.devices[self.index];
        if device.trouble == Some(Trouble::Gone) {
            return Err(Fault::Gone);
        }
        Ok(device.queue.pop_front())
    }
}
