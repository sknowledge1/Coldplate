//! The files the Windows software writes: their head lines, names and codes.

use std::fmt::Write as _;

use super::escaped;
use crate::Unit;

/// How an automatic CSV file begins.
pub const IDENTIFIER: &str = "Identifier;";
pub const LINE: &str = "\r\n";
pub const OCTO: &str = "OCTO";
/// The device of every value that comes from the computer.
pub const COMPUTER: &str = "System";
pub const NO_VALUE: &str = "NaN";
pub const NO_TIME: &str = "0001-01-01T00:00:00.000";

/// One value as these files name it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Point<'a> {
    pub time: &'a str,
    pub value: &'a str,
    pub name: &'a str,
    pub unit: &'a str,
    pub kind: &'a str,
    pub device: &'a str,
    pub path: &'a str,
}

/// Where the Windows software finds a value of the OCTO.
pub fn octo_path(value: &str) -> Option<String> {
    let numbered = |rest: &str, prefix: &str| {
        rest.strip_prefix(prefix)?
            .parse::<usize>()
            .ok()
            .filter(|number| *number >= 1)
            .map(|number| number - 1)
    };
    let rest = value.strip_prefix("octo/")?;
    let path = match rest {
        "flow" => "flow",
        "total-power" => "power",
        "supply" => "vcc",
        "total-current" => "current",
        "profile" => "currentProfile",
        "alarm" => "alarm\\alarmLevel",
        _ => {
            if let Some(index) = numbered(rest, "sensor") {
                return Some(format!("temperatures\\{index}"));
            }
            if let Some(index) = numbered(rest, "soft") {
                return Some(format!("sensors\\{index}"));
            }
            let (fan, key) = rest.split_once('/')?;
            let key = match key {
                "speed" => "speed",
                "output" => "power",
                "voltage" => "voltage",
                "current" => "current",
                "power" => "performance",
                _ => return None,
            };
            return Some(format!("fans\\{}\\{key}", numbered(fan, "fan")?));
        }
    };
    Some(path.to_string())
}

/// The serial number as one number: 12345-54321 is 12345 * 65536 + 54321.
fn whole_serial(serial: &str) -> Option<u64> {
    let (first, second) = serial.split_once('-')?;
    let part = |text: &str| text.parse::<u16>().ok().map(u64::from);
    Some((part(first)? << 16) | part(second)?)
}

/// A value the Windows software does not know keeps its ID.
pub fn identifier(value: &str, serial: Option<&str>) -> String {
    match octo_path(value) {
        Some(path) => {
            let serial = serial.and_then(whole_serial).unwrap_or(0);
            format!("octo:{serial}:data\\{path}")
        }
        None => value.to_string(),
    }
}

/// The code for a value shown with this text for its unit. Metre and minute share one,
/// so the unit the value is held in decides where it is known.
pub fn kind(shown: &str, held: Option<Unit>) -> &'static str {
    // The window spells these units out.
    let shown = match shown {
        "l/min" => Unit::LitrePerMinute.symbol(),
        "gal/h" => Unit::GallonPerHour.symbol(),
        "gal/min" => Unit::GallonPerMinute.symbol(),
        shown => shown,
    };
    let fits = |unit: &Unit| unit.symbol() == shown;
    let unit = held
        .filter(fits)
        .or_else(|| Unit::ALL.into_iter().find(fits));
    unit.map_or("NUMBER", code)
}

fn code(unit: Unit) -> &'static str {
    match unit {
        Unit::Rational => "DECIMAL_NUMBER",
        Unit::Celsius => "TEMPERATURE_C",
        Unit::Fahrenheit => "TEMPERATURE_F",
        Unit::Kelvin => "KELVIN",
        Unit::LitrePerHour => "FLOW_LH",
        Unit::LitrePerMinute => "FLOW_LM",
        Unit::GallonPerHour => "FLOW_GALH",
        Unit::GallonPerMinute => "FLOW_GALM",
        Unit::Rpm => "RPM",
        Unit::Percent => "PERCENT",
        Unit::FramesPerSecond => "FPS",
        Unit::Milliwatt => "MILLI_WATT",
        Unit::Watt => "WATT",
        Unit::Kilowatt => "KILO_WATT",
        Unit::Millivolt => "VOLTAGE_MV",
        Unit::Volt => "VOLTAGE_V",
        Unit::Milliampere => "CURRENT_MA",
        Unit::Ampere => "CURRENT_A",
        Unit::Hertz => "FREQ_HZ",
        Unit::Kilohertz => "FREQ_KHZ",
        Unit::Megahertz => "FREQ_MHZ",
        Unit::Gigahertz => "FREQ_GHZ",
        Unit::Millisecond => "MILLI_SEC",
        Unit::Second => "SEC",
        Unit::Minute => "MINUTES",
        Unit::Hour => "HOURS",
        Unit::Day => "DAYS",
        Unit::Millibar => "P_MILLIBAR",
        Unit::Bar => "P_BAR",
        Unit::Times => "RATIO",
        Unit::MegabyteDecimal => "SIZE_MB",
        Unit::GigabyteDecimal => "SIZE_GB",
        Unit::MegabytePerSecond => "DATA_SPEED_MB_S",
        // The Windows software has no MiB and GiB. Its code for the others is not known.
        Unit::Number
        | Unit::Megabyte
        | Unit::Gigabyte
        | Unit::Terabyte
        | Unit::KilobytePerSecond
        | Unit::RelativeHumidity
        | Unit::Ohm
        | Unit::Kilohm
        | Unit::Megohm
        | Unit::Millimetre
        | Unit::Centimetre
        | Unit::Metre
        | Unit::Kilometre
        | Unit::Litre
        | Unit::MicrosiemensPerCentimetre => "NUMBER",
    }
}

/// One field. The Windows software writes names as they are, and one with a semicolon then moves
/// every column behind it. Only a name that would do so stands in quotes here.
pub fn cell(text: &str) -> String {
    if text.contains([';', '\n', '\r']) || text.starts_with('"') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

pub fn line(cells: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut text = String::new();
    for one in cells {
        let _ = write!(text, "{};", cell(one.as_ref()));
    }
    text.push_str(LINE);
    text
}

fn element(text: &mut String, name: &str, value: &str) {
    if value.is_empty() {
        let _ = write!(text, "      <{name} />{LINE}");
    } else {
        let _ = write!(text, "      <{name}>{}</{name}>{LINE}", escaped(value));
    }
}

const XML_FIRST: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n\
    <LogDataExport xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
    xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">\r\n";

/// The start of an automatic export.
pub fn xml_begin(name: &str, export_time: &str) -> String {
    format!(
        "{XML_FIRST}  <Name>{}</Name>{LINE}  <ExportTime>{export_time}</ExportTime>{LINE}  <Logdata>{LINE}",
        escaped(name)
    )
}

pub fn xml_point(point: &Point) -> String {
    let mut text = format!("    <LogDataSet>{LINE}");
    element(&mut text, "t", point.time);
    element(&mut text, "value", point.value);
    element(&mut text, "name", point.name);
    element(&mut text, "unit", point.unit);
    element(&mut text, "valueType", point_kind(point));
    element(&mut text, "device", point.device);
    element(&mut text, "DataSourcePath", point.path);
    let _ = write!(text, "    </LogDataSet>{LINE}");
    text
}

/// A value that is not there has no kind either.
fn point_kind<'a>(point: &Point<'a>) -> &'a str {
    if point.value == NO_VALUE {
        ""
    } else {
        point.kind
    }
}

pub const XML_END: &str = "  </Logdata>\r\n</LogDataExport>";

/// The start of an export from a log. Its names begin with small letters.
pub fn log_begin(name: &str, export_time: &str) -> String {
    format!(
        "{XML_FIRST}  <name>{}</name>{LINE}  <exportTime>{export_time}</exportTime>{LINE}  <logdata>{LINE}",
        escaped(name)
    )
}

/// The Windows software writes the name of a part of its program as the unit here.
pub fn log_point(time: &str, value: &str, name: &str, unit: &str) -> String {
    let mut text = format!("    <LogDataSet>{LINE}");
    element(&mut text, "t", time);
    element(&mut text, "value", value);
    element(&mut text, "name", name);
    element(&mut text, "unit", unit);
    let _ = write!(text, "    </LogDataSet>{LINE}");
    text
}

pub const LOG_END: &str = "  </logdata>\r\n</LogDataExport>";

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for sign in text.chars() {
        match sign {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' '..='~' if !matches!(sign, '"' | '&' | '\'' | '+' | '<' | '>' | '`') => {
                out.push(sign)
            }
            _ => {
                for unit in sign.encode_utf16(&mut [0; 2]) {
                    let _ = write!(out, "\\u{unit:04X}");
                }
            }
        }
    }
    out.push('"');
    out
}

pub fn json<'a>(
    name: &str,
    export_time: &str,
    points: impl IntoIterator<Item = Point<'a>>,
) -> String {
    let mut text = format!(
        "{{{LINE}  \"Name\": {},{LINE}  \"ExportTime\": {},{LINE}  \"Logdata\": [",
        quoted(name),
        quoted(export_time)
    );
    let mut any = false;
    for point in points {
        text.push_str(if any { ",\r\n" } else { LINE });
        any = true;
        let short = point.time.trim_end_matches('0').trim_end_matches('.');
        let short = if point.time.contains('.') {
            short
        } else {
            point.time
        };
        let value = if point.value == NO_VALUE {
            quoted(NO_VALUE)
        } else {
            point.value.to_string()
        };
        let fields = [
            ("time", quoted(short)),
            ("t", quoted(point.time)),
            ("value", value),
            ("name", quoted(point.name)),
            ("unit", quoted(point.unit)),
            ("valueType", quoted(point_kind(&point))),
            ("device", quoted(point.device)),
            ("DataSourcePath", quoted(point.path)),
        ];
        let _ = write!(text, "    {{{LINE}");
        for (place, (name, value)) in fields.iter().enumerate() {
            let end = if place + 1 < fields.len() { "," } else { "" };
            let _ = write!(text, "      \"{name}\": {value}{end}{LINE}");
        }
        text.push_str("    }");
    }
    if any {
        text.push_str("\r\n  ");
    }
    let _ = write!(text, "]{LINE}}}");
    text
}
