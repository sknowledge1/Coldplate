use coldplate_device::farbwerk_usb::FarbwerkUsb;
use coldplate_device::hidraw::Found;
use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr_later;
use coldplate_proto::farbwerk_usb::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report, Row, Table, numbered};

impl Report for Status {
    type Feeder = ();
    const NAME: &'static str = "farbwerk";
    const PRODUCT: u16 = USB_PRODUCT_ID;
    type Input = coldplate_device::hidraw::Hidraw;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        FarbwerkUsb::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        FarbwerkUsb::decode(report, serial)
    }
}

impl Table for Status {
    const FAMILY: Family = Family::FARBWERK_USB;

    fn rows(&self) -> Vec<Row> {
        let level = |value: Option<u16>| value.map(|level| i64::from(level) * 10);
        let mut rows: Vec<_> = numbered(
            "temp{0}",
            tr_later("Temperature {0}"),
            Unit::Celsius,
            self.temperatures_centidegrees.map(|v| v.map(i64::from)),
        )
        .collect();
        for (number, colours) in (1..).zip(self.rgb_decipercent) {
            let names = [
                ("output{0}/red", tr_later("Output {0} red")),
                ("output{0}/green", tr_later("Output {0} green")),
                ("output{0}/blue", tr_later("Output {0} blue")),
            ];
            for ((key, name), value) in names.into_iter().zip(colours) {
                rows.push(Row {
                    number,
                    ..Row::from((key, name, Unit::Percent, level(value)))
                });
            }
        }
        rows.push(Row::from((
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            Some(i64::from(self.firmware) * 100),
        )));
        rows
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;
