use coldplate_device::feature_status::FeatureStatus;
use coldplate_device::hidraw::Found;
use coldplate_device::highflow_usb::HighFlowUsb;
use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr_later;
use coldplate_proto::highflow_usb::{Status, USB_PRODUCT_ID};

use crate::feature_status::Worker;
use crate::readings::Family;
use crate::usb_readings::{self, Report, Row, Table};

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

impl Table for Status {
    const FAMILY: Family = Family::HIGHFLOW_USB;

    fn rows(&self) -> Vec<Row> {
        channels(self).map(Row::from).into()
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;
