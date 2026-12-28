use coldplate_device::ampinel::Ampinel;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::ampinel::{STATUS_REPORT_ID, Status, USB_INTERFACE, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report};

pub(crate) fn for_display(nodes: &[Found], found: &Found) -> bool {
    let sensor = |node: &Found| {
        node.product_id == USB_PRODUCT_ID
            && hidraw::interface_number(&node.usb_interface) == Some(USB_INTERFACE)
    };
    found.product_id != USB_PRODUCT_ID
        || sensor(found)
        || found.usb_device().is_empty()
        || !nodes
            .iter()
            .any(|f| sensor(f) && f.usb_device() == found.usb_device())
}

impl Report for Status {
    type Feeder = ();
    const NAME: &'static str = "AMPINEL";
    const STALE: std::time::Duration = std::time::Duration::from_secs(2);
    const PRODUCT: u16 = USB_PRODUCT_ID;
    type Input = coldplate_device::hidraw::Hidraw;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        Ampinel::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        const UNKNOWN_FIRMWARE: u16 = 0;
        UNKNOWN_FIRMWARE
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        Ampinel::decode(report, serial)
    }
}

fn channels() -> impl Iterator<Item = (String, String, Unit)> {
    let totals = [
        ("power".to_owned(), tr("Total power"), Unit::Watt),
        ("current".to_owned(), tr("Total current"), Unit::Ampere),
        ("voltage".to_owned(), tr("Input voltage"), Unit::Millivolt),
        (
            "hotspot".to_owned(),
            tr("Hotspot temperature"),
            Unit::Celsius,
        ),
    ];
    totals.into_iter().chain((1..=6).map(|i| {
        (
            format!("channel{i}"),
            // i18n: {0} is the channel number reported by the AMPINEL
            trf("Channel {0} current", &[&i]),
            Unit::Milliampere,
        )
    }))
}

pub fn label(key: &str) -> Option<String> {
    channels()
        .find(|(id, ..)| id == key)
        .map(|(_, name, _)| name)
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::AMPINEL.source(serial);
    channels().map(move |(key, name, unit)| HostSensorInfo {
        id: format!("{}{key}", source.prefix),
        name,
        unit,
        folder: vec![source.folder.clone()],
    })
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let totals = [
        status.map(|s| i64::from(s.deciwatts) * 10),
        status.map(|s| i64::from(s.centiamperes)),
        status.map(|s| i64::from(s.millivolts) * 100),
        status.and_then(|s| s.hotspot_centidegrees).map(i64::from),
    ];
    totals
        .into_iter()
        .chain((0..6).map(move |i| status.map(|s| i64::from(s.channel_milliamperes[i]) * 100)))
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
