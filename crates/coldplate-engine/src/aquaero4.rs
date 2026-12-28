pub mod names;

use std::collections::BTreeMap;
use std::time::Instant;

use coldplate_device::hidraw::{Found, Hidraw};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Aquaero4Status, HostSensorInfo, SeenDevice, Unit};
use coldplate_proto::aquaero4::{
    Clock, FANS, Status, StatusReport, TEMPERATURES, Temperature, USB_PRODUCT_ID,
};

use self::names::Quiet;
use crate::readings::Family;
use crate::usb_readings::{REPORTS_AT_ONCE, STALE, next_report, open_read_only};

const NAME: &str = "aquaero 4";

#[derive(Clone, PartialEq)]
struct Listed {
    serial: String,
    names: Aquaero4Status,
    connected: [bool; TEMPERATURES],
    heat: [bool; 2],
    pumps: [bool; 2],
    tubemeter: bool,
}

impl Listed {
    fn new(status: &Status, before: Option<&Self>) -> Option<Self> {
        let serial = status.serial_text()?;
        let mut listed = Self {
            serial,
            names: status.into(),
            connected: status
                .sensors
                .each_ref()
                .map(|s| s.temperature != Temperature::NotConnected),
            heat: status.heat_inputs.map(|inputs| inputs.is_some()),
            pumps: status.aquabus.pumps.map(|pump| pump.is_some()),
            tubemeter: status.aquabus.level_mm.is_some(),
        };
        if let Some(before) = before.filter(|b| b.serial == listed.serial) {
            listed.include(before);
        }
        Some(listed)
    }

    fn include(&mut self, other: &Self) {
        for (all, own) in self.connected.iter_mut().zip(other.connected) {
            *all |= own;
        }
        for (all, own) in self.heat.iter_mut().zip(other.heat) {
            *all |= own;
        }
        for (all, own) in self.pumps.iter_mut().zip(other.pumps) {
            *all |= own;
        }
        self.tubemeter |= other.tubemeter;
    }

    fn aquastreams(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.pumps.len()).filter(|&n| self.pumps[n])
    }

    fn measurements(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.heat.len()).filter(|&n| self.heat[n])
    }

    fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + use<> {
        let source = Family::AQUAERO_4.source(&self.serial);
        let named = |name: &String, other: String| {
            if name.is_empty() { other } else { name.clone() }
        };
        let mut values = Vec::new();
        for (n, name) in self.names.sensors.iter().enumerate() {
            if self.connected[n] {
                let name = named(name, trf("Sensor {0}", &[&(n + 1)]));
                values.push((format!("temp{}", n + 1), name, Unit::Celsius));
            }
        }
        let flow = named(&self.names.flow, tr("Flow"));
        values.push(("flow".to_owned(), flow, Unit::LitrePerHour));
        for index in self.measurements() {
            let n = index + 1;
            let name = trf("Power measurement {0}", &[&n]);
            values.push((format!("heat{n}"), name, Unit::Watt));
        }
        for index in self.aquastreams() {
            let n = index + 1;
            let key = format!("aquastream{n}");
            values.push((
                format!("{key}/current"),
                trf("aquastream {0} current", &[&n]),
                Unit::Milliampere,
            ));
            values.push((
                format!("{key}/voltage"),
                trf("aquastream {0} voltage", &[&n]),
                Unit::Volt,
            ));
            values.push((
                format!("{key}/power"),
                trf("aquastream {0} power", &[&n]),
                Unit::Watt,
            ));
        }
        if self.tubemeter {
            values.push((
                "tubemeter/level".to_owned(),
                tr("tubemeter level"),
                Unit::Number,
            ));
        }
        for (n, name) in (1..).zip(&self.names.fans) {
            let name = named(name, trf("Fan {0}", &[&n]));
            // i18n: a value a controller measures; {0} is the name of a fan
            let speed = trf("{0} speed", &[&name]);
            values.push((format!("fan{n}/speed"), speed, Unit::Rpm));
            // i18n: a setting stored on an aquaero 4, in percent; {0} is the name of a fan
            let power = trf("{0}: Set power (stored)", &[&name]);
            values.push((format!("set-power/fan{n}"), power, Unit::Percent));
        }
        values.push(("alarms".to_owned(), tr("Alarm word"), Unit::Number));
        values
            .into_iter()
            .map(move |(key, name, unit)| HostSensorInfo {
                id: format!("{}{key}", source.prefix),
                name,
                unit,
                folder: vec![source.folder.clone()],
            })
    }

    fn values(&self, status: Option<&Status>) -> Vec<Option<i64>> {
        let hundredths = |value: f64| (value * 100.0).round() as i64;
        let mut values = Vec::new();
        for n in (0..TEMPERATURES).filter(|&n| self.connected[n]) {
            values.push(status.and_then(|s| s.sensors[n].temperature.celsius()));
        }
        values.push(status.and_then(Status::flow_litres_per_hour));
        for index in self.measurements() {
            values.push(status.and_then(|s| s.measured_heat(index)).map(f64::from));
        }
        for index in self.aquastreams() {
            let pump = status.and_then(|s| s.aquabus.pumps[index]);
            values.push(pump.map(|p| f64::from(p.milliamps)));
            values.push(pump.map(|p| f64::from(p.tenths_volt) / 10.0));
            values.push(pump.map(|p| f64::from(p.tenths_watt) / 10.0));
        }
        if self.tubemeter {
            values.push(status.and_then(|s| s.aquabus.level_mm).map(f64::from));
        }
        for n in 0..FANS {
            values.push(status.and_then(|s| s.fan_rpm(n)).map(f64::from));
            values.push(status.map(|s| s.fans[n].set_power_percent()));
        }
        values.push(status.map(|s| f64::from(s.alarms.word())));
        values
            .into_iter()
            .map(|value| value.map(hundredths))
            .collect()
    }
}

pub fn sensors(status: &Status) -> Vec<HostSensorInfo> {
    Listed::new(status, None)
        .map(|listed| listed.sensors().collect())
        .unwrap_or_default()
}

pub fn values(status: &Status) -> Vec<Option<i64>> {
    Listed::new(status, None)
        .map(|listed| listed.values(Some(status)))
        .unwrap_or_default()
}

pub fn describe(seen: &mut SeenDevice, status: &Status, on: bool, computer: Clock) {
    seen.serial = status.serial_text().unwrap_or_default();
    seen.aquaero4 = Some(if on {
        Aquaero4Status::with_timer(status, status.clock.minutes_from(computer))
    } else {
        Aquaero4Status {
            heat: None,
            flow_settings: None,
            ..status.into()
        }
    });
    seen.reading = if on { String::new() } else { off() };
}

fn off() -> String {
    tr("To see these readings, turn on “Mainboard and other sensor chips” on the Service page.")
}

fn twins(serial: &str) -> String {
    // i18n: {0} is a serial number
    trf(
        "More than one aquaero 4 reports the serial number {0}. Coldplate cannot tell them apart, so it shows no values.",
        &[&serial],
    )
}

fn waiting() -> String {
    trf("Waiting for the first status report from {0}.", &[&NAME])
}

struct Reader {
    found: Found,
    input: Option<Hidraw>,
    first: Option<Status>,
    status: Option<Status>,
    bus_error: bool,
    difference_minutes: i64,
    quiet: Option<Quiet>,
    listed: Option<Listed>,
    last: Instant,
    unreadable: bool,
    problem: String,
}

impl Reader {
    fn new(found: &Found, listed: Option<Listed>) -> Self {
        Self {
            found: found.clone(),
            input: None,
            first: None,
            status: None,
            bus_error: false,
            difference_minutes: 0,
            quiet: None,
            listed,
            last: Instant::now(),
            unreadable: false,
            problem: waiting(),
        }
    }

    fn open(&mut self) {
        if self.input.is_none() {
            match open_read_only(&self.found, NAME) {
                Ok(input) => {
                    self.input = Some(input);
                    self.last = Instant::now();
                    self.problem = waiting();
                }
                Err(problem) => self.problem = problem,
            }
        }
    }

    fn forget(&mut self, problem: String) {
        self.status = None;
        self.quiet = None;
        self.first = None;
        self.problem = problem;
    }

    fn current(&self) -> Option<Aquaero4Status> {
        let mut page = Aquaero4Status::with_timer(self.status.as_ref()?, self.difference_minutes);
        if let Some(bus) = &mut page.aquabus {
            bus.transmission_error = self.bus_error;
        }
        Some(page)
    }

    fn take(&mut self, report: &[u8], now: Instant) {
        let Ok(report) = StatusReport::parse(report) else {
            self.unreadable = true;
            self.first = None;
            return;
        };
        let status = report.status.clone();
        if self.status.as_ref().is_some_and(|s| !s.same_unit(&status)) {
            self.forget(tr(
                "Another aquaero 4 is answering on this USB port. Coldplate waits for two matching reports.",
            ));
        }
        if self.status.is_none() {
            if !status.introduces() {
                self.unreadable = true;
                self.first = None;
                return;
            }
            if !self.first.as_ref().is_some_and(|s| s.same_unit(&status)) {
                self.first = Some(status);
                self.last = now;
                return;
            }
        }
        let previous = self
            .first
            .as_ref()
            .or(self.status.as_ref().filter(|_| !self.unreadable));
        self.bus_error = status.aquabus.transmission_error
            && previous.is_some_and(|s| s.aquabus.transmission_error);
        self.first = None;
        if self
            .status
            .as_ref()
            .is_none_or(|s| !s.clock.same_minute(status.clock))
        {
            use chrono::{Datelike as _, Timelike as _};
            let local = chrono::Local::now();
            self.difference_minutes = status.clock.minutes_from(Clock {
                weekday: local.weekday().num_days_from_sunday() as u8,
                hour: local.hour() as u8,
                minute: local.minute() as u8,
                second: local.second() as u8,
            });
        }
        self.listed = Listed::new(&status, self.listed.as_ref());
        self.problem = if self.listed.is_some() {
            String::new()
        } else {
            tr(
                "This aquaero 4 reports the serial number 0. Coldplate cannot tell it apart from another one, so it shows no values.",
            )
        };
        self.quiet
            .get_or_insert_with(|| Quiet::first(&report, now))
            .note(&report, now);
        self.status = Some(status);
        self.last = now;
        self.unreadable = false;
    }

    fn read(&mut self, now: Instant) {
        for _ in 0..REPORTS_AT_ONCE {
            match next_report(&mut self.input, NAME) {
                Ok(Some(report)) => self.take(&report, now),
                Ok(None) => break,
                Err(problem) => return self.forget(problem),
            }
        }
        if self.input.is_some() {
            self.quiet(now);
        }
    }

    fn quiet(&mut self, now: Instant) {
        if now.saturating_duration_since(self.last) > STALE {
            self.forget(if self.unreadable {
                tr("Coldplate does not understand the status reports of this aquaero 4.")
            } else {
                trf("{0} has stopped sending status reports.", &[&NAME])
            });
        }
    }
}

#[derive(Default)]
pub(crate) struct Watch {
    readers: BTreeMap<String, Reader>,
    listed: Vec<Listed>,
}

impl Watch {
    fn wanted(&self) -> Vec<Listed> {
        let mut listed: BTreeMap<&str, Listed> = BTreeMap::new();
        for one in self.readers.values().filter_map(|r| r.listed.as_ref()) {
            listed
                .entry(&one.serial)
                .and_modify(|both| both.include(one))
                .or_insert_with(|| one.clone());
        }
        listed.into_values().collect()
    }

    fn shared(&self, serial: &str) -> bool {
        let listed = self.readers.values().filter_map(|r| r.listed.as_ref());
        listed.filter(|one| one.serial == serial).count() > 1
    }

    fn unit(&self, serial: &str) -> Result<(Found, Quiet), String> {
        let mut own = self
            .readers
            .values()
            .filter(|r| r.listed.as_ref().is_some_and(|l| l.serial == serial));
        match (own.next(), own.next()) {
            (Some(reader), None) => reader
                .quiet
                .map(|quiet| (reader.found.clone(), quiet))
                .ok_or_else(|| reader.problem.clone()),
            (Some(_), Some(_)) => Err(twins(serial)),
            _ => Err(tr("No aquaero 4 is available.")),
        }
    }

    fn alone(&self, units: &[Found]) -> Result<(), String> {
        let unknown = units.iter().any(|unit| {
            self.readers
                .get(unit.usb_device())
                .is_none_or(|reader| reader.found != *unit || reader.status.is_none())
        });
        if unknown {
            return Err(tr(
                "Another aquaero 4 is connected and has not reported its serial number yet. Try again in a few seconds.",
            ));
        }
        Ok(())
    }

    fn state(&self) -> Vec<(String, Option<Aquaero4Status>)> {
        self.readers
            .values()
            .map(|r| (r.problem.clone(), r.current()))
            .collect()
    }

    pub fn look(&mut self, nodes: &[Found], on: bool) -> bool {
        let mut old = std::mem::take(&mut self.readers);
        for found in nodes
            .iter()
            .filter(|found| on && found.product_id == USB_PRODUCT_ID)
        {
            let port = found.usb_device();
            if port.is_empty() {
                continue;
            }
            let mut reader = old
                .remove(port)
                .filter(|reader| reader.found == *found)
                .unwrap_or_else(|| Reader::new(found, None));
            reader.open();
            self.readers.insert(port.to_owned(), reader);
        }
        let listed = self.wanted();
        let changed = self.listed != listed;
        self.listed = listed;
        changed
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        let before = self.state();
        for reader in self.readers.values_mut() {
            reader.read(now);
        }
        before != self.state()
    }

    pub fn invalidate(&mut self) {
        for reader in self.readers.values_mut() {
            *reader = Reader::new(&reader.found, reader.listed.take());
        }
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(Listed::sensors)
    }

    pub fn sample(&self, host: &mut Vec<Option<i64>>) {
        for one in &self.listed {
            let mut own = self
                .readers
                .values()
                .filter(|r| r.listed.as_ref().is_some_and(|l| l.serial == one.serial));
            let status = match (own.next(), own.next()) {
                (Some(reader), None) => reader.status.as_ref(),
                _ => None,
            };
            host.extend(one.values(status));
        }
    }

    pub fn describe(&self, seen: &mut SeenDevice, on: bool) {
        if seen.product != USB_PRODUCT_ID {
            return;
        }
        let reader = self.readers.get(&seen.usb_port);
        let listed = reader.and_then(|r| r.listed.as_ref());
        if let Some(one) = listed {
            seen.serial.clone_from(&one.serial);
        }
        seen.reading = if !on {
            off()
        } else if let Some(one) = listed.filter(|one| self.shared(&one.serial)) {
            twins(&one.serial)
        } else if let Some(reader) = reader {
            reader.problem.clone()
        } else if seen.unreachable {
            tr(
                "Linux gives Coldplate no access to this aquaero 4. Another program or a virtual machine may be using it.",
            )
        } else {
            tr("Coldplate cannot tell which USB port this aquaero 4 uses, so it shows no values.")
        };
        let mut page = reader.and_then(Reader::current).unwrap_or_default();
        if !seen.reading.is_empty() {
            page.heat = None;
            page.timer = None;
            page.flow_settings = None;
        }
        seen.aquaero4 = Some(page);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use coldplate_proto::aquaero4::made_up;

    use super::*;

    const FIRST: u32 = 12345 << 16 | 1;
    const SECOND: u32 = 12345 << 16 | 2;

    fn found(port: &str) -> Found {
        Found {
            product_id: USB_PRODUCT_ID,
            name: "aquaero".into(),
            serial: String::new(),
            driver: String::new(),
            node: None,
            hid: PathBuf::from(port),
            usb_interface: format!("{port}:1.0"),
        }
    }

    fn watch(ports: &[&str]) -> Watch {
        let mut watch = Watch::default();
        let nodes: Vec<_> = ports.iter().map(|port| found(port)).collect();
        watch.look(&nodes, true);
        watch
    }

    fn hear(watch: &mut Watch, port: &str, report: &[u8]) {
        watch
            .readers
            .get_mut(port)
            .unwrap()
            .take(report, Instant::now());
        watch.listed = watch.wanted();
    }

    fn accept(watch: &mut Watch, port: &str, report: &[u8]) {
        hear(watch, port, report);
        hear(watch, port, report);
    }

    fn values(watch: &Watch) -> BTreeMap<String, (String, Option<i64>)> {
        let mut host = Vec::new();
        watch.sample(&mut host);
        let sensors: Vec<_> = watch.sensors().collect();
        assert_eq!(sensors.len(), host.len());
        sensors
            .into_iter()
            .zip(host)
            .map(|(info, value)| (info.id, (info.name, value)))
            .collect()
    }

    fn value(watch: &Watch, serial: &str, key: &str) -> Option<i64> {
        values(watch)[&format!("{}{key}", Family::AQUAERO_4.source(serial).prefix)].1
    }

    fn described(watch: &Watch, port: &str) -> SeenDevice {
        let mut seen = SeenDevice::legacy(USB_PRODUCT_ID, "aquaero", port).unwrap();
        watch.describe(&mut seen, true);
        seen
    }

    fn silent(watch: &mut Watch, port: &str) {
        let reader = watch.readers.get_mut(port).unwrap();
        reader.quiet(reader.last + STALE + Duration::from_secs(1));
    }

    #[test]
    fn two_matching_reports_bring_the_values_under_their_stored_names() {
        let mut watch = watch(&["1-2"]);
        let report = made_up(FIRST);
        hear(&mut watch, "1-2", &report);
        assert!(values(&watch).is_empty());
        assert!(!described(&watch, "1-2").reading.is_empty());
        hear(&mut watch, "1-2", &report);
        let names: Vec<_> = watch.sensors().map(|sensor| sensor.name).collect();
        assert_eq!(
            names,
            [
                "Water cold",
                "Water warm",
                "Sensor 3",
                "Air",
                "Loop",
                "Radiator speed",
                "Radiator: Set power (stored)",
                "Case speed",
                "Case: Set power (stored)",
                "Fan 3 speed",
                "Fan 3: Set power (stored)",
                "Pump speed",
                "Pump: Set power (stored)",
                "Alarm word",
            ]
        );
        assert_eq!(value(&watch, "12345-00001", "temp1"), Some(2870));
        assert_eq!(value(&watch, "12345-00001", "flow"), Some(9860));
        assert_eq!(value(&watch, "12345-00001", "fan1/speed"), Some(84_200));
        assert_eq!(value(&watch, "12345-00001", "set-power/fan1"), Some(5020));
        let seen = described(&watch, "1-2");
        assert_eq!(seen.serial, "12345-00001");
        assert_eq!(seen.reading, "");
        let status = seen.aquaero4.unwrap();
        assert_eq!(status.connected, [1, 2, 3, 4]);
        assert_eq!((&*status.firmware, &*status.hardware), ("1.07", "4.00"));
    }

    #[test]
    fn power_measurements_keep_their_columns_when_a_profile_leaves_one_unused() {
        let mut watch = watch(&["1-2"]);
        let mut report = made_up(FIRST);
        report[0x0B4] = 0x10;
        report[0x1B8..0x1BA].copy_from_slice(&287u16.to_be_bytes());
        accept(&mut watch, "1-2", &report);
        let heat = watch.sensors().find(|s| s.id.ends_with("/heat2")).unwrap();
        assert_eq!(heat.name, "Power measurement 2");
        assert_eq!(heat.unit, Unit::Watt);
        assert!(!coldplate_ipc::values::is_flow(heat.unit));
        assert!(!watch.sensors().any(|s| s.id.ends_with("/heat1")));
        assert_eq!(value(&watch, "12345-00001", "heat2"), Some(28_700));
        let before = watch.state();
        report[0x1B8..0x1BA].copy_from_slice(&301u16.to_be_bytes());
        hear(&mut watch, "1-2", &report);
        assert_eq!(watch.state(), before);
        assert_eq!(value(&watch, "12345-00001", "heat2"), Some(30_100));

        report[0x082] = 1;
        report[0x0B3] = 0x23;
        report[0x0B4] = 0xFF;
        report[0x1B6..0x1B8].copy_from_slice(&80u16.to_be_bytes());
        hear(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "heat1"), Some(8000));
        assert_eq!(value(&watch, "12345-00001", "heat2"), None);
        assert_eq!(value(&watch, "12345-00001", "fan1/speed"), Some(84_200));
        let page = described(&watch, "1-2").aquaero4.unwrap();
        assert!(page.heat.unwrap()[1].is_none());
        report[0x0B4] = 0x10;
        hear(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "heat2"), Some(30_100));
        report[0x1CC..0x1CE].copy_from_slice(&20_000u16.to_be_bytes());
        hear(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "heat1"), Some(8000));
        assert_eq!(value(&watch, "12345-00001", "heat2"), None);
        silent(&mut watch, "1-2");
        assert_eq!(value(&watch, "12345-00001", "heat1"), None);
        assert!(described(&watch, "1-2").aquaero4.unwrap().heat.is_none());
        accept(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "heat1"), Some(8000));
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert_eq!(value(&watch, "12345-00001", "heat1"), None);
        assert!(described(&watch, "1-2").aquaero4.unwrap().heat.is_none());
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert!(!watch.sensors().any(|s| s.id.ends_with("/heat1")));
        watch.look(&[], true);
        assert!(values(&watch).is_empty());
        assert!(described(&watch, "1-2").aquaero4.unwrap().heat.is_none());
    }

    #[test]
    fn alarms_timer_and_the_active_profile_clear_during_silence_and_after_unplugging() {
        let mut watch = watch(&["1-2"]);
        let mut report = made_up(FIRST);
        report[0x082] = 1;
        report[0x1D8..0x1DA].copy_from_slice(&0x8010u16.to_be_bytes());
        accept(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "alarms"), Some(1600));
        assert_eq!(described(&watch, "1-2").aquaero4.unwrap().profile, Some(1));
        silent(&mut watch, "1-2");
        assert_eq!(value(&watch, "12345-00001", "alarms"), None);
        assert!(described(&watch, "1-2").aquaero4.unwrap().alarms.is_none());
        assert_eq!(described(&watch, "1-2").aquaero4.unwrap().profile, None);
        assert!(described(&watch, "1-2").aquaero4.unwrap().timer.is_none());
        accept(&mut watch, "1-2", &made_up(FIRST));
        assert_eq!(value(&watch, "12345-00001", "alarms"), Some(0));
        assert_eq!(described(&watch, "1-2").aquaero4.unwrap().profile, Some(0));
        watch.look(&[], true);
        assert!(values(&watch).is_empty());
        assert!(described(&watch, "1-2").aquaero4.unwrap().alarms.is_none());
        assert_eq!(described(&watch, "1-2").aquaero4.unwrap().profile, None);
        assert!(described(&watch, "1-2").aquaero4.unwrap().timer.is_none());
    }

    #[test]
    fn a_short_relay_pulse_is_visible_between_clock_updates() {
        let mut watch = watch(&["1-2"]);
        let mut report = made_up(FIRST);
        report[0x173] = 1;
        report[0x12E] = 2;
        accept(&mut watch, "1-2", &report);
        let timer = |watch: &Watch| described(watch, "1-2").aquaero4.unwrap().timer.unwrap();
        let start = timer(&watch);
        assert!(!start.relay_on);
        let before = watch.state();
        report[0x173] = 2;
        hear(&mut watch, "1-2", &report);
        assert_eq!(before, watch.state());
        report[0x173] = 3;
        report[0x12E] = 3;
        hear(&mut watch, "1-2", &report);
        assert_ne!(before, watch.state());
        assert!(timer(&watch).relay_on);
        report[0x173] = 6;
        report[0x12E] = 2;
        hear(&mut watch, "1-2", &report);
        assert_eq!(timer(&watch), start);
        report[0x172] += 1;
        report[0x173] = 0;
        hear(&mut watch, "1-2", &report);
        assert_ne!(before, watch.state());
        assert_eq!(timer(&watch).minute, start.minute + 1);
        report[0x175] = 1;
        report[0x121..0x126].copy_from_slice(&[6, 30, 0, 8, 10]);
        hear(&mut watch, "1-2", &report);
        assert_eq!(timer(&watch).device_control, 1);
        assert_eq!(timer(&watch).times[2], [6, 30, 0, 8, 10]);
    }

    #[test]
    fn the_clock_uses_the_time_of_the_report() {
        let report = made_up(FIRST);
        let status = Status::parse(&report).unwrap();
        let mut seen = SeenDevice::legacy(USB_PRODUCT_ID, "aquaero", "1-2").unwrap();
        describe(
            &mut seen,
            &status,
            true,
            Clock {
                minute: 46,
                ..status.clock
            },
        );
        let page = seen.aquaero4.unwrap().timer.unwrap();
        assert_eq!((page.weekday, page.hour, page.minute), (3, 12, 34));
        assert_eq!(page.difference_minutes, -12);
    }

    #[test]
    fn a_name_waits_for_the_relay_after_every_new_look_at_the_aquaero_and_after_an_alarm() {
        let mut watch = watch(&["1-2"]);
        let calm = made_up(FIRST);
        let mut alarm = calm;
        alarm[0x1D9] = 1;
        let waits = |watch: &Watch, seconds: u64| {
            let (_, quiet) = watch.unit("12345-00001").unwrap();
            let then = |seconds| Instant::now() + Duration::from_secs(seconds);
            assert!(quiet.check(then(seconds - 2)).is_err());
            assert!(quiet.check(then(seconds)).is_ok());
        };
        hear(&mut watch, "1-2", &alarm);
        hear(&mut watch, "1-2", &calm);
        waits(&watch, 68);
        watch.invalidate();
        assert!(watch.unit("12345-00001").is_err());
        accept(&mut watch, "1-2", &calm);
        waits(&watch, 68);
        silent(&mut watch, "1-2");
        accept(&mut watch, "1-2", &calm);
        waits(&watch, 68);
        let reader = watch.readers.get_mut("1-2").unwrap();
        reader.quiet = Some(Quiet::known());
        hear(&mut watch, "1-2", &alarm);
        hear(&mut watch, "1-2", &calm);
        waits(&watch, 68);
    }

    #[test]
    fn turning_off_monitoring_hides_both_flow_settings_and_timer_in_the_demo() {
        let status = Status::parse(&made_up(FIRST)).unwrap();
        let mut seen = SeenDevice::legacy(USB_PRODUCT_ID, "aquaero", "1-2").unwrap();
        for on in [true, false, true] {
            describe(&mut seen, &status, on, status.clock);
            let page = seen.aquaero4.as_ref().unwrap();
            assert_eq!(page.flow_settings.is_some(), on);
            assert_eq!(page.timer.is_some(), on);
        }
    }

    #[test]
    fn flow_settings_follow_the_profile_and_clear_when_the_unit_goes_away() {
        let mut watch = watch(&["1-2"]);
        let flow = |watch: &Watch| described(watch, "1-2").aquaero4.unwrap().flow_settings;
        let mut report = made_up(FIRST);
        report[0x08D..0x091].copy_from_slice(&[0x02, 0x26, 0x01, 0xFD]);
        report[0x0D3] = 2;
        accept(&mut watch, "1-2", &report);
        let shown = flow(&watch).unwrap();
        assert_eq!(shown.impulses, 509);
        assert_eq!(shown.second_impulses, Some(550));

        report[0x082] = 1;
        report[0x0D3] = 0;
        hear(&mut watch, "1-2", &report);
        assert_eq!(flow(&watch).unwrap().second_impulses, None);
        silent(&mut watch, "1-2");
        assert!(flow(&watch).is_none());
        accept(&mut watch, "1-2", &report);
        assert_eq!(flow(&watch).unwrap().impulses, 509);
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert!(flow(&watch).is_none());
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert_eq!(flow(&watch).unwrap().impulses, 0);
        watch.look(&[], true);
        assert!(flow(&watch).is_none());
    }

    #[test]
    fn a_changed_setting_is_told_and_a_new_reading_alone_is_not() {
        let mut watch = watch(&["1-2"]);
        let mut report = made_up(FIRST);
        accept(&mut watch, "1-2", &report);
        assert_eq!(described(&watch, "1-2").aquaero4.unwrap().profile, Some(0));
        let before = watch.state();
        report[0x1CC] = 1;
        report[0x173] = 1;
        hear(&mut watch, "1-2", &report);
        assert!(before == watch.state());
        report[0x082] = 1;
        hear(&mut watch, "1-2", &report);
        assert!(before != watch.state());
        assert_eq!(described(&watch, "1-2").aquaero4.unwrap().profile, Some(1));
    }

    #[test]
    fn an_unknown_profile_leaves_the_readings_available() {
        for number in [2, 255] {
            let mut watch = watch(&["1-2"]);
            let mut report = made_up(FIRST);
            accept(&mut watch, "1-2", &report);
            report[0x082] = number;
            hear(&mut watch, "1-2", &report);
            let seen = described(&watch, "1-2");
            assert!(seen.reading.is_empty());
            assert_eq!(seen.aquaero4.unwrap().profile, Some(number));
            assert_eq!(value(&watch, "12345-00001", "temp1"), Some(2870));
        }
    }

    #[test]
    fn a_bad_report_never_replaces_good_values() {
        let mut watch = watch(&["1-2"]);
        let good = made_up(FIRST);
        accept(&mut watch, "1-2", &good);
        let mut clock = made_up(FIRST);
        clock[0x171] = 30;
        clock[0x1CC] = 0;
        let mut firmware = made_up(FIRST);
        firmware[0x1F9] = 7;
        for bad in [&good[..551], &clock, &firmware] {
            hear(&mut watch, "1-2", bad);
            assert_eq!(value(&watch, "12345-00001", "temp1"), Some(2870));
        }
        let mut later = made_up(FIRST);
        later[0x082] = 9;
        later[0x1CC..0x1CE].copy_from_slice(&65_500u16.to_be_bytes());
        hear(&mut watch, "1-2", &later);
        assert_eq!(value(&watch, "12345-00001", "temp1"), None);
        assert_eq!(value(&watch, "12345-00001", "temp2"), Some(3120));
        let connected = described(&watch, "1-2").aquaero4.unwrap().connected;
        assert_eq!(connected, [1, 2, 3, 4]);
    }

    #[test]
    fn two_reports_are_in_a_row_only_when_nothing_unreadable_comes_between() {
        let mut watch = watch(&["1-2"]);
        let good = made_up(FIRST);
        let mut profile = made_up(FIRST);
        profile[0x082] = 2;
        for between in [&good[..10], &profile[..], &made_up(SECOND)[..]] {
            hear(&mut watch, "1-2", &good);
            hear(&mut watch, "1-2", between);
            assert!(values(&watch).is_empty());
            hear(&mut watch, "1-2", &good[..10]);
        }
        accept(&mut watch, "1-2", &good);
        assert_eq!(value(&watch, "12345-00001", "temp1"), Some(2870));
    }

    #[test]
    fn silence_a_new_unit_and_serial_zero_clear_the_values_and_say_why() {
        let mut watch = watch(&["1-2"]);
        accept(&mut watch, "1-2", &made_up(FIRST));
        silent(&mut watch, "1-2");
        assert_eq!(value(&watch, "12345-00001", "temp1"), None);
        assert!(described(&watch, "1-2").reading.contains("stopped"));
        accept(&mut watch, "1-2", &made_up(FIRST));
        assert_eq!(described(&watch, "1-2").reading, "");
        assert!(described(&watch, "1-2").aquaero4.unwrap().timer.is_some());
        hear(&mut watch, "1-2", &made_up(FIRST)[..20]);
        silent(&mut watch, "1-2");
        assert!(described(&watch, "1-2").reading.contains("understand"));

        accept(&mut watch, "1-2", &made_up(FIRST));
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert_eq!(value(&watch, "12345-00001", "temp1"), None);
        assert!(described(&watch, "1-2").reading.contains("Another"));
        assert!(described(&watch, "1-2").aquaero4.unwrap().alarms.is_none());
        assert!(described(&watch, "1-2").aquaero4.unwrap().timer.is_none());
        assert_eq!(value(&watch, "12345-00001", "alarms"), None);
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert_eq!(value(&watch, "12345-00002", "temp1"), Some(2870));

        accept(&mut watch, "1-2", &made_up(0));
        assert!(values(&watch).is_empty());
        let seen = described(&watch, "1-2");
        assert_eq!(seen.serial, "");
        assert!(seen.reading.contains("serial number 0"));
        let page = seen.aquaero4.unwrap();
        assert!(page.timer.is_none());
        assert!(page.flow_settings.is_none());
    }

    #[test]
    fn units_keep_their_own_values_across_ports_and_one_serial_twice_shows_none() {
        let mut watch = watch(&["1-2", "1-3"]);
        let mut warmer = made_up(SECOND);
        warmer[0x1CC..0x1CE].copy_from_slice(&401u16.to_be_bytes());
        accept(&mut watch, "1-2", &made_up(FIRST));
        accept(&mut watch, "1-3", &warmer);
        assert_eq!(value(&watch, "12345-00001", "temp1"), Some(2870));
        assert_eq!(value(&watch, "12345-00002", "temp1"), Some(4010));

        watch.look(&[found("1-2")], true);
        assert_eq!(values(&watch).len(), 14);
        watch.look(&[found("1-2"), found("1-7")], true);
        accept(&mut watch, "1-7", &warmer);
        assert_eq!(value(&watch, "12345-00002", "temp1"), Some(4010));

        accept(&mut watch, "1-7", &made_up(FIRST));
        assert_eq!(value(&watch, "12345-00001", "temp1"), None);
        assert_eq!(value(&watch, "12345-00001", "fan1/speed"), None);
        for port in ["1-2", "1-7"] {
            let seen = described(&watch, port);
            assert!(seen.reading.contains("12345-00001"));
            let page = seen.aquaero4.unwrap();
            assert!(page.timer.is_none());
            assert!(page.flow_settings.is_none());
        }
        assert!(watch.unit("12345-00001").is_err());
        watch.look(&[found("1-2")], true);
        assert_eq!(value(&watch, "12345-00001", "temp1"), Some(2870));
        assert!(watch.unit("12345-00001").is_ok());
        assert!(watch.alone(&[found("1-2")]).is_ok());
        assert!(watch.alone(&[found("1-2"), found("1-7")]).is_err());
        watch.look(&[found("1-2")], false);
        assert!(values(&watch).is_empty());
    }

    #[test]
    fn aquabus_lists_only_the_devices_the_aquaero_reports() {
        for bits in [0, 1, 2, 4, 8, 16, 32, 0x3B, 0x8001u16] {
            let mut report = made_up(FIRST);
            report[0x178..0x17A].copy_from_slice(&bits.to_be_bytes());
            let mut watch = watch(&["1-2"]);
            accept(&mut watch, "1-2", &report);
            let bus = described(&watch, "1-2").aquaero4.unwrap().aquabus.unwrap();
            assert_eq!(bus.pumps, [bits & 1 != 0, bits & 2 != 0]);
            assert_eq!(bus.tubemeter, bits & 8 != 0);
            assert_eq!(bus.multiswitches, [bits & 16 != 0, bits & 32 != 0]);
            assert_eq!(bus.unknown, matches!(bits, 4 | 0x8001));
            let count = watch
                .sensors()
                .filter(|s| s.name.starts_with("aquastream"))
                .count();
            assert_eq!(count, 3 * (bits & 3).count_ones() as usize);
            if bus.pumps[1] {
                assert_eq!(value(&watch, "12345-00001", "aquastream2/current"), Some(0));
            }
        }
    }

    #[test]
    fn saved_aquabus_readings_go_blank_and_return_under_the_same_ids() {
        let mut report = made_up(FIRST);
        report[0x179] = 0x3B;
        report[0x183] = 37;
        report[0x195..0x19D].copy_from_slice(&[1, 144, 0, 120, 0, 0, 0, 48]);
        report[0x1AD..0x1B5].copy_from_slice(&[1, 44, 0, 119, 0, 0, 0, 36]);
        let mut live = watch(&["1-2"]);
        accept(&mut live, "1-2", &report);
        let saved = values(&live);
        for (key, expected) in [
            ("aquastream1/current", 40000),
            ("aquastream1/voltage", 1200),
            ("aquastream1/power", 480),
            ("aquastream2/current", 30000),
            ("aquastream2/voltage", 1190),
            ("aquastream2/power", 360),
            ("tubemeter/level", 3700),
        ] {
            assert_eq!(value(&live, "12345-00001", key), Some(expected));
        }
        let level = live
            .sensors()
            .find(|s| s.id.ends_with("/tubemeter/level"))
            .unwrap();
        assert_eq!(level.unit, Unit::Number);
        assert_eq!(
            coldplate_ipc::values::measured_text(Some(3700), &level.id, level.unit),
            "37 mm"
        );
        let mut lost = report;
        lost[0x179] = 2;
        hear(&mut live, "1-2", &lost);
        assert_eq!(value(&live, "12345-00001", "aquastream1/current"), None);
        assert_eq!(
            value(&live, "12345-00001", "aquastream2/current"),
            Some(30000)
        );
        assert_eq!(value(&live, "12345-00001", "tubemeter/level"), None);
        silent(&mut live, "1-2");
        assert!(described(&live, "1-2").aquaero4.unwrap().aquabus.is_none());
        assert_eq!(value(&live, "12345-00001", "aquastream2/current"), None);
        live.look(&[], true);
        assert!(values(&live).is_empty());
        let mut restarted = watch(&["1-3"]);
        accept(&mut restarted, "1-3", &report);
        assert_eq!(values(&restarted), saved);
        hear(&mut restarted, "1-3", &made_up(SECOND));
        assert!(
            described(&restarted, "1-3")
                .aquaero4
                .unwrap()
                .aquabus
                .is_none()
        );
        assert_eq!(value(&restarted, "12345-00001", "tubemeter/level"), None);
    }

    #[test]
    fn an_aquabus_error_takes_two_reports_and_keeps_the_readings() {
        let mut report = made_up(FIRST);
        report[0x179] = 1;
        report[0x177] = 1;
        let mut watch = watch(&["1-2"]);
        let error = |watch: &Watch| {
            described(watch, "1-2")
                .aquaero4
                .unwrap()
                .aquabus
                .unwrap()
                .transmission_error
        };
        accept(&mut watch, "1-2", &report);
        assert!(error(&watch));
        report[0x177] = 0x3E;
        hear(&mut watch, "1-2", &report);
        assert!(!error(&watch));
        let before = watch.state();
        report[0x177] = 1;
        hear(&mut watch, "1-2", &report);
        assert!(!error(&watch));
        assert!(before == watch.state());
        hear(&mut watch, "1-2", &report);
        assert!(error(&watch));
        assert!(before != watch.state());
        assert_eq!(value(&watch, "12345-00001", "aquastream1/power"), Some(0));
    }

    #[test]
    fn a_sensor_unplugged_later_keeps_its_place_in_the_list_of_values() {
        let mut watch = watch(&["1-2"]);
        accept(&mut watch, "1-2", &made_up(FIRST));
        let mut report = made_up(FIRST);
        report[0x1CC..0x1CE].copy_from_slice(&20_000u16.to_be_bytes());
        report[0x0D2..0x0D4].copy_from_slice(&3u16.to_be_bytes());
        hear(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "temp1"), None);
        assert_eq!(value(&watch, "12345-00001", "flow"), None);
        assert_eq!(value(&watch, "12345-00001", "fan4/speed"), None);
        assert_eq!(value(&watch, "12345-00001", "fan3/speed"), Some(0));
        let status = described(&watch, "1-2").aquaero4.unwrap();
        assert_eq!(status.connected, [2, 3, 4]);
        assert!(status.flow_unit_unconfirmed && status.fan_4_measures_flow);
    }
}
