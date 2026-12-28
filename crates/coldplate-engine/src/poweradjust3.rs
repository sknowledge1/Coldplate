use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_device::poweradjust3::Poweradjust3;
use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr_later;
use coldplate_proto::poweradjust3::{Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::Family;
use crate::usb_readings::{self, Report, Row, Table};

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

impl Table for Status {
    const FAMILY: Family = Family::POWERADJUST_3;

    fn rows(&self) -> Vec<Row> {
        channels(self).map(Row::from).into()
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;
