use coldplate_device::farbwerk360::Farbwerk360;
use coldplate_device::hidraw::{self, Found, Hidraw};
use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr_later;
use coldplate_proto::farbwerk360::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};
use coldplate_proto::octo::Temperature;

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report, Row, Table, numbered, software};

impl Report for Status {
    type Feeder = ();
    type Input = Hidraw;
    const NAME: &'static str = "farbwerk 360";
    const PRODUCT: u16 = USB_PRODUCT_ID;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        Farbwerk360::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        let status = Status::parse(report).map_err(|error| error.to_string())?;
        hidraw::check_identity(Self::NAME, serial, status.serial, status.firmware)?;
        Ok(status)
    }
}

impl Table for Status {
    const FAMILY: Family = Family::FARBWERK_360;

    fn rows(&self) -> Vec<Row> {
        let read = |sensor: Option<Temperature>| sensor.map(|t| i64::from(t.0));
        // i18n: a value a controller measures; {0} is the number of its temperature input
        let input = tr_later("Temperature input {0}");
        numbered("temp{0}", input, Unit::Celsius, self.temperatures.map(read))
            .chain(software(self.software_sensors.map(read)))
            .chain([Row::from((
                "firmware",
                tr_later("Firmware version"),
                Unit::Number,
                Some(i64::from(self.firmware) * 100),
            ))])
            .collect()
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;
