use coldplate_device::farbwerk_usb::FarbwerkUsb;
use coldplate_device::hidraw::Found;
use coldplate_ipc::i18n::{tr, trf};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::farbwerk_usb::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report};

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

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::FARBWERK_USB.source(serial);
    let sensor = move |key: &str, name, unit| HostSensorInfo {
        id: format!("{}{key}", source.prefix),
        name,
        unit,
        folder: vec![source.folder.clone()],
    };
    let mut sensors = Vec::with_capacity(17);
    for input in 1..=4 {
        sensors.push(sensor(
            &format!("temp{input}"),
            trf("Temperature {0}", &[&input]),
            Unit::Celsius,
        ));
    }
    for output in 1..=4 {
        for (channel, name) in [
            ("red", trf("Output {0} red", &[&output])),
            ("green", trf("Output {0} green", &[&output])),
            ("blue", trf("Output {0} blue", &[&output])),
        ] {
            sensors.push(sensor(
                &format!("output{output}/{channel}"),
                name,
                Unit::Percent,
            ));
        }
    }
    sensors.push(sensor("firmware", tr("Firmware version"), Unit::Number));
    sensors.into_iter()
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let firmware = status.map(|s| i64::from(s.firmware) * 100);
    let empty = Status::default();
    let status = status.unwrap_or(&empty);
    status
        .temperatures_centidegrees
        .into_iter()
        .map(|v| v.map(i64::from))
        .chain(
            status
                .rgb_decipercent
                .into_iter()
                .flatten()
                .map(|v| v.map(|level| i64::from(level) * 10)),
        )
        .chain([firmware])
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
