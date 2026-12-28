use coldplate_device::farbwerk360::Farbwerk360;
use coldplate_device::hidraw::{Found, Hidraw};
use coldplate_ipc::HostSensorInfo;
use coldplate_proto::farbwerk360::{
    SOFTWARE_SENSOR_COUNT, STATUS_REPORT_ID, Status, TEMP_SENSOR_COUNT, USB_PRODUCT_ID,
};

use crate::readings::{Family, Slot};
use crate::usb_readings::{self, InputReport, Report};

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
        Farbwerk360::check_identity(serial, &status)?;
        Ok(status)
    }
}

fn slots() -> impl Iterator<Item = Slot> {
    (0..TEMP_SENSOR_COUNT)
        .map(Slot::Temperature)
        .chain((0..SOFTWARE_SENSOR_COUNT).map(Slot::Software))
        .chain([Slot::Firmware])
}

pub fn label(key: &str) -> Option<String> {
    slots().find(|slot| slot.key() == key).map(Slot::name)
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::FARBWERK_360.source(serial);
    slots().map(move |slot| source.info(slot))
}

pub fn values(status: Option<&Status>) -> impl Iterator<Item = Option<i64>> {
    let firmware = status.map(|s| i64::from(s.firmware) * 100);
    let empty = Status::default();
    let status = status.unwrap_or(&empty);
    status
        .temperatures
        .into_iter()
        .chain(status.software_sensors)
        .map(|reading| reading.map(|t| i64::from(t.0)))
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
