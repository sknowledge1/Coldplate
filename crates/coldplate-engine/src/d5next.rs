use std::sync::Arc;
use std::time::Duration;

use coldplate_device::d5next::D5Next;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::d5next::Snapshot;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{Event, HostSensorInfo, Unit};
use coldplate_proto::d5next::{SOFTWARE_SENSOR_COUNT, STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::{Slot, Source, SpeedInput};
use crate::reviews::{Requests, Review};
use crate::usb_readings::{self, Report};

impl Report for Status {
    type Feeder = ();
    const NAME: &'static str = "D5 NEXT";
    const PRODUCT: u16 = USB_PRODUCT_ID;
    const ID: u8 = STATUS_REPORT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        D5Next::select(nodes, Some(serial))
    }

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        let status = Status::parse(report).map_err(|e| e.to_string())?;
        D5Next::confirm(serial, report)?;
        if status.firmware <= 1 {
            return Err(tr("Wait for the D5 NEXT to finish starting."));
        }
        Ok(status)
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 17] {
    let whole = |value: u16| Some(i64::from(value) * 100);
    let centi = |value: u16| Some(i64::from(value));
    [
        (
            "coolant",
            tr_later("Coolant temperature"),
            Unit::Celsius,
            s.coolant_centidegrees.map(i64::from),
        ),
        (
            "flow",
            tr_later("Flow"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour.map(|v| i64::from(v) * 10),
        ),
        (
            "pump/speed",
            tr_later("Pump speed"),
            Unit::Rpm,
            whole(s.pump.rpm),
        ),
        (
            "pump/output",
            tr_later("Pump output"),
            Unit::Percent,
            centi(s.pump.power_centipercent),
        ),
        (
            "pump/voltage",
            tr_later("Pump voltage"),
            Unit::Volt,
            centi(s.pump.voltage_centivolts),
        ),
        (
            "pump/current",
            tr_later("Pump current"),
            Unit::Milliampere,
            whole(s.pump.current_milliamps),
        ),
        (
            "pump/power",
            tr_later("Pump power"),
            Unit::Watt,
            centi(s.pump.power_centiwatts),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            whole(s.fan.rpm),
        ),
        (
            "fan/output",
            tr_later("Fan output"),
            Unit::Percent,
            centi(s.fan.power_centipercent),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            centi(s.fan.voltage_centivolts),
        ),
        (
            "fan/current",
            tr_later("Fan current"),
            Unit::Milliampere,
            whole(s.fan.current_milliamps),
        ),
        (
            "fan/power",
            tr_later("Fan power"),
            Unit::Watt,
            centi(s.fan.power_centiwatts),
        ),
        (
            "supply12",
            tr_later("12 V supply"),
            Unit::Volt,
            centi(s.supply_12v_centivolts),
        ),
        (
            "supply5",
            tr_later("5 V supply"),
            Unit::Volt,
            centi(s.supply_5v_centivolts),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            whole(s.firmware),
        ),
        (
            "starts",
            tr_later("Power-ups"),
            Unit::Number,
            Some(i64::from(s.power_cycles) * 100),
        ),
        (
            "alarms",
            tr_later("Alarm word"),
            Unit::Number,
            s.alarm_word.map(|v| i64::from(v) * 100),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::d5next(serial);
    let software: Vec<_> = (0..SOFTWARE_SENSOR_COUNT)
        .map(|n| source.info(Slot::Software(n)))
        .collect();
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
        .chain(software)
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
        .chain((0..SOFTWARE_SENSOR_COUNT).map(move |i| status?.software_sensors[i].map(i64::from)))
}

pub(crate) type Watch = usb_readings::Watch<Status>;

impl Watch {
    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn fresh(&self, serial: &str) -> bool {
        self.readers.get(serial).is_some_and(|r| {
            r.last.elapsed() <= Duration::from_secs(3)
                && r.status
                    .as_ref()
                    .is_some_and(|s| s.firmware >= coldplate_proto::versions::FIRST_RUNNING)
        })
    }

    pub fn sample(&mut self, host: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for serial in &self.listed {
            let Some(reader) = self.readers.get_mut(serial) else {
                continue;
            };
            let fresh = std::mem::take(&mut reader.fresh);
            let status = reader.current();
            host.extend(values(status));
            let id = crate::readings::serial_id(serial);
            for channel in coldplate_proto::d5next::Channel::ALL {
                let rpm = status
                    .filter(|_| fresh)
                    .map(|s| u32::from(s.channel(channel).rpm));
                speeds.push(SpeedInput::new(
                    format!("host/d5next/{id}/{}/speed", channel.key()),
                    rpm,
                ));
            }
        }
    }
}

fn changed() -> String {
    tr("The D5 NEXT changed or disconnected. Read its settings again.")
}

#[derive(Default)]
pub(crate) struct SettingsReader {
    requests: Requests<Snapshot>,
    awake: Arc<()>,
}

impl SettingsReader {
    pub fn read(&mut self, client: u64, serial: String, query: u32) -> Result<(), String> {
        if self.requests.busy(&serial) {
            return Err(tr(
                "Coldplate is already reading this D5 NEXT. Try again shortly.",
            ));
        }
        let found = D5Next::selected(Some(&serial))?;
        let awake = Arc::downgrade(&self.awake);
        self.requests.start(client, serial, query, false, move || {
            let node = found
                .node
                .as_ref()
                .ok_or_else(|| tr("The D5 NEXT has no hidraw device file."))?;
            let mut device = D5Next::open_read_only(node).map_err(|e| {
                hidraw::open_refused(node, &e, coldplate_ipc::udev::how_to_install_briefly)
            })?;
            let report = device
                .read_status_report(Duration::from_secs(3))
                .map_err(|e| e.to_string())?;
            let status = Status::decode(&report, &found.serial)?;
            let same = || {
                awake.strong_count() > 0
                    && D5Next::selected(Some(&found.serial)).as_ref() == Ok(&found)
            };
            if !same() {
                return Err(changed());
            }
            let settings = device.read_settings().map_err(|e| e.to_string())?;
            if !same() {
                return Err(changed());
            }
            Ok(Review {
                found,
                snapshot: Snapshot::new(status.firmware, &settings),
            })
        })
    }

    pub fn answers(&mut self) -> Vec<(u64, Event)> {
        let mut answers = Vec::new();
        self.requests.answers(
            &mut answers,
            |serial, query, result| Event::D5NextSettings {
                serial,
                query,
                result,
            },
            changed,
            changed,
        );
        self.requests.reviews.clear();
        answers
    }

    pub fn left(&mut self, client: u64) {
        self.requests.left(client);
    }

    pub fn invalidate(&mut self) {
        self.awake = Arc::new(());
    }
}
