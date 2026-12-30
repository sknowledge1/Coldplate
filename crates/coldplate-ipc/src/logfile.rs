use std::collections::HashSet;
use std::fmt::Write as _;

pub mod recorded;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogFile {
    #[default]
    Csv,
    Xml,
}

impl LogFile {
    pub fn of_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".xml") {
            Self::Xml
        } else {
            Self::Csv
        }
    }
}

/// How a file is laid out. An export saved before there was a choice keeps Coldplate's own layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    #[default]
    Coldplate,
    Windows,
}

impl Layout {
    pub fn is_own(&self) -> bool {
        *self == Self::Coldplate
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CsvTime {
    #[default]
    Unix,
    Iso8601,
    Local,
}

/// One line of a chart: every reading of a value of a log in a stretch of time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartSeries {
    pub log: String,
    pub value: String,
    pub name: String,
    pub unit: String,
    pub from: u64,
    pub to: u64,
    pub factor: f64,
    pub offset: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CsvColumn {
    pub id: String,
    pub heading: String,
    pub factor: f64,
    pub offset: f64,
}

impl CsvColumn {
    pub fn sensor(
        id: String,
        info: Option<&crate::values::ValueInfo>,
        (factor, offset): (f64, f64),
        show_id: bool,
    ) -> Self {
        let mut name = info.map_or_else(
            || crate::i18n::tr("Unavailable sensor"),
            |info| info.title.clone(),
        );
        // The OCTO's folder can include its serial number. Its title names just the reading.
        if id.starts_with("octo/") {
            name = format!("OCTO: {name}");
        }
        if show_id {
            let _ = write!(name, " [{:08x}]", crate::short_hash(&id));
        }
        let heading = csv_column(&name, info.map_or("", |info| info.unit));
        Self {
            id,
            heading,
            factor,
            offset,
        }
    }
}

pub fn csv_column(name: &str, unit: &str) -> String {
    if unit.is_empty() {
        name.to_string()
    } else {
        format!("{name} ({unit})")
    }
}

pub fn unique_columns(
    columns: impl IntoIterator<Item = impl AsRef<str>>,
) -> impl Iterator<Item = String> {
    let mut used = HashSet::from([String::from("time")]);
    columns.into_iter().map(move |name| {
        let column = unique_column(name.as_ref(), &used);
        used.insert(column.clone());
        column
    })
}

pub fn unique_column(name: &str, used: &HashSet<String>) -> String {
    let mut column = name.to_owned();
    let mut n = 2;
    while used.contains(&column) {
        column = format!("{name} #{n}");
        n += 1;
    }
    column
}

pub fn csv_heading(columns: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut text = String::from("time");
    for column in unique_columns(columns) {
        let _ = write!(text, ",\"{}\"", column.replace('"', "\"\""));
    }
    text.push('\n');
    text
}

pub fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn xml_begin(from: u64, to: u64) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<coldplate-log from=\"{from}\" to=\"{to}\">\n"
    )
}

pub fn xml_series(log: &str, id: &str, name: &str, unit: &str) -> String {
    format!(
        "  <series log=\"{}\" id=\"{}\" name=\"{}\" unit=\"{}\">\n",
        escaped(log),
        escaped(id),
        escaped(name),
        escaped(unit),
    )
}

pub fn xml_value(time: u64, value: impl std::fmt::Display) -> String {
    format!("    <value time=\"{time}\">{value}</value>\n")
}

pub const XML_SERIES_END: &str = "  </series>\n";
pub const XML_END: &str = "</coldplate-log>\n";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::ValueInfo;

    #[test]
    fn csv_names_follow_renames_but_the_optional_id_stays_and_the_serial_is_private() {
        let mut fan = ValueInfo {
            id: "octo/fan1/speed".into(),
            path: vec![crate::values::device_folder("12345-10000", "")],
            title: "Pump, \"A\"".into(),
            name: "Speed".into(),
            unit: "rpm",
            decimals: 0,
            scale: 2000.,
        };
        let heading = |info: &ValueInfo, ids| {
            CsvColumn::sensor(info.id.clone(), Some(info), (1., 0.), ids).heading
        };
        assert_eq!(
            csv_heading([heading(&fan, false)]),
            "time,\"OCTO: Pump, \"\"A\"\" (rpm)\"\n"
        );
        let before = heading(&fan, true);
        fan.title = "Radiator".into();
        assert_eq!(
            before.replace("Pump, \"A\"", "Radiator"),
            heading(&fan, true)
        );
        assert!(before.contains('['));
        assert!(!before.contains("12345-10000"));
    }
}
