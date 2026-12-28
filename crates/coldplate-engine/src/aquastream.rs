use coldplate_device::aquastream::Aquastream;
use coldplate_device::hidraw::Found;
use coldplate_ipc::i18n::{tr, tr_later};
use coldplate_ipc::{HostSensorInfo, Unit};
use coldplate_proto::aquastream::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::{Family, SpeedInput, serial_id};
use crate::usb_readings::{self, InputReport, Report};

impl Report for Status {
    type Feeder = ();
    const NAME: &'static str = "aquastream ULTIMATE";
    const PRODUCT: u16 = USB_PRODUCT_ID;
    type Input = coldplate_device::hidraw::Hidraw;

    fn select<'a>(nodes: &'a [Found], serial: &str) -> Result<&'a Found, String> {
        Aquastream::select(nodes, Some(serial))
    }

    fn firmware(&self) -> u16 {
        self.firmware
    }
}

impl InputReport for Status {
    const ID: u8 = STATUS_REPORT_ID;

    fn decode(report: &[u8], serial: &str) -> Result<Self, String> {
        Aquastream::decode(report, serial)
    }
}

fn channels(s: &Status) -> [(&'static str, &'static str, Unit, Option<i64>); 15] {
    let whole = |value: u16| Some(i64::from(value) * 100);
    let centi = |value: u16| Some(i64::from(value));
    [
        (
            "coolant",
            tr_later("Coolant temperature"),
            Unit::Celsius,
            s.coolant_centidegrees.map(i64::from),
        ),
        (
            "external",
            tr_later("External temperature"),
            Unit::Celsius,
            s.external_centidegrees.map(i64::from),
        ),
        (
            "flow",
            tr_later("Flow"),
            Unit::LitrePerHour,
            s.flow_decilitres_per_hour.map(|v| i64::from(v) * 10),
        ),
        (
            "pressure",
            tr_later("Pressure"),
            Unit::Millibar,
            whole(s.pressure_millibar),
        ),
        (
            "pump/speed",
            tr_later("Pump speed"),
            Unit::Rpm,
            whole(s.pump.rpm),
        ),
        (
            "pump/voltage",
            tr_later("Pump voltage"),
            Unit::Volt,
            centi(s.pump.voltage_centivolts),
        ),
        (
            "pump/current",
            tr_later("Pump current"),
            Unit::Milliampere,
            whole(s.pump.current_milliamps),
        ),
        (
            "pump/power",
            tr_later("Pump power"),
            Unit::Watt,
            centi(s.pump.power_centiwatts),
        ),
        (
            "fan/speed",
            tr_later("Fan speed"),
            Unit::Rpm,
            whole(s.fan.rpm),
        ),
        (
            "fan/voltage",
            tr_later("Fan voltage"),
            Unit::Volt,
            centi(s.fan.voltage_centivolts),
        ),
        (
            "fan/current",
            tr_later("Fan current"),
            Unit::Milliampere,
            whole(s.fan.current_milliamps),
        ),
        (
            "fan/power",
            tr_later("Fan power"),
            Unit::Watt,
            centi(s.fan.power_centiwatts),
        ),
        (
            "firmware",
            tr_later("Firmware version"),
            Unit::Number,
            whole(s.firmware),
        ),
        (
            "fan/torque-raw",
            tr_later("Fan torque (raw)"),
            Unit::Number,
            whole(s.fan_torque_raw),
        ),
        (
            "fan/output-raw",
            tr_later("Fan output (raw)"),
            Unit::Number,
            whole(s.fan_output_raw),
        ),
    ]
}

pub fn sensors(serial: &str) -> impl Iterator<Item = HostSensorInfo> + use<> {
    let source = Family::AQUASTREAM.source(serial);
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
            for (channel, rpm) in [
                ("pump", status.map(|s| s.pump.rpm)),
                ("fan", status.map(|s| s.fan.rpm)),
            ] {
                speeds.push(SpeedInput::new(
                    format!("host/aquastreamultimate/{id}/{channel}/speed"),
                    rpm.filter(|_| fresh).map(u32::from),
                ));
            }
        }
    }
}
