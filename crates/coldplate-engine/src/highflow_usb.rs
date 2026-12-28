use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_device::highflow_usb::HighFlowUsb;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::highflow_usb::{Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::Family;
use crate::usb_readings::{self, Report};

impl Report for Status {
    type Feeder = ();
    type Input = Worker<Self>;
    const NAME: &'static str = Self::LABEL;
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        HighFlowUsb::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 4] {
    [
        (
            "flow",
            tr_later("Flow"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour
                .map(|value| i64::from(value) * 10),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_centidegrees.map(i64::from),
        ),
        (
            "internal",
            tr_later("Internal temperature"),
            Unit::Celsius,
            s.internal_centidegrees.map(i64::from),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            Some(i64::from(s.firmware) * 100),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::HIGHFLOW_USB.source(serial);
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
