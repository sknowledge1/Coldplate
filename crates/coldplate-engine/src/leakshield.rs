use std::time::Instant;

use coldplate_device::hidraw::Found;
use coldplate_device::leakshield::LeakShield;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::leakshield::{Feed, Input, Sources};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::leakshield::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::session::Session;
use crate::usb_readings::{self, InputReport, Report};

mod feed;
pub use feed::Feeder;

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 17] {
    [
        (
            "pressure",
            tr_later("Pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_decimillibar) * 10),
        ),
        (
            "minimum",
            tr_later("Minimum pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_min_decimillibar) * 10),
        ),
        (
            "target",
            tr_later("Target pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_target_decimillibar) * 10),
        ),
        (
            "maximum",
            tr_later("Maximum pressure"),
            Unit::Millibar,
            Some(i64::from(s.pressure_max_decimillibar) * 10),
        ),
        (
            "pressure-change",
            tr_later("Pressure change"),
            Unit::Rational,
            Some(i64::from(s.pressure_change_decimillibar_per_minute) * 10),
        ),
        (
            "level",
            tr_later("Fill level"),
            Unit::Percent,
            s.fill_centipercent().map(i64::from),
        ),
        (
            "capacity",
            tr_later("Reservoir volume"),
            Unit::Number,
            Some(i64::from(s.reservoir_volume_millilitres) * 100),
        ),
        (
            "filled",
            tr_later("Reservoir filled"),
            Unit::Number,
            Some(i64::from(s.reservoir_filled_millilitres) * 100),
        ),
        (
            "volume-change",
            tr_later("Volume change"),
            Unit::Number,
            Some(i64::from(s.volume_change_millilitres_per_hour) * 100),
        ),
        (
            "rpm",
            tr_later("Pump speed received"),
            Unit::Rpm,
            s.pump_rpm.map(|v| i64::from(v) * 100),
        ),
        (
            "flow",
            tr_later("Flow received"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour.map(|v| i64::from(v) * 10),
        ),
        (
            "temp1",
            tr_later("Electronics temperature 1"),
            Unit::Celsius,
            s.temperatures_centidegrees[0].map(i64::from),
        ),
        (
            "temp2",
            tr_later("Electronics temperature 2"),
            Unit::Celsius,
            s.temperatures_centidegrees[1].map(i64::from),
        ),
        (
            "raw-pressure1",
            tr_later("Raw pressure 1 (unverified)"),
            Unit::Millibar,
            Some(i64::from(s.raw_pressure_centimillibar[0])),
        ),
        (
            "raw-pressure2",
            tr_later("Raw pressure 2 (unverified)"),
            Unit::Millibar,
            Some(i64::from(s.raw_pressure_centimillibar[1])),
        ),
        (
            "pressure-average",
            tr_later("Average pressure (unverified)"),
            Unit::Millibar,
            Some(i64::from(s.pressure_average_decimillibar) * 10),
        ),
        (
            "pressure-correction",
            tr_later("Air pressure correction (unverified)"),
            Unit::Millibar,
            Some(i64::from(s.air_correction_decimillibar) * 10),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::LEAKSHIELD.source(serial);
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> + use<> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
}

impl Report for Status {
    type Feeder = Feeder;
    const NAME: &'static str = "LEAKSHIELD";
    const PRODUCT: u16 = USB_PRODUCT_ID;
    type Input = coldplate_device::hidraw::Hidraw;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        LeakShield::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        let status = Status::parse(report).map_err(|e| e.to_string())?;
        LeakShield::confirm(Some(serial), &status)?;
        Ok(status)
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;

impl Watch {
    pub fn feed(&self, serial: &str) -> Option<Feed> {
        self.readers.get(serial)?.feeder.state()
    }

    pub fn feeding(&self) -> bool {
        self.readers.values().any(|reader| reader.feeder.sending())
    }

    pub fn change(
        &mut self,
        session: &Session,
        serial: &str,
        revision: u64,
        sources: Option<Sources>,
        inputs: Option<&[Input]>,
    ) -> Result<(), String> {
        let reader = self.readers.get_mut(serial).ok_or_else(feed::changed)?;
        if sources.is_some() {
            reader
                .feeder
                .invalidate(reader.status.as_ref(), reader.last);
            if reader
                .feeder
                .state()
                .is_none_or(|state| Some(state.inputs.as_slice()) != inputs)
            {
                return Err(feed::changed());
            }
        }
        reader.feeder.change(session, revision, sources)
    }

    pub fn feed_sample(&mut self, session: &Session, time: u64, inputs: &[Input]) -> bool {
        let mut changed = false;
        for reader in self.readers.values_mut() {
            let before = reader.feeder.state();
            if !session.leak_enabled() {
                reader.feeder = Feeder::default();
            } else if let Err(message) = reader.feeder.step(
                session,
                inputs,
                &reader.found,
                reader.status.as_ref(),
                reader.last,
                time,
            ) {
                reader.feeder.stop(session, message);
            }
            changed |= before != reader.feeder.state();
        }
        changed
    }

    pub fn check(&mut self, now: Instant) -> bool {
        let mut changed = self.poll(now);
        for reader in self.readers.values_mut() {
            let revision = reader.feeder.revision();
            reader
                .feeder
                .invalidate(reader.status.as_ref(), reader.last);
            changed |= revision != reader.feeder.revision();
        }
        changed
    }

    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn sample(&self, host: &mut Vec<Option<i64>>) {
        for reader in self
            .listed
            .iter()
            .filter_map(|serial| self.readers.get(serial))
        {
            host.extend(values(reader.current()));
        }
    }
}
