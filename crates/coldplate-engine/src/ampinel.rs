use coldplate_device::ampinel::Ampinel;
use coldplate_device::hidraw::{self, Found};
use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr_later;
use coldplate_proto::ampinel::{STATUS_REPORT_ID, Status, USB_INTERFACE, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report, Row, Table, numbered};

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

impl Table for Status {
    const FAMILY: Family = Family::AMPINEL;

    fn rows(&self) -> Vec<Row> {
        let currents = self.channel_milliamperes;
        // i18n: {0} is the channel number reported by the AMPINEL
        let name = tr_later("Channel {0} current");
        [
            (
                "power",
                tr_later("Total power"),
                Unit::Watt,
                Some(i64::from(self.deciwatts) * 10),
            ),
            (
                "current",
                tr_later("Total current"),
                Unit::Ampere,
                Some(i64::from(self.centiamperes)),
            ),
            (
                "voltage",
                tr_later("Input voltage"),
                Unit::Millivolt,
                Some(i64::from(self.millivolts) * 100),
            ),
            (
                "hotspot",
                tr_later("Hotspot temperature"),
                Unit::Celsius,
                self.hotspot_centidegrees.map(i64::from),
            ),
        ]
        .map(Row::from)
        .into_iter()
        .chain(numbered(
            "channel{0}",
            name,
            Unit::Milliampere,
            currents.map(|value| Some(i64::from(value) * 100)),
        ))
        .collect()
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;
