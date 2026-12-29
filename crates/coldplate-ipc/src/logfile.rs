use std::fmt::Write as _;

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

pub fn csv_column(name: &str, unit: &str) -> String {
    if unit.is_empty() {
        name.to_string()
    } else {
        format!("{name} ({unit})")
    }
}

pub fn csv_heading(columns: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let mut text = String::from("time");
    for column in columns {
        let _ = write!(text, ",\"{}\"", column.as_ref().replace('"', "\"\""));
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
