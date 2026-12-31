use coldplate_proto::octo::{Fan, NameSlot, Names, SoftwareSensor, Status, TemperatureSensor};

use crate::i18n::{tr, tr_static, trc_static, trf};
use crate::{HostSensorInfo, Sample, Unit};

pub const STATE_PREFIX: &str = "state/";
pub const NO_VALUE: &str = "- - -";
pub const WHOLE_NUMBER: u8 = 0;
const NAMED_NUMBER: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Temperature(TemperatureSensor),
    Software(SoftwareSensor, Option<u8>),
    Flow,
    Supply,
    TotalPower,
    TotalCurrent,
    Fan(Fan, FanValue),
    Host(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FanValue {
    Speed,
    Output,
    Voltage,
    Current,
    Power,
    Torque,
}

impl FanValue {
    const ALL: [Self; 6] = [
        Self::Speed,
        Self::Output,
        Self::Voltage,
        Self::Current,
        Self::Power,
        Self::Torque,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Speed => "speed",
            Self::Output => "output",
            Self::Voltage => "voltage",
            Self::Current => "current",
            Self::Power => "power",
            Self::Torque => "torque",
        }
    }

    fn name(self) -> &'static str {
        match self {
            // i18n: a value of a fan
            Self::Speed => tr_static("Speed"),
            // i18n: a value of a fan: how far it is driven, in percent
            Self::Output => trc_static("fan value", "Power"),
            // i18n: a value of a fan
            Self::Voltage => tr_static("Voltage"),
            // i18n: a value of a fan: the electric current
            Self::Current => tr_static("Current"),
            Self::Power => tr_static("Power consumption"),
            // i18n: a value of a fan: the turning force of its motor
            Self::Torque => tr_static("Torque"),
        }
    }

    fn title(self, fan: &str) -> String {
        match self {
            Self::Speed => fan.to_string(),
            // i18n: {0} is the name of a fan; together they name one of its values
            Self::Output => trf("{0} output", &[&fan]),
            // i18n: {0} is the name of a fan; together they name one of its values
            Self::Voltage => trf("{0} voltage", &[&fan]),
            // i18n: {0} is the name of a fan; together they name one of its values
            Self::Current => trf("{0} current", &[&fan]),
            // i18n: {0} is the name of a fan; together they name one of its values
            Self::Power => trf("{0} power consumption", &[&fan]),
            // i18n: {0} is the name of a fan; together they name one of its values
            Self::Torque => trf("{0} torque", &[&fan]),
        }
    }
}

impl Source {
    pub fn parse(id: &str, host: &[HostSensorInfo], fed_by: &[Option<String>]) -> Option<Self> {
        if let Some(host_id) = id.strip_prefix("host/") {
            return host
                .iter()
                .position(|sensor| sensor.id == host_id)
                .map(Self::Host);
        }
        let rest = id.strip_prefix("octo/")?;
        if let Some(index) = host
            .iter()
            .position(|sensor| sensor.id.strip_prefix(STATE_PREFIX) == Some(id))
        {
            return Some(Self::Host(index));
        }
        match rest {
            "flow" => return Some(Self::Flow),
            "supply" => return Some(Self::Supply),
            "total-power" => return Some(Self::TotalPower),
            "total-current" => return Some(Self::TotalCurrent),
            _ => {}
        }
        if let Some(number) = rest.strip_prefix("sensor") {
            return TemperatureSensor::from_number(number.parse().ok()?).map(Self::Temperature);
        }
        if let Some(number) = rest.strip_prefix("soft") {
            let sensor = SoftwareSensor::from_number(number.parse().ok()?)?;
            let code = feeding_unit(sensor, host, fed_by).map(unit_code);
            return Some(Self::Software(sensor, code));
        }
        let (fan, key) = rest.strip_prefix("fan")?.split_once('/')?;
        let fan = Fan::from_number(fan.parse().ok()?)?;
        let value = FanValue::ALL.into_iter().find(|value| value.key() == key)?;
        Some(Self::Fan(fan, value))
    }

    pub fn unit(self, host: &[HostSensorInfo], fed_by: &[Option<String>]) -> Option<Unit> {
        Some(match self {
            Self::Temperature(_) => Unit::Celsius,
            Self::Software(sensor, _) => held_unit(feeding_unit(sensor, host, fed_by)?),
            Self::Flow => Unit::LitrePerHour,
            Self::Supply => Unit::Volt,
            Self::TotalPower => Unit::Watt,
            Self::TotalCurrent => Unit::Ampere,
            Self::Fan(_, value) => match value {
                FanValue::Speed => Unit::Rpm,
                FanValue::Output => Unit::Percent,
                FanValue::Voltage => Unit::Volt,
                FanValue::Current => Unit::Ampere,
                FanValue::Power => Unit::Watt,
                FanValue::Torque => return None,
            },
            Self::Host(index) => host.get(index)?.unit,
        })
    }

    pub fn read(self, status: Option<&Status>, host: &[Option<i64>]) -> Option<f64> {
        if let Self::Host(index) = self {
            return host
                .get(index)
                .copied()
                .flatten()
                .map(|hundredths| hundredths as f64 / 100.0);
        }
        let status = status?;
        Some(match self {
            Self::Temperature(sensor) => f64::from(status.temperatures[sensor.index()]?.0) / 100.0,
            Self::Software(sensor, expected) => {
                let code = status.software_units[sensor.index()];
                if expected.is_some_and(|expected| expected != code) {
                    return None;
                }
                f64::from(status.software_sensors[sensor.index()]?.0)
                    / 10f64.powi(i32::from(places_held(code)))
            }
            Self::Flow => f64::from(status.flow_decilitres_per_hour) / 10.0,
            Self::Supply => f64::from(status.supply_centivolts) / 100.0,
            Self::TotalPower => f64::from(status.total_power_centiwatts) / 100.0,
            Self::TotalCurrent => f64::from(status.total_current_milliamps) / 1000.0,
            Self::Fan(fan, value) => {
                let fan = &status.fans[fan.index()];
                match value {
                    FanValue::Speed => f64::from(fan.rpm),
                    FanValue::Output => f64::from(fan.power_centipercent) / 100.0,
                    FanValue::Voltage => f64::from(fan.voltage_centivolts) / 100.0,
                    FanValue::Current => f64::from(fan.current_milliamps) / 1000.0,
                    FanValue::Power => f64::from(fan.power_centiwatts) / 100.0,
                    FanValue::Torque => f64::from(fan.torque_centinewton_cm) / 100.0,
                }
            }
            Self::Host(_) => unreachable!("handled above"),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ValueInfo {
    pub id: String,
    pub path: Vec<String>,
    pub name: String,
    pub title: String,
    pub unit: &'static str,
    pub decimals: usize,
    pub scale: f64,
}

impl ValueInfo {
    pub fn text(&self, value: Option<f64>) -> String {
        let number = match value {
            Some(value) => format!("{value:.*}", self.decimals),
            None => NO_VALUE.to_string(),
        };
        if self.unit.is_empty() {
            number
        } else {
            format!("{number} {}", self.unit)
        }
    }
}

pub fn is_temperature(unit: Unit) -> bool {
    matches!(unit, Unit::Celsius | Unit::Fahrenheit | Unit::Kelvin)
}

pub fn held_unit(unit: Unit) -> Unit {
    if is_temperature(unit) {
        Unit::Celsius
    } else if is_flow(unit) {
        Unit::LitrePerHour
    } else {
        unit
    }
}

pub fn places_sent(unit: Unit) -> u8 {
    if fed_in_hundredths(unit) {
        2
    } else if is_flow(unit) {
        1
    } else {
        0
    }
}

pub fn code_sent(unit: Unit) -> u8 {
    match held_unit(unit) {
        Unit::Celsius => 3,
        Unit::Rpm => 4,
        Unit::Percent => 5,
        Unit::LitrePerHour => 6,
        Unit::Watt => 7,
        _ => WHOLE_NUMBER,
    }
}

pub fn places_held(code: u8) -> u8 {
    match code {
        2 | 3 | 5 => 2,
        1 | 6 | 8 => 1,
        _ => 0,
    }
}

pub fn unit_code(unit: Unit) -> u8 {
    match code_sent(unit) {
        WHOLE_NUMBER => NAMED_NUMBER | unit as u8,
        code => code,
    }
}

pub fn unit_held(code: u8) -> Option<Unit> {
    match code {
        3 => Some(Unit::Celsius),
        4 => Some(Unit::Rpm),
        5 => Some(Unit::Percent),
        6 => Some(Unit::LitrePerHour),
        7 => Some(Unit::Watt),
        _ => Unit::ALL
            .into_iter()
            .find(|unit| NAMED_NUMBER | *unit as u8 == code),
    }
}

pub fn settle_units(status: &mut Status, sample: &Sample) {
    for (number, unit) in &sample.units {
        if let Some(sensor) = SoftwareSensor::from_number(*number) {
            status.software_units[sensor.index()] = unit_code(*unit);
        }
    }
}

pub fn to_held_unit(value: f64, unit: Unit) -> f64 {
    match unit {
        Unit::Fahrenheit => (value - 32.0) * 5.0 / 9.0,
        Unit::Kelvin => value - 273.15,
        Unit::LitrePerMinute => value * 60.0,
        Unit::GallonPerHour => value * 3.785_411_784,
        Unit::GallonPerMinute => value * 227.124_707_04,
        _ => value,
    }
}

pub fn is_flow(unit: Unit) -> bool {
    matches!(
        unit,
        Unit::LitrePerHour | Unit::LitrePerMinute | Unit::GallonPerHour | Unit::GallonPerMinute
    )
}

fn leakshield_key(id: &str) -> Option<&str> {
    let (_, key) = id.strip_prefix("leakshield/")?.rsplit_once('/')?;
    Some(key)
}

fn raw_output(id: &str) -> bool {
    let id = id.strip_prefix("host/").unwrap_or(id);
    if let Some(device) = id.strip_prefix("aquastreamultimate/") {
        return matches!(
            device.split_once('/'),
            Some((serial, "fan/torque-raw" | "fan/output-raw")) if !serial.is_empty()
        );
    }
    let key = id.strip_prefix("aquaero/").or_else(|| {
        let (serial, key) = id.strip_prefix("aquaero-usb/")?.split_once('/')?;
        (!serial.is_empty()).then_some(key)
    });
    matches!(
        key,
        Some("aux/led1" | "aux/led2" | "aux/led3" | "aux/relay" | "aux/power1" | "aux/power2")
    )
}

pub fn can_drive_override(id: &str) -> bool {
    !raw_output(id) && !of_an_automation(id.strip_prefix("host/").unwrap_or(id))
}

/// The reading of an output action or of a hotkey.
pub fn of_an_automation(host_id: &str) -> bool {
    host_id.starts_with("output/") || host_id.starts_with("hotkey/")
}

/// Has no hardware behind it, so it is shown as a plain number of its unit.
pub fn made_by_coldplate(host_id: &str) -> bool {
    of_an_automation(host_id)
        || ["virtual/", "input/", "state/"]
            .iter()
            .any(|prefix| host_id.starts_with(prefix))
}

pub fn feed_problem(id: &str) -> Option<&'static str> {
    if raw_output(id) {
        Some(tr_static(
            "A raw output or torque reading cannot feed a software sensor.",
        ))
    } else if of_an_automation(id) {
        // i18n: refused when an output action or a hotkey is chosen as the source of a software sensor
        Some(tr_static(
            "The reading of an output action or a hotkey cannot feed a software sensor.",
        ))
    } else if matches!(
        leakshield_key(id),
        Some("raw-pressure1" | "raw-pressure2" | "pressure-average" | "pressure-correction")
    ) {
        Some(tr_static(
            "A LEAKSHIELD pressure diagnostic cannot feed a software sensor.",
        ))
    } else if id.starts_with("ampinel/") {
        Some(tr_static(
            "An AMPINEL USB reading cannot feed a software sensor.",
        ))
    } else if id.starts_with("farbwerk-usb/") {
        Some(tr_static(
            "A farbwerk USB reading cannot feed a software sensor.",
        ))
    } else if id.starts_with("farbwerk360/") && id.contains("/soft") {
        Some(tr_static(
            "A farbwerk 360 software sensor cannot feed another software sensor.",
        ))
    } else {
        None
    }
}

pub fn can_feed_device(id: &str) -> bool {
    feed_problem(id).is_none()
}

pub fn offered_to_software_sensors(sensor: &HostSensorInfo) -> bool {
    can_feed_device(&sensor.id)
        && software_sensor_unit(sensor.unit)
        && !crate::pumps::is_set_power(&sensor.id)
}

pub fn software_sensor_unit(unit: Unit) -> bool {
    is_temperature(unit)
        || is_flow(unit)
        || matches!(
            unit,
            Unit::Percent | Unit::Rpm | Unit::Watt | Unit::Number | Unit::Millibar
        )
}

pub fn difference_in_held_unit(value: f64, unit: Unit) -> f64 {
    match unit {
        Unit::Fahrenheit => value * 5.0 / 9.0,
        _ => value,
    }
}

pub fn fed_in_hundredths(unit: Unit) -> bool {
    is_temperature(unit) || unit == Unit::Percent
}

pub fn controller_reads(unit: Unit) -> bool {
    is_temperature(unit)
}

pub fn feeding_unit_all(host: &[HostSensorInfo], fed_by: &[Option<String>]) -> Vec<Option<Unit>> {
    SoftwareSensor::all()
        .map(|sensor| feeding_unit(sensor, host, fed_by))
        .collect()
}

pub fn feeding_unit(
    sensor: SoftwareSensor,
    host: &[HostSensorInfo],
    fed_by: &[Option<String>],
) -> Option<Unit> {
    let id = fed_by.get(sensor.index())?.as_ref()?;
    if !can_feed_device(id) {
        return None;
    }
    host.iter()
        .find(|host| &host.id == id)
        .map(|host| host.unit)
}

fn presentation(unit: Unit) -> (usize, f64) {
    unit.presentation()
}

pub fn device_folder(serial: &str, description: &str) -> String {
    let description = description.trim();
    if description.is_empty() {
        format!("OCTO ({serial})")
    } else {
        format!("OCTO ({description})")
    }
}

pub fn unlisted_software_sensors(
    device: Option<(&str, &Names)>,
    fed_by: &[Option<String>],
) -> Vec<ValueInfo> {
    let Some((root, names)) = device else {
        return Vec::new();
    };
    SoftwareSensor::all()
        .filter(|sensor| fed_by.get(sensor.index()).is_none_or(Option::is_none))
        .map(|sensor| {
            let name = names.get(NameSlot::SoftwareSensor(sensor));
            ValueInfo {
                id: format!("octo/soft{}", sensor.number()),
                path: vec![root.to_string(), tr("Sensor data")],
                title: name.clone(),
                name,
                unit: "",
                decimals: 1,
                scale: 100.0,
            }
        })
        .collect()
}

pub fn measured_decimals(id: &str, unit: Unit) -> usize {
    if id.starts_with("aquaero4/") && matches!(unit, Unit::Volt | Unit::Watt) {
        if unit == Unit::Watt && (id.ends_with("/heat1") || id.ends_with("/heat2")) {
            return 0;
        }
        return 1;
    }
    if id.starts_with("ampinel/") {
        return match unit {
            Unit::Millivolt | Unit::Milliampere => 0,
            Unit::Watt => 1,
            _ => 2,
        };
    }
    if id.starts_with("highflow-next/") {
        return match unit {
            Unit::Number | Unit::Watt => 0,
            Unit::LitrePerHour | Unit::Rational => 1,
            _ => 2,
        };
    }
    match leakshield_key(id) {
        Some("raw-pressure1" | "raw-pressure2") => return 2,
        Some("pump-time") => return 0,
        _ => {}
    }
    if (id.starts_with("farbwerk-usb/") || id.starts_with("farbwerk360/")) && unit == Unit::Celsius
    {
        return 2;
    }
    if id.starts_with("d5next/")
        || id.starts_with("aquastreamultimate/")
        || id.starts_with("aquastreamxt/")
        || id.starts_with("poweradjust3/")
        || id.starts_with("highflow-usb/")
    {
        return match unit {
            Unit::Rpm | Unit::Number | Unit::Milliampere | Unit::Millibar => 0,
            Unit::LitrePerHour if !id.starts_with("poweradjust3/") => 1,
            _ => 2,
        };
    }
    if id.starts_with("quadro/")
        || id.starts_with("aquaero/")
        || id.starts_with("aquaero-usb/")
        || id.starts_with("aquaero4/")
        || id.starts_with("leakshield/")
    {
        return match unit {
            Unit::Rpm | Unit::Number | Unit::Milliampere => 0,
            Unit::Volt | Unit::Ampere | Unit::Watt => 2,
            _ => 1,
        };
    }
    if unit == Unit::Number || id.starts_with("time/") || id.starts_with("coldplate/") {
        0
    } else {
        1
    }
}

pub fn host_text(hundredths: Option<i64>, unit: Unit) -> String {
    let decimals = match unit {
        Unit::Percent => 1,
        other => other.presentation().0,
    };
    let number = match hundredths {
        Some(value) => format!("{:.decimals$}", value as f64 / 100.0),
        None => NO_VALUE.to_string(),
    };
    format!("{number} {}", unit.symbol()).trim_end().to_string()
}

pub fn held_text(raw: i16, code: u8) -> String {
    let places = places_held(code);
    if let Some(unit) = unit_held(code) {
        return host_text(
            Some(i64::from(raw) * 10_i64.pow(2 - u32::from(places))),
            unit,
        );
    }
    let number = f64::from(raw) / 10f64.powi(i32::from(places));
    let symbol = if code == 8 { " µS/cm" } else { "" };
    format!("{number:.*}{symbol}", usize::from(places))
}

fn aquaero4_level(id: &str, unit: Unit) -> bool {
    unit == Unit::Number && id.starts_with("aquaero4/") && id.ends_with("/tubemeter/level")
}

pub fn measured_symbol(id: &str, unit: Unit) -> &'static str {
    if aquaero4_level(id, unit) {
        return "mm";
    }
    match leakshield_key(id) {
        Some("filled" | "capacity") => return "ml",
        Some("volume-change") => return "ml/h",
        Some("pressure-change") => return "mbar/min",
        _ => {}
    }
    if unit == Unit::Number
        && id.starts_with("hwmon/leakshield")
        && (id.contains("/volume") || id.contains("/filled"))
    {
        return "ml";
    }
    if unit == Unit::Rational
        && (id.starts_with("hwmon/") || id.starts_with("highflow-next/"))
        && id.contains("/conductivity")
    {
        "µS/cm"
    } else {
        unit.symbol()
    }
}

/// The unit of a reading. Of some, only the id says it. None if there is no such unit to choose.
pub fn measured_unit(id: &str, unit: Unit) -> Option<Unit> {
    let symbol = measured_symbol(id, unit);
    if symbol == unit.symbol() {
        return Some(unit);
    }
    Unit::ALL.into_iter().find(|other| other.symbol() == symbol)
}

pub fn measured_text(hundredths: Option<i64>, id: &str, unit: Unit) -> String {
    let decimals = measured_decimals(id, unit);
    let number = match hundredths {
        Some(value) => format!("{:.decimals$}", value as f64 / 100.0),
        None => NO_VALUE.to_string(),
    };
    format!("{number} {}", measured_symbol(id, unit))
        .trim_end()
        .to_string()
}

pub fn catalogue(
    host: &[HostSensorInfo],
    device: Option<(&str, &Names)>,
    fed_by: &[Option<String>],
) -> Vec<ValueInfo> {
    let mut values = Vec::new();
    // i18n: the folder of the values that are measured in the computer itself
    let computer = tr("This computer");
    for sensor in host {
        if sensor.id.starts_with(STATE_PREFIX) {
            continue;
        }
        let (mut decimals, mut scale) = presentation(sensor.unit);
        if raw_output(&sensor.id) {
            scale = f64::from(u16::MAX);
        } else if aquaero4_level(&sensor.id, sensor.unit) {
            scale = 52.0;
        } else if sensor.id.starts_with("ampinel/") {
            scale = match sensor.unit {
                Unit::Watt => 750.0,
                Unit::Ampere => 60.0,
                Unit::Millivolt => 13_000.0,
                Unit::Milliampere => 10_000.0,
                _ => scale,
            };
        }
        let made_here = sensor.id.starts_with("remote/")
            || sensor.id.starts_with("virtual/")
            || sensor.id.starts_with("input/")
            || of_an_automation(&sensor.id);
        if !made_here {
            decimals = measured_decimals(&sensor.id, sensor.unit);
        }
        let mut path = vec![computer.clone()];
        let title = if sensor.id.starts_with("remote/") {
            path = vec![tr("Values from Home Assistant")];
            sensor.name.clone()
        } else if sensor.id.starts_with("virtual/") {
            path.push(tr("Virtual Sensors"));
            sensor.name.clone()
        } else if sensor.id.starts_with("input/") {
            path.push(tr("Input Values"));
            sensor.name.clone()
        } else if sensor.id.starts_with("output/") {
            path.push(tr("Output Actions"));
            sensor.name.clone()
        } else if sensor.id.starts_with("hotkey/") {
            path.push(tr("Hotkeys"));
            sensor.name.clone()
        } else if let Some(hardware) = sensor.folder.last() {
            path.extend(sensor.folder.iter().cloned());
            // i18n: a value of the computer on its own: {0} is what it measures (a processor, a
            // i18n: drive, "Time"), {1} the value's name
            trf("{0}: {1}", &[hardware, &sensor.name])
        } else {
            path.push(tr("Hardware Monitor"));
            sensor.name.clone()
        };
        values.push(ValueInfo {
            id: format!("host/{}", sensor.id),
            path,
            name: sensor.name.clone(),
            title,
            unit: measured_symbol(&sensor.id, sensor.unit),
            decimals,
            scale,
        });
    }

    let Some((root, names)) = device else {
        return values;
    };
    let root = root.to_string();
    let folder = |name: &str| vec![root.clone(), name.to_string()];

    for sensor in TemperatureSensor::all() {
        let name = names.get(NameSlot::TemperatureSensor(sensor));
        values.push(ValueInfo {
            id: format!("octo/sensor{}", sensor.number()),
            path: folder(&tr("Temperature sensors")),
            title: name.clone(),
            name,
            unit: "°C",
            decimals: 1,
            scale: 50.0,
        });
    }

    let sensor_data = [
        ("octo/flow", names.get(NameSlot::Flow), "l/h", 1, 300.0),
        ("octo/supply", "VCC".to_string(), "V", 1, 13.0),
        ("octo/total-current", tr("Total current"), "A", 1, 10.0),
        ("octo/total-power", tr("Total power"), "W", 1, 100.0),
    ];
    for (id, name, unit, decimals, scale) in sensor_data {
        values.push(ValueInfo {
            id: id.to_string(),
            path: folder(&tr("Sensor data")),
            title: name.clone(),
            name,
            unit,
            decimals,
            scale,
        });
    }
    for sensor in SoftwareSensor::all() {
        if fed_by.get(sensor.index()).is_none_or(Option::is_none) {
            continue;
        }
        let name = names.get(NameSlot::SoftwareSensor(sensor));
        let unit = feeding_unit(sensor, host, fed_by).map(held_unit);
        let scale = unit.map_or(100.0, |unit| presentation(unit).1);
        values.push(ValueInfo {
            id: format!("octo/soft{}", sensor.number()),
            path: folder(&tr("Sensor data")),
            title: name.clone(),
            name,
            unit: unit.map_or("", Unit::symbol),
            decimals: 1,
            scale,
        });
    }

    for fan in Fan::all() {
        let fan_name = names.get(NameSlot::Fan(fan));
        for value in FanValue::ALL {
            let (unit, decimals, scale) = match value {
                FanValue::Speed => ("rpm", 0, 2000.0),
                FanValue::Output => ("%", 1, 100.0),
                FanValue::Voltage => ("V", 1, 13.0),
                FanValue::Current => ("A", 1, 2.0),
                FanValue::Power => ("W", 1, 25.0),
                FanValue::Torque => ("Ncm", 0, 20.0),
            };
            values.push(ValueInfo {
                id: format!("octo/fan{}/{}", fan.number(), value.key()),
                path: vec![root.clone(), tr("Fans"), fan_name.clone()],
                name: value.name().to_string(),
                title: value.title(&fan_name),
                unit,
                decimals,
                scale,
            });
        }
    }
    for sensor in host {
        let Some(id) = sensor.id.strip_prefix(STATE_PREFIX) else {
            continue;
        };
        if !id.starts_with("octo/") {
            continue;
        }
        let (decimals, scale) = presentation(sensor.unit);
        values.push(ValueInfo {
            id: id.to_string(),
            path: vec![root.clone()],
            name: sensor.name.clone(),
            title: sensor.name.clone(),
            unit: sensor.unit.symbol(),
            decimals,
            scale,
        });
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_aquaero4_reports_whole_watts_of_heat_and_tenths_for_pump_power() {
        let sensors = ["heat1", "heat2", "aquastream1/power"].map(|key| HostSensorInfo {
            id: format!("aquaero4/0123456789abcdef/{key}"),
            name: key.to_owned(),
            unit: Unit::Watt,
            folder: Vec::new(),
        });
        let values = catalogue(&sensors, None, &[]);
        assert_eq!(values[0].text(Some(287.0)), "287 W");
        assert_eq!(values[1].text(Some(0.0)), "0 W");
        assert_eq!(values[2].text(Some(4.8)), "4.8 W");
    }

    #[test]
    fn an_aquaero4_tubemeter_bar_has_room_for_the_measured_level() {
        let sensors = ["tubemeter/level", "alarms"].map(|key| HostSensorInfo {
            id: format!("aquaero4/0123456789abcdef/{key}"),
            name: key.to_owned(),
            unit: Unit::Number,
            folder: Vec::new(),
        });
        let values = catalogue(&sensors, None, &[]);
        assert_eq!(values[0].unit, "mm");
        assert_eq!(values[0].scale, 52.0);
        assert_eq!(values[1].scale, 10.0);
        assert_eq!(
            measured_text(Some(5300), &sensors[0].id, Unit::Number),
            "53 mm"
        );
    }

    #[test]
    fn a_leakshield_counts_its_pump_time_in_whole_seconds() {
        let id = "leakshield/0123456789abcdef/pump-time";
        assert_eq!(measured_text(Some(9500), id, Unit::Second), "95 s");
    }

    #[test]
    fn a_value_sent_to_the_octo_reads_as_it_was_fed() {
        for (fed, unit) in [
            (4250.0, Unit::Rpm),
            (42.25, Unit::Percent),
            (150.5, Unit::LitrePerHour),
        ] {
            let raw = (fed * 10_f64.powi(places_sent(unit).into())) as i16;
            let hundredths = (fed * 100.0) as i64;
            assert_eq!(
                held_text(raw, unit_code(unit)),
                host_text(Some(hundredths), unit)
            );
        }
        assert_eq!(held_text(1505, 6), "150.5 l/h");
    }

    #[test]
    fn a_held_reading_keeps_the_unit_the_device_reports_with_it() {
        assert_eq!(held_text(1590, 4), "1590 rpm");
        assert_eq!(held_text(5341, 3), "53.4 °C");
        assert_eq!(held_text(1234, 5), "12.3 %");
        assert_eq!(held_text(5342, 6), "534.2 l/h");
        assert_eq!(held_text(45, 7), "45.0 W");
        assert_eq!(held_text(123, 8), "12.3 µS/cm");
        assert_eq!(held_text(1013, 0), "1013");
        assert_eq!(held_text(1013, 99), "1013");
        for unit in Unit::ALL {
            assert_eq!(unit_held(unit_code(unit)), Some(held_unit(unit)));
        }
    }

    #[test]
    fn a_window_and_a_service_of_other_versions_read_each_others_samples() {
        use crate::{Event, MOST_EVENT_LINE, read_message, write_message};

        #[derive(Debug, PartialEq, serde::Deserialize)]
        #[serde(
            tag = "type",
            rename_all = "kebab-case",
            rename_all_fields = "kebab-case"
        )]
        enum Older {
            Sample(OlderSample),
            History { samples: Vec<OlderSample> },
        }
        #[derive(Debug, PartialEq, serde::Deserialize)]
        struct OlderSample {
            time: u64,
            report: Option<String>,
            host: Vec<Option<i64>>,
        }

        let sample = Sample {
            octo_save_pending: false,
            time: 10,
            report: None,
            units: vec![(1, Unit::Millibar), (16, Unit::Rpm)],
            fine: Default::default(),
            host: vec![Some(5)],
        };
        let older = || OlderSample {
            time: 10,
            report: None,
            host: vec![Some(5)],
        };
        let history = Event::History {
            samples: vec![sample.clone()],
        };
        for (event, expected) in [
            (Event::Sample(sample), Older::Sample(older())),
            (
                history,
                Older::History {
                    samples: vec![older()],
                },
            ),
        ] {
            let mut line = Vec::new();
            write_message(&mut line, &event).unwrap();
            let read: Option<Event> = read_message(&line[..], MOST_EVENT_LINE).unwrap();
            assert_eq!(read, Some(event));
            let read: Option<Older> = read_message(&line[..], MOST_EVENT_LINE).unwrap();
            assert_eq!(read, Some(expected));
        }

        let line = br#"{"type":"sample","time":10,"report":null,"host":[5]}"#;
        let read: Option<Event> = read_message(&line[..], MOST_EVENT_LINE).unwrap();
        assert!(matches!(read, Some(Event::Sample(sample)) if sample.units.is_empty()));
    }
}
