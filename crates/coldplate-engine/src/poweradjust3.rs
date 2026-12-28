use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_device::poweradjust3::Poweradjust3;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::poweradjust3::{Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::{Family, SpeedInput, serial_id};
use crate::usb_readings::{self, Report};

impl Report for Status {
    type Feeder = ();
    type Input = Worker<Self>;
    const NAME: &'static str = Self::LABEL;
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        Poweradjust3::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 8] {
    let whole = |v: u16| Some(i64::from(v) * 100);
    [
        (
            "controller",
            tr_later("Fan controller temperature"),
            Unit::Celsius,
            s.controller_centidegrees.map(i64::from),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_centidegrees.map(i64::from),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            whole(s.fan_rpm),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            Some(i64::from(s.fan_centivolts)),
        ),
        (
            "fan/current",
            tr_later("Fan current"),
            Unit::Milliampere,
            whole(s.fan_milliamps),
        ),
        (
            "flow",
            tr_later("Flow"),
            Unit::LitrePerHour,
            Some(i64::from(s.flow_centilitres_per_hour)),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            whole(s.firmware),
        ),
        (
            "output",
            tr_later("Output (unverified)"),
            Unit::Percent,
            Some(i64::from(s.output_hundredths())),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::POWERADJUST_3.source(serial);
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
            speeds.push(SpeedInput::new(
                format!("host/poweradjust3/{id}/fan/speed"),
                status.filter(|_| fresh).map(|s| u32::from(s.fan_rpm)),
            ));
        }
    }
}
