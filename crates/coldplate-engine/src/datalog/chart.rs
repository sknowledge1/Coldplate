use std::fs::File;
use std::io::{self, BufRead as _, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use coldplate_ipc::i18n::tr;
use coldplate_ipc::logfile::{ChartSeries, LogFile, recorded};

use super::{LogFiles, files_in, holds_some};
use crate::stamp::{self, Clock};

/// The readings of some series of one log, row after row.
struct Rows<'a> {
    files: &'a LogFiles,
    left: std::vec::IntoIter<(u64, PathBuf)>,
    /// The place of each series in the chart, and the series.
    series: Vec<(usize, &'a ChartSeries)>,
    open: Option<(BufReader<File>, Vec<Option<usize>>)>,
}

type Row = (u64, Vec<(usize, f64)>);

impl<'a> Rows<'a> {
    fn new(files: &'a LogFiles, series: Vec<(usize, &'a ChartSeries)>) -> io::Result<Self> {
        let from = series.iter().map(|(_, one)| one.from).min().unwrap_or(0);
        let to = series.iter().map(|(_, one)| one.to).max().unwrap_or(0);
        let mut left = files_in(&files.dir)?;
        left.retain(|(started, _)| holds_some(*started, from, to));
        Ok(Self {
            files,
            left: left.into_iter(),
            series,
            open: None,
        })
    }

    fn read(&mut self) -> io::Result<Option<Row>> {
        let mut line = String::new();
        loop {
            line.clear();
            let Some((input, places)) = &mut self.open else {
                let Some((_, path)) = self.left.next() else {
                    return Ok(None);
                };
                let mut input = BufReader::new(File::open(path)?);
                if self.files.retired.load(Ordering::Acquire) {
                    return Err(io::Error::other(tr("The data log was removed.")));
                }
                // Each change of sources starts another file, possibly in a different order.
                input.read_line(&mut line)?;
                let ids: Vec<&str> = line.trim_end().split(',').collect();
                let places = self
                    .series
                    .iter()
                    .map(|(_, one)| ids.iter().skip(1).position(|id| *id == one.value))
                    .map(|place| place.map(|place| place + 1))
                    .collect();
                self.open = Some((input, places));
                continue;
            };
            input.read_line(&mut line)?;
            if !line.ends_with('\n') {
                self.open = None;
                continue;
            }
            let fields: Vec<&str> = line.trim_end().split(',').collect();
            let Some(time) = fields.first().and_then(|time| time.parse::<u64>().ok()) else {
                continue;
            };
            let values: Vec<(usize, f64)> = places
                .iter()
                .zip(&self.series)
                .filter(|(_, (_, one))| (one.from..=one.to).contains(&time))
                .filter_map(|(place, (index, one))| {
                    let reading = fields.get((*place)?)?.parse::<f64>().ok()?;
                    Some((*index, reading * one.factor + one.offset))
                })
                .collect();
            if !values.is_empty() {
                return Ok(Some((time, values)));
            }
        }
    }
}

pub(crate) fn shown(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn milliseconds(time: u64) -> i64 {
    i64::try_from(time).unwrap_or(0).saturating_mul(1000)
}

/// Every reading of the chart as the Windows software writes it. The first value of each pair of
/// `logs` names the log. Only the CSV has the decimal sign of the region, which `comma` tells.
pub(crate) fn export_chart(
    logs: &[(String, LogFiles)],
    path: &Path,
    format: LogFile,
    name: &str,
    comma: bool,
    series: &[ChartSeries],
) -> io::Result<()> {
    let mut out = BufWriter::new(File::create(path)?);
    match format {
        LogFile::Csv => write_rows(&mut out, logs, comma, series)?,
        LogFile::Xml => {
            out.write_all(
                recorded::log_begin(name, &Clock::Local.written(stamp::now())).as_bytes(),
            )?;
            for one in series {
                let Some((_, files)) = logs.iter().find(|(log, _)| *log == one.log) else {
                    continue;
                };
                files.readings(&one.value, one.from, one.to, |time, reading| {
                    let point = recorded::log_point(
                        &Clock::Local.point(milliseconds(time)),
                        &shown(reading * one.factor + one.offset),
                        &one.name,
                        &one.unit,
                    );
                    out.write_all(point.as_bytes())
                })?;
            }
            out.write_all(recorded::LOG_END.as_bytes())?;
        }
    }
    out.flush()
}

fn write_rows(
    out: &mut impl io::Write,
    logs: &[(String, LogFiles)],
    comma: bool,
    series: &[ChartSeries],
) -> io::Result<()> {
    let head = |first: [&str; 2], cells: Vec<&str>| recorded::line(first.into_iter().chain(cells));
    let names = series.iter().map(|one| one.name.as_str()).collect();
    out.write_all(head(["Id", "Time"], names).as_bytes())?;
    let kinds = series.iter().map(|one| recorded::kind(&one.unit)).collect();
    out.write_all(head(["ID", "TIME"], kinds).as_bytes())?;

    let mut sources = Vec::new();
    for (log, files) in logs {
        let own = series.iter().enumerate().filter(|(_, one)| one.log == *log);
        let mut rows = Rows::new(files, own.collect())?;
        if let Some(first) = rows.read()? {
            sources.push((first, rows));
        }
    }
    let mut number = 0u64;
    let mut cells = vec![String::new(); series.len()];
    while let Some(time) = sources.iter().map(|((time, _), _)| *time).min() {
        cells.iter_mut().for_each(String::clear);
        let mut place = 0;
        while place < sources.len() {
            let (row, rows) = &mut sources[place];
            if row.0 != time {
                place += 1;
                continue;
            }
            for (index, value) in &row.1 {
                let text = shown(*value);
                cells[*index] = if comma { text.replace('.', ",") } else { text };
            }
            if let Some(next) = rows.read()? {
                *row = next;
                place += 1;
            } else {
                sources.swap_remove(place);
            }
        }
        write!(out, "{number};{};", Clock::Local.row(milliseconds(time)))?;
        for cell in &cells {
            write!(out, "{cell};")?;
        }
        out.write_all(recorded::LINE.as_bytes())?;
        number += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datalog::DataLog;

    const START: u64 = 1_700_000_000;

    fn series(log: &str, value: &str, unit: &str) -> ChartSeries {
        ChartSeries {
            log: log.into(),
            value: value.into(),
            name: format!("The {value}"),
            unit: unit.into(),
            from: START,
            to: START + 10,
            factor: 1.0,
            offset: 0.0,
        }
    }

    #[test]
    fn a_chart_of_two_logs_has_one_row_for_each_time_and_every_reading() {
        let dir = tempfile::tempdir().unwrap();
        let mut fast = DataLog::new(dir.path().join("fast"));
        let mut slow = DataLog::new(dir.path().join("slow"));
        let ids = ["a", "b"].map(str::to_string);
        for second in 0..=20 {
            let a = (second != 1).then_some(20.5 + second as f64);
            fast.record(START + second, 1, &ids, &[a, Some(500.0)])
                .unwrap();
            if second % 4 == 0 {
                slow.record(START + second, 4, &["c".to_string()], &[Some(1.0)])
                    .unwrap();
            }
        }
        let logs = [
            ("fast".to_string(), fast.files_to_read()),
            ("slow".to_string(), slow.files_to_read()),
        ];
        let mut lines = vec![
            series("fast", "a", "°C"),
            series("slow", "c", "l/h"),
            series("fast", "b", "rpm"),
        ];
        lines[2].from = START + 1;
        lines[2].to = START + 9;
        lines[1].factor = 2.0;
        let path = dir.path().join("chart.csv");
        let export = |lines: &[ChartSeries], format, comma| {
            export_chart(&logs, &path, format, "Chart", comma, lines).unwrap();
            std::fs::read_to_string(&path).unwrap()
        };
        let time = |second: u64| Clock::Local.row(milliseconds(START + second));
        let row = |number, second, cells| format!("{number};{};{cells}", time(second));
        let text = export(&lines, LogFile::Csv, false);
        let rows: Vec<&str> = text.split_terminator("\r\n").collect();
        assert_eq!(rows[0], "Id;Time;The a;The c;The b;");
        assert_eq!(rows[1], "ID;TIME;TEMPERATURE_C;FLOW_LH;RPM;");
        assert_eq!(rows[2], row(0, 0, "20.5;2;;"));
        assert_eq!(rows[3], row(1, 1, ";;500;"));
        assert_eq!(rows[6], row(4, 4, "24.5;2;500;"));
        assert_eq!(rows[12], row(10, 10, "30.5;;;"));
        assert_eq!(rows.len(), 13);
        let german = export(&lines, LogFile::Csv, true);
        assert_eq!(german.lines().nth(2).unwrap(), row(0, 0, "20,5;2;;"));

        let text = export(&lines[..1], LogFile::Xml, true);
        assert!(text.contains("  <name>Chart</name>\r\n"));
        let first = format!(
            "      <t>{}</t>\r\n      <value>20.5</value>\r\n      \
             <name>The a</name>\r\n      <unit>°C</unit>\r\n    </LogDataSet>\r\n",
            Clock::Local.point(milliseconds(START))
        );
        assert!(text.contains(&first), "{text}");
        assert_eq!(text.matches("<LogDataSet>").count(), 10);
    }
}
