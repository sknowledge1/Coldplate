use coldplate_device::hidraw::{Found, Hidraw};
use coldplate_device::highflow::HighFlow;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::highflow::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report};

impl Report for Status {
    type Feeder = ();
    type Input = Hidraw;
    const NAME: &'static str = "high flow NEXT";
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        HighFlow::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        let status = Status::parse(report).map_err(|error| error.to_string())?;
        HighFlow::check_identity(serial, &status)?;
        Ok(status)
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 10] {
    let tenths = |value: u16| i64::from(value) * 10;
    [
        (
            "flow",
            tr_later("Flow before corrections"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour.map(tenths),
        ),
        (
            "flow2",
            tr_later("Flow after corrections"),
            Unit::LitrePerHour,
            s.second_flow_decilitres_per_hour.map(tenths),
        ),
        (
            "internal",
            tr_later("Internal temperature"),
            Unit::Celsius,
            s.internal_temperature().map(|t| i64::from(t.0)),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_temperature().map(|t| i64::from(t.0)),
        ),
        (
            "quality",
            tr_later("Water quality"),
            Unit::Percent,
            s.water_quality().map(i64::from),
        ),
        (
            "power",
            tr_later("Dissipated power"),
            Unit::Watt,
            s.power().map(|v| i64::from(v) * 100),
        ),
        (
            "conductivity",
            tr_later("Conductivity"),
            Unit::Rational,
            s.conductivity_deci_microsiemens.map(tenths),
        ),
        (
            "supply",
            tr_later("5 V supply"),
            Unit::Volt,
            s.supply_centivolts.map(i64::from),
        ),
        (
            "usb-supply",
            tr_later("USB 5 V supply"),
            Unit::Volt,
            s.usb_supply_centivolts.map(i64::from),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            Some(i64::from(s.firmware) * 100),
        ),
    ]
}

pub fn label(key: &str) -> Option<String> {
    channels(&Status::default())
        .into_iter()
        .find(|(id, ..)| *id == key)
        .map(|(_, name, ..)| tr(name))
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::HIGHFLOW_NEXT.source(serial);
    channels(&Status::default())
        .into_iter()
        .map(move |(key, name, unit, _)| HostSensorInfo {
            id: format!("{}{key}", source.prefix),
            name: tr(name),
            unit,
            folder: vec![source.folder.clone()],
        })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let live = status.is_some();
    channels(status.unwrap_or(&Status::default()))
        .into_iter()
        .map(move |(_, _, _, value)| value.filter(|_| live))
}

pub(crate) type Watch = usb_readings::Watch<Status>;

impl Watch {
    pub fn sensors(&self) -> impl Iterator<Item = HostSensorInfo> + '_ {
        self.listed.iter().flat_map(|serial| sensors(serial))
    }

    pub fn sample(&self, host: &mut Vec<Option<i64>>) {
        for serial in &self.listed {
            let status = self.readers.get(serial).and_then(|r| r.current());
            host.extend(values(status));
        }
    }
}
