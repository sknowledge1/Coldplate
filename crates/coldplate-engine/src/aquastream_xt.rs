use coldplate_device::aquastream_xt::AquastreamXt;
use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::aquastream_xt::{Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::{Source, SpeedInput, serial_id};
use crate::usb_readings::{self, Report};

impl Report for Status {
    type Feeder = ();
    type Input = Worker<Self>;
    const NAME: &'static str = Self::LABEL;
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        AquastreamXt::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 11] {
    let whole = |v: u32| i64::from(v) * 100;
    let centivolts = |mv: u32| Some((i64::from(mv) + 5) / 10);
    [
        (
            "coolant",
            tr_later("Coolant temperature"),
            Unit::Celsius,
            s.coolant_centidegrees.map(i64::from),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_centidegrees.map(i64::from),
        ),
        (
            "controller",
            tr_later("Fan controller temperature"),
            Unit::Celsius,
            s.controller_centidegrees.map(i64::from),
        ),
        (
            "pump/speed",
            tr_later("Pump speed"),
            Unit::Rpm,
            s.pump_rpm.map(whole),
        ),
        (
            "pump/voltage",
            tr_later("Pump voltage"),
            Unit::Volt,
            centivolts(s.pump_millivolts),
        ),
        (
            "pump/current",
            tr_later("Estimated pump current"),
            Unit::Milliampere,
            s.pump_milliamps.map(whole),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            s.fan_rpm.map(whole),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            centivolts(s.fan_millivolts),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            Some(whole(u32::from(s.firmware))),
        ),
        (
            "pump/max-speed",
            tr_later("Maximum pump speed"),
            Unit::Rpm,
            s.pump_max_rpm.map(whole),
        ),
        (
            "fan/output",
            tr_later("Fan output"),
            Unit::Percent,
            Some(i64::from(s.fan_output_hundredths)),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Source::aquastream_xt(serial);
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

    pub fn sample(&mut self, host: &mut Vec<Option<i64>>, speeds: &mut Vec<SpeedInput>) {
        for serial in &self.listed {
            let reader = self.readers.get_mut(serial);
            let fresh = reader.as_ref().is_some_and(|r| r.fresh);
            let status = reader.and_then(|r| {
                r.fresh = false;
                r.current()
            });
            host.extend(values(status));
            let id = serial_id(serial);
            for (channel, rpm) in [
                ("pump", status.and_then(|s| s.pump_rpm)),
                ("fan", status.and_then(|s| s.fan_rpm)),
            ] {
                speeds.push(SpeedInput::new(
                    format!("host/aquastreamxt/{id}/{channel}/speed"),
                    rpm.filter(|_| fresh),
                ));
            }
        }
    }
}
