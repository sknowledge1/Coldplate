//! Automatic exports laid out as the Windows software writes them.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::Path;

use coldplate_ipc::ExportFormat;
use coldplate_ipc::logfile::recorded::{self, IDENTIFIER, NO_TIME, NO_VALUE, Point};

use super::{Column, Outcome, Row, free_name, heading_cells};
use crate::stamp::Clock;

impl Row {
    fn identifier(&self) -> String {
        recorded::identifier(&self.id, self.serial.as_deref())
    }

    fn title(&self) -> &str {
        match &self.column {
            Column::Known { .. } => &self.title,
            Column::Unfed { name, .. } => name,
            Column::Missing => &self.name,
        }
    }

    fn device(&self) -> &'static str {
        match (&self.column, &self.serial) {
            (Column::Missing, _) => "",
            (_, Some(_)) => recorded::OCTO,
            _ => recorded::COMPUTER,
        }
    }

    fn kind(&self) -> &'static str {
        self.column
            .labels()
            .map_or("", |(_, unit)| recorded::kind(unit, self.decimal))
    }

    /// Whether this column of a file is still this sensor's. Without its device only the value counts.
    fn is_under(&self, identifier: &str, title: &str, kind: &str) -> bool {
        match &self.column {
            Column::Known { .. } => {
                identifier == self.identifier() && title == self.title() && kind == self.kind()
            }
            Column::Unfed { .. } => identifier == self.identifier() && title == self.title(),
            Column::Missing => {
                let place = |text: &str| text.splitn(3, ':').nth(2).map(str::to_owned);
                let own = self.identifier();
                identifier == own
                    || (own.starts_with("octo:")
                        && identifier.starts_with("octo:")
                        && place(identifier) == place(&own))
            }
        }
    }
}

fn shown(value: Option<f64>) -> String {
    value.map_or_else(|| NO_VALUE.to_string(), |value| value.to_string())
}

fn known(row: &Row) -> Option<f64> {
    row.value.filter(|_| row.column.labels().is_some())
}

/// The values for a file with these three head lines, or none if it is another file.
fn values(head: &[String], rows: &[Row]) -> Option<Vec<Option<f64>>> {
    let cells: Vec<Vec<String>> = head.iter().map(|line| heading_cells(line, ';')).collect();
    let [identifiers, titles, kinds] = cells.as_slice() else {
        return None;
    };
    // The time stands first, and every line ends with a semicolon.
    let whole =
        |line: &[String]| line.len() == rows.len() + 2 && line.last().is_some_and(String::is_empty);
    if !cells.iter().all(|line| whole(line))
        || [&identifiers[0], &titles[0], &kinds[0]]
            != [IDENTIFIER.trim_end_matches(';'), "Time", "DATETIME"]
    {
        return None;
    }
    rows.iter()
        .enumerate()
        .map(|(place, row)| {
            let place = place + 1;
            let kind = &kinds[place];
            row.is_under(&identifiers[place], &titles[place], kind)
                .then(|| known(row).filter(|_| kind == row.kind()))
        })
        .collect()
}

fn head_of(path: &Path) -> io::Result<Vec<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut file = BufReader::new(file);
    let mut head = Vec::new();
    for _ in 0..3 {
        let mut line = String::new();
        if file.read_line(&mut line)? == 0 {
            break;
        }
        head.push(line.trim_end_matches(['\r', '\n']).to_string());
    }
    Ok(head)
}

pub(super) fn append(
    path: &Path,
    time: u64,
    at: i64,
    rows: &[Row],
    waits: impl Fn(bool) -> bool,
) -> io::Result<Outcome> {
    let head = head_of(path)?;
    let old = values(&head, rows);
    if waits(head.is_empty())
        && old.is_none()
        && rows.iter().any(|row| row.column.labels().is_none())
    {
        return Ok(Outcome::Waiting);
    }
    if old.is_none() && !head.is_empty() {
        fs::rename(path, free_name(path, time))?;
    }
    let mut text = String::new();
    let values = old.unwrap_or_else(|| {
        let line = |first: &str, cells: Vec<String>| {
            recorded::line(std::iter::once(first.to_string()).chain(cells))
        };
        text.push_str(&line(
            IDENTIFIER.trim_end_matches(';'),
            rows.iter().map(Row::identifier).collect(),
        ));
        text.push_str(&line(
            "Time",
            rows.iter().map(|row| row.title().to_string()).collect(),
        ));
        text.push_str(&line(
            "DATETIME",
            rows.iter().map(|row| row.kind().to_string()).collect(),
        ));
        rows.iter().map(known).collect()
    });
    text.push_str(&recorded::line(
        std::iter::once(Clock::World.row(at)).chain(values.into_iter().map(shown)),
    ));
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_data()?;
    Ok(Outcome::Written)
}

pub(super) fn whole(name: &str, format: ExportFormat, at: i64, rows: &[Row]) -> String {
    let time = Clock::World.point(at);
    let written = Clock::World.written(at);
    let cells: Vec<(String, String)> = rows
        .iter()
        .map(|row| (shown(known(row)), row.identifier()))
        .collect();
    let points = rows.iter().zip(&cells).map(|(row, (value, path))| {
        let there = value != NO_VALUE;
        Point {
            time: if there { &time } else { NO_TIME },
            value,
            name: row.title(),
            unit: row
                .column
                .labels()
                .filter(|_| there)
                .map_or("", |(_, unit)| unit),
            decimal: row.decimal,
            device: row.device(),
            path,
        }
    });
    if format == ExportFormat::Json {
        return recorded::json(name, &written, points);
    }
    let mut text = recorded::xml_begin(name, &written);
    for point in points {
        text.push_str(&recorded::xml_point(&point));
    }
    text.push_str(recorded::XML_END);
    text
}
