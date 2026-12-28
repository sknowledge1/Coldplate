use coldplate_device::aquastream::Aquastream;
use coldplate_device::hidraw::Found;
use coldplate_ipc::Unit;
use coldplate_ipc::i18n::tr_later;
use coldplate_proto::aquastream::{STATUS_REPORT_ID, Status, USB_PRODUCT_ID};

use crate::readings::Family;
use crate::usb_readings::{self, InputReport, Report, Row, Table};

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

impl Table for Status {
    const FAMILY: Family = Family::AQUASTREAM;

    fn rows(&self) -> Vec<Row> {
        channels(self).map(Row::from).into()
    }
}

pub(crate) type Watch = usb_readings::Watch<Status>;
