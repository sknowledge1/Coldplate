pub mod names;

use std::collections::BTreeMap;
use std::time::Instant;

use coldplate_device::hidraw::{Found, Hidraw};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{Aquaero4Status, HostSensorInfo, SeenDevice, Unit};
use coldplate_proto::aquaero4::{
    FANS, Status, StatusReport, TEMPERATURES, Temperature, USB_PRODUCT_ID,
};

use self::names::Quiet;
use crate::readings::Source;
use crate::usb_readings::{REPORTS_AT_ONCE, STALE, next_report, open_read_only};

const NAME: &str = "aquaero 4";

#[derive(Clone, PartialEq)]
struct Listed {
    serial: String,
    names: Aquaero4Status,
    connected: [bool; TEMPERATURES],
}

impl Listed {
    fn new(status: &Status, before: Option<&Self>) -> Option<Self> {
        let serial = status.serial_text()?;
        let before = before.filter(|b| b.serial == serial);
        let connected = std::array::from_fn(|n| {
            before.is_some_and(|b| b.connected[n])
                || status.sensors[n].temperature != Temperature::NotConnected
        });
        Some(Self {
            serial,
            names: status.into(),
            connected,
        })
    }

    fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + use<> {
        let source = Source::aquaero4(&self.serial);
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

pub fn describe(seen: &mut SeenDevice, status: &Status, on: bool) {
    seen.serial = status.serial_text().unwrap_or_default();
    seen.aquaero4 = Some(status.into());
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
        self.first = None;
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
                .and_modify(|both| {
                    for (all, own) in both.connected.iter_mut().zip(one.connected) {
                        *all |= own;
                    }
                })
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
            .map(|r| (r.problem.clone(), r.status.as_ref().map(Into::into)))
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
        let status = reader.and_then(|r| r.status.as_ref());
        seen.aquaero4 = Some(status.map(Into::into).unwrap_or_default());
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
        values(watch)[&format!("{}{key}", Source::aquaero4(serial).prefix)].1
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
    fn an_alarm_is_missing_during_silence_and_after_unplugging() {
        let mut watch = watch(&["1-2"]);
        let mut report = made_up(FIRST);
        report[0x1D8..0x1DA].copy_from_slice(&0x8010u16.to_be_bytes());
        accept(&mut watch, "1-2", &report);
        assert_eq!(value(&watch, "12345-00001", "alarms"), Some(1600));
        silent(&mut watch, "1-2");
        assert_eq!(value(&watch, "12345-00001", "alarms"), None);
        assert!(described(&watch, "1-2").aquaero4.unwrap().alarms.is_none());
        accept(&mut watch, "1-2", &made_up(FIRST));
        assert_eq!(value(&watch, "12345-00001", "alarms"), Some(0));
        watch.look(&[], true);
        assert!(values(&watch).is_empty());
        assert!(described(&watch, "1-2").aquaero4.unwrap().alarms.is_none());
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
    fn a_changed_setting_is_told_and_a_new_reading_alone_is_not() {
        let mut watch = watch(&["1-2"]);
        let mut report = made_up(FIRST);
        accept(&mut watch, "1-2", &report);
        let before = watch.state();
        report[0x1CC] = 1;
        report[0x173] = 1;
        hear(&mut watch, "1-2", &report);
        assert!(before == watch.state());
        report[0x082] = 1;
        hear(&mut watch, "1-2", &report);
        assert!(before != watch.state());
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
        hear(&mut watch, "1-2", &made_up(FIRST)[..20]);
        silent(&mut watch, "1-2");
        assert!(described(&watch, "1-2").reading.contains("understand"));

        accept(&mut watch, "1-2", &made_up(FIRST));
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert_eq!(value(&watch, "12345-00001", "temp1"), None);
        assert!(described(&watch, "1-2").reading.contains("Another"));
        assert!(described(&watch, "1-2").aquaero4.unwrap().alarms.is_none());
        assert_eq!(value(&watch, "12345-00001", "alarms"), None);
        hear(&mut watch, "1-2", &made_up(SECOND));
        assert_eq!(value(&watch, "12345-00002", "temp1"), Some(2870));

        accept(&mut watch, "1-2", &made_up(0));
        assert!(values(&watch).is_empty());
        let seen = described(&watch, "1-2");
        assert_eq!(seen.serial, "");
        assert!(seen.reading.contains("serial number 0"));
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
            assert!(described(&watch, port).reading.contains("12345-00001"));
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
