use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::Ordering;

use coldplate_ipc::i18n::tr;
use coldplate_ipc::logfile::{CsvColumn, CsvTime, csv_heading};

use super::{DELETED, LogFiles, files_in, holds_some};

pub fn csv_time(time: u64, format: CsvTime) -> String {
    if format != CsvTime::Unix
        && let Ok(seconds) = i64::try_from(time)
        && let Some(stamp) = chrono::DateTime::from_timestamp(seconds, 0)
    {
        if format == CsvTime::Iso8601 {
            return stamp.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        }
        return stamp
            .with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
    }
    time.to_string()
}

impl LogFiles {
    pub(crate) fn export_csv(
        &self,
        path: &Path,
        from: u64,
        to: u64,
        columns: &[CsvColumn],
        time: CsvTime,
    ) -> io::Result<()> {
        let mut out = BufWriter::new(File::create(path)?);
        out.write_all(csv_heading(columns.iter().map(|c| &c.heading)).as_bytes())?;
        for (start, path) in files_in(&self.dir)? {
            if !holds_some(start, from, to) {
                continue;
            }
            let mut input = BufReader::new(File::open(path)?);
            if self.retired.load(Ordering::Acquire) {
                return Err(io::Error::other(tr("The data log was removed.")));
            }
            // Each change of sources starts another file, possibly in a different order.
            let mut line = String::new();
            input.read_line(&mut line)?;
            let ids: Vec<_> = line.trim_end().split(',').skip(1).collect();
            let places: Vec<_> = columns
                .iter()
                .map(|c| ids.iter().position(|id| *id == c.id))
                .collect();
            loop {
                line.clear();
                input.read_line(&mut line)?;
                if !line.ends_with('\n') {
                    break;
                }
                let mut fields = line.trim_end().split(',');
                let Some(stamp) = fields.next().and_then(|t| t.parse::<u64>().ok()) else {
                    continue;
                };
                if !(from..=to).contains(&stamp) {
                    continue;
                }
                write!(out, "{}", csv_time(stamp, time))?;
                let values: Vec<_> = fields.collect();
                for (place, column) in places.iter().zip(columns) {
                    write!(out, ",")?;
                    let Some(&field) = place.and_then(|index| values.get(index)) else {
                        continue;
                    };
                    if field == DELETED || (column.factor == 1.0 && column.offset == 0.0) {
                        out.write_all(field.as_bytes())?;
                    } else if let Ok(value) = field.parse::<f64>() {
                        let shown = format!("{:.3}", value * column.factor + column.offset);
                        out.write_all(
                            shown.trim_end_matches('0').trim_end_matches('.').as_bytes(),
                        )?;
                    }
                }
                writeln!(out)?;
            }
        }
        out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datalog::DataLog;
    use coldplate_ipc::logfile::csv_column;

    #[test]
    fn a_stress_test_exports_every_two_second_sample_even_after_a_change_of_sensors() {
        let dir = tempfile::tempdir().unwrap();
        let mut log = DataLog::new(dir.path().join("log"));
        let ids: Vec<_> = (0..44).map(|n| format!("sensor{n}")).collect();
        let start = 1_700_000_000;
        for sample in 0..=1800 {
            let mut readings: Vec<_> = (0..44).map(|n| Some(f64::from(n + sample))).collect();
            if sample == 1 {
                readings[1] = None;
            }
            if sample == 2 {
                readings.fill(None);
            }
            log.record(start + 2 * sample as u64, 2, &ids, &readings)
                .unwrap();
        }
        log.delete(&ids[0], start + 6, start + 6).unwrap();
        log.record(
            start + 3602,
            2,
            &[ids[43].clone(), ids[0].clone()],
            &[Some(7.), Some(20.)],
        )
        .unwrap();
        let mut columns: Vec<_> = ids
            .into_iter()
            .enumerate()
            .map(|(n, id)| CsvColumn {
                heading: match n {
                    0 => csv_column("GPU Core", "°F"),
                    1 => csv_column("GPU Core", "%"),
                    2 | 3 => csv_column("Intake", "rpm"),
                    _ => id.clone(),
                },
                id,
                factor: 1.,
                offset: 0.,
            })
            .collect();
        columns[0].factor = 1.8;
        columns[0].offset = 32.;
        let export = |from, to, format| {
            let file = dir.path().join("test.csv");
            log.files_to_read()
                .export_csv(&file, from, to, &columns, format)
                .unwrap();
            std::fs::read_to_string(file).unwrap()
        };
        let csv = export(0, start + 3602, CsvTime::Unix);
        let mut lines = csv.lines();
        assert!(lines.next().unwrap().starts_with(
            r#"time,"GPU Core (°F)","GPU Core (%)","Intake (rpm)","Intake (rpm) #2","#
        ));
        let rows: Vec<_> = lines.collect();
        assert_eq!(rows.len(), 1802);
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(row.split(',').count(), 45);
            assert_eq!(
                row.split(',').next().unwrap(),
                (start + 2 * index as u64).to_string()
            );
        }
        assert!(rows[1].starts_with("1700000002,33.8,,3,"));
        assert_eq!(rows[2], format!("1700000004{}", ",".repeat(44)));
        assert!(rows[3].starts_with("1700000006,-,4,"));
        assert_eq!(rows[1801], format!("1700003602,68{}7", ",".repeat(43)));

        let iso = export(start + 2, start + 4, CsvTime::Iso8601);
        assert_eq!(iso.lines().count(), 3);
        assert!(
            iso.lines()
                .nth(1)
                .unwrap()
                .starts_with("2023-11-14T22:13:22Z,33.8,,3,")
        );
        let local = export(start, start, CsvTime::Local);
        let timestamp = local.lines().nth(1).unwrap().split(',').next().unwrap();
        let expected = chrono::DateTime::from_timestamp(start as i64, 0)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(timestamp, expected.naive_local().to_string());
    }
}
