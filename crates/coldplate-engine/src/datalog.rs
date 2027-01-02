mod chart;
mod csv;
pub(crate) use chart::{ChartFile, shown};
pub use csv::csv_time;

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use coldplate_ipc::LogSeries;

const FILE_SPAN: u64 = 3600;
const DELETED: &str = "-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub first: Option<u64>,
    pub last: Option<u64>,
    pub count: u64,
}

struct Open {
    file: File,
    started: u64,
    columns: Vec<String>,
}

pub struct DataLog {
    dir: PathBuf,
    open: Option<Open>,
    last_row: Option<u64>,
    retired: Arc<AtomicBool>,
}

fn header(columns: &[String]) -> String {
    format!("time,{}", columns.join(","))
}

fn start_of(path: &Path) -> Option<u64> {
    if path.extension()? != "csv" {
        return None;
    }
    path.file_stem()?.to_str()?.parse().ok()
}

fn files_in(dir: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if let Some(start) = start_of(&path) {
            files.push((start, path));
        }
    }
    files.sort();
    Ok(files)
}

fn holds_some(started: u64, from: u64, to: u64) -> bool {
    started <= to && started.saturating_add(FILE_SPAN) > from
}

fn whole_lines(file: File) -> impl Iterator<Item = String> {
    let mut reader = BufReader::new(file);
    std::iter::from_fn(move || {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(_) if line.ends_with('\n') => {
                line.pop();
                if line.ends_with('\r') {
                    line.pop();
                }
                Some(line)
            }
            _ => None,
        }
    })
}

#[derive(Debug, Clone)]
pub struct LogFiles {
    dir: PathBuf,
    retired: Arc<AtomicBool>,
}

impl LogFiles {
    pub fn readings(
        &self,
        value: &str,
        from: u64,
        to: u64,
        mut each: impl FnMut(u64, f64) -> io::Result<()>,
    ) -> io::Result<()> {
        let files = files_in(&self.dir)?;
        for (started, path) in &files {
            if !holds_some(*started, from, to) {
                continue;
            }
            let file = File::open(path)?;
            if self.retired.load(Ordering::Acquire) {
                return Err(io::Error::other(coldplate_ipc::i18n::tr(
                    "The data log was removed.",
                )));
            }
            let mut lines = whole_lines(file);
            let Some(place) = lines
                .next()
                .and_then(|first| first.split(',').skip(1).position(|column| column == value))
                .map(|place| place + 1)
            else {
                continue;
            };
            for line in lines {
                let mut fields = line.split(',');
                let Some(time) = fields.next().and_then(|field| field.parse::<u64>().ok()) else {
                    continue;
                };
                if !(from..=to).contains(&time) {
                    continue;
                }
                if let Some(reading) = fields
                    .nth(place - 1)
                    .and_then(|field| field.parse::<f64>().ok())
                {
                    each(time, reading)?;
                }
            }
        }
        Ok(())
    }

    pub fn query(
        &self,
        values: &[String],
        from: u64,
        to: u64,
        points: usize,
        dropped: &AtomicBool,
    ) -> Option<Vec<LogSeries>> {
        let points = points.clamp(1, 20_000);
        let span = to.saturating_sub(from).max(1);
        let step = span.div_ceil(points as u64).max(1);
        let steps = span.div_ceil(step) as usize;

        let mut sums = vec![vec![0f64; steps]; values.len()];
        let mut counts = vec![vec![0u32; steps]; values.len()];
        let mut rows = vec![vec![false; steps]; values.len()];
        let mut statistics = vec![(f64::INFINITY, f64::NEG_INFINITY, 0.0, 0u64); values.len()];
        let end = from.saturating_add(step.saturating_mul(steps as u64));

        let files = files_in(&self.dir).unwrap_or_default();
        for (started, path) in &files {
            if !holds_some(*started, from, to) {
                continue;
            }
            if dropped.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(file) = File::open(path) else {
                continue;
            };
            if self.retired.load(Ordering::Acquire) {
                break;
            }
            let mut lines = whole_lines(file);
            let Some(first) = lines.next() else {
                continue;
            };
            let columns: Vec<&str> = first.split(',').collect();
            let places: Vec<Option<usize>> = values
                .iter()
                .map(|value| columns.iter().position(|column| column == value))
                .collect();
            let wanted = places.iter().any(Option::is_some);
            for line in lines {
                let mut fields = line.split(',');
                let Some(time) = fields.next().and_then(|field| field.parse::<u64>().ok()) else {
                    continue;
                };
                if time < from || (time >= end && time > to) {
                    continue;
                }
                let bucket = ((time - from) / step) as usize;
                if !wanted {
                    for rows in &mut rows {
                        if time < end {
                            rows[bucket] = true;
                        }
                    }
                    continue;
                }
                let fields: Vec<&str> = fields.collect();
                for (series, place) in places.iter().enumerate() {
                    let field = place
                        .and_then(|place| place.checked_sub(1))
                        .and_then(|place| fields.get(place));
                    if time < end && field != Some(&DELETED) {
                        rows[series][bucket] = true;
                    }
                    if let Some(value) = field.and_then(|field| field.parse::<f64>().ok()) {
                        if time < end {
                            sums[series][bucket] += value;
                            counts[series][bucket] += 1;
                        }
                        // The source selection includes both endpoints, without bucket padding.
                        if time > to {
                            continue;
                        }
                        let (min, max, sum, count) = &mut statistics[series];
                        *min = min.min(value);
                        *max = max.max(value);
                        *sum += value;
                        *count += 1;
                    }
                }
            }
        }

        let series = values
            .iter()
            .enumerate()
            .map(|(series, value)| LogSeries {
                value: value.clone(),
                start: from,
                step,
                values: (0..steps)
                    .map(|bucket| {
                        let count = counts[series][bucket];
                        (count > 0).then(|| (sums[series][bucket] / f64::from(count)) as f32)
                    })
                    .collect(),
                rows: rows[series].clone(),
                statistics: {
                    let (min, max, sum, count) = statistics[series];
                    if count == 0 {
                        None
                    } else {
                        Some([min, max, sum / count as f64])
                    }
                },
            })
            .collect();
        Some(series)
    }

    pub fn held(&self, value: &str, dropped: &AtomicBool) -> Option<Held> {
        let mut held = Held::default();
        for (_, path) in files_in(&self.dir).unwrap_or_default() {
            if dropped.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(file) = File::open(&path) else {
                continue;
            };
            if self.retired.load(Ordering::Acquire) {
                break;
            }
            let mut lines = whole_lines(file);
            let Some(place) = lines
                .next()
                .and_then(|first| first.split(',').skip(1).position(|column| column == value))
                .map(|place| place + 1)
            else {
                continue;
            };
            for line in lines {
                let mut fields = line.split(',');
                let Some(time) = fields.next().and_then(|field| field.parse::<u64>().ok()) else {
                    continue;
                };
                let reading = fields
                    .nth(place - 1)
                    .is_some_and(|field| field.parse::<f64>().is_ok());
                if reading {
                    held.first = Some(held.first.map_or(time, |first| first.min(time)));
                    held.last = Some(held.last.map_or(time, |last| last.max(time)));
                    held.count += 1;
                }
            }
        }
        Some(held)
    }
}

impl DataLog {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            open: None,
            last_row: None,
            retired: Arc::default(),
        }
    }

    pub(crate) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }

    pub(crate) fn flush(&self) -> io::Result<()> {
        if let Some(open) = &self.open {
            open.file.sync_data()?;
        }
        Ok(())
    }

    pub fn files_to_read(&self) -> LogFiles {
        LogFiles {
            dir: self.dir.clone(),
            retired: Arc::clone(&self.retired),
        }
    }

    pub fn record(
        &mut self,
        time: u64,
        interval: u32,
        columns: &[String],
        values: &[Option<f64>],
    ) -> io::Result<()> {
        if columns.is_empty() || interval == 0 {
            self.open = None;
            return Ok(());
        }
        if self
            .last_row
            .is_some_and(|last| time < last + u64::from(interval) && time >= last)
        {
            return Ok(());
        }

        self.append(time, columns, values)
    }

    pub(crate) fn append(
        &mut self,
        time: u64,
        columns: &[String],
        values: &[Option<f64>],
    ) -> io::Result<()> {
        let open = match self.open.as_mut() {
            Some(open) if open.columns == columns && holds_some(open.started, time, time) => open,
            _ => {
                let fresh = self.begin(time, columns)?;
                self.open.insert(fresh)
            }
        };

        let mut row = time.to_string();
        for value in values {
            row.push(',');
            if let Some(value) = value {
                let text = format!("{value:.5}");
                row.push_str(text.trim_end_matches('0').trim_end_matches('.'));
            }
        }
        row.push('\n');
        open.file.write_all(row.as_bytes())?;
        self.last_row = Some(time);
        Ok(())
    }

    fn begin(&self, time: u64, columns: &[String]) -> io::Result<Open> {
        fs::create_dir_all(&self.dir)?;
        let files = files_in(&self.dir)?;
        let later = files.partition_point(|(started, _)| *started <= time);
        if let Some((started, path)) = later.checked_sub(1).map(|index| &files[index])
            && holds_some(*started, time, time)
        {
            let mut first_line = String::new();
            BufReader::new(File::open(path)?).read_line(&mut first_line)?;
            if first_line.trim_end() == header(columns) {
                return Ok(Open {
                    file: OpenOptions::new().append(true).open(path)?,
                    started: *started,
                    columns: columns.to_vec(),
                });
            }
            if *started == time {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{time}.csv holds other values"),
                ));
            }
        }
        let path = self.dir.join(format!("{time}.csv"));
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if file.metadata()?.len() == 0 {
            file.write_all(format!("{}\n", header(columns)).as_bytes())?;
        }
        Ok(Open {
            file,
            started: time,
            columns: columns.to_vec(),
        })
    }

    pub fn readings(
        &self,
        value: &str,
        from: u64,
        to: u64,
        each: impl FnMut(u64, f64) -> io::Result<()>,
    ) -> io::Result<()> {
        self.files_to_read().readings(value, from, to, each)
    }

    pub fn delete(&mut self, value: &str, from: u64, to: u64) -> io::Result<usize> {
        let mut deleted = 0;
        self.delete_count(value, from, to, &mut deleted)?;
        Ok(deleted)
    }

    pub(crate) fn delete_count(
        &mut self,
        value: &str,
        from: u64,
        to: u64,
        deleted: &mut usize,
    ) -> io::Result<()> {
        let files = files_in(&self.dir)?;
        for (started, path) in &files {
            if !holds_some(*started, from, to) {
                continue;
            }
            let text = fs::read_to_string(path)?;
            let mut lines = text.lines();
            let Some(heading) = lines.next() else {
                continue;
            };
            let Some(place) = heading
                .split(',')
                .skip(1)
                .position(|column| column == value)
                .map(|place| place + 1)
            else {
                continue;
            };
            let mut kept = format!("{heading}\n");
            let mut gone = 0;
            for line in lines {
                let mut fields: Vec<&str> = line.split(',').collect();
                let time = fields.first().and_then(|field| field.parse::<u64>().ok());
                let reading = fields
                    .get(place)
                    .is_some_and(|field| field.parse::<f64>().is_ok());
                if reading && time.is_some_and(|time| (from..=to).contains(&time)) {
                    fields[place] = DELETED;
                    gone += 1;
                }
                kept.push_str(&fields.join(","));
                kept.push('\n');
            }
            if gone == 0 {
                continue;
            }
            if self
                .open
                .as_ref()
                .is_some_and(|open| open.started == *started)
            {
                self.open = None;
            }
            let folder = path.parent().unwrap_or(Path::new("."));
            let written = folder.join(format!(".{started}.csv.new"));
            fs::write(&written, kept)?;
            fs::rename(&written, path)?;
            *deleted += gone;
            if self
                .last_row
                .is_some_and(|time| (from..=to).contains(&time))
            {
                self.last_row = None;
            }
        }
        Ok(())
    }

    pub fn contents(&self) -> (Option<u64>, Vec<String>) {
        let files = files_in(&self.dir).unwrap_or_default();
        let mut values: Vec<String> = Vec::new();
        for (_, path) in &files {
            let mut first = String::new();
            if File::open(path)
                .and_then(|file| BufReader::new(file).read_line(&mut first))
                .is_err()
            {
                continue;
            }
            for column in first.trim_end().split(',').skip(1) {
                if !values.iter().any(|value| value == column) {
                    values.push(column.to_string());
                }
            }
        }
        (files.first().map(|file| file.0), values)
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.clear_count(&mut 0)
    }

    pub(crate) fn clear_count(&mut self, deleted: &mut usize) -> io::Result<()> {
        self.open = None;
        self.last_row = None;
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let path = entry?.path();
            if start_of(&path).is_some() {
                fs::remove_file(path)?;
                *deleted += 1;
            }
        }
        Ok(())
    }

    pub fn prune(&mut self, now: u64, keep: u64) -> io::Result<usize> {
        if keep == 0 {
            return Ok(0);
        }
        let oldest_kept = now.saturating_sub(keep);
        let files = files_in(&self.dir)?;
        let mut deleted = 0;
        for (started, path) in &files {
            if *started >= oldest_kept {
                break;
            }
            if self
                .open
                .as_ref()
                .is_some_and(|open| open.started == *started)
            {
                self.open = None;
            }
            deleted += if !holds_some(*started, oldest_kept, u64::MAX) {
                let rows = BufReader::new(File::open(path)?).lines().count();
                fs::remove_file(path)?;
                rows.saturating_sub(1)
            } else {
                Self::cut(path, oldest_kept)?
            };
        }
        Ok(deleted)
    }

    fn cut(path: &Path, oldest_kept: u64) -> io::Result<usize> {
        let mut lines = BufReader::new(File::open(path)?).lines();
        let Some(heading) = lines.next().transpose()? else {
            fs::remove_file(path)?;
            return Ok(0);
        };
        let mut kept = format!("{heading}\n");
        let (mut first, mut gone) = (None, 0);
        for line in lines {
            let line = line?;
            let time = line
                .split(',')
                .next()
                .and_then(|field| field.parse::<u64>().ok());
            match time {
                Some(time) if time >= oldest_kept => {
                    first = Some(first.map_or(time, |first: u64| first.min(time)));
                    kept.push_str(&line);
                    kept.push('\n');
                }
                _ => gone += 1,
            }
        }
        let Some(first) = first else {
            fs::remove_file(path)?;
            return Ok(gone);
        };
        if gone == 0 {
            return Ok(0);
        }
        let folder = path.parent().unwrap_or(Path::new("."));
        let written = folder.join(format!(".{first}.csv.new"));
        fs::write(&written, kept)?;
        let renamed = folder.join(format!("{first}.csv"));
        if renamed != path && !renamed.exists() {
            fs::rename(&written, &renamed)?;
            fs::remove_file(path)?;
        } else {
            fs::rename(&written, path)?;
        }
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_statistics_keep_peaks_and_skip_missing_readings() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let mut log = DataLog::new(folder.path().to_owned());
        let columns: Vec<_> = (0..44).map(|i| format!("sensor-{i}")).collect();
        for (time, reading) in [(0, 5.), (2, 20.), (4, 80.), (6, 20.), (8, 200.)] {
            let mut values = vec![None; columns.len()];
            values[43] = Some(reading);
            values[0] = (time != 4).then_some(time as f64);
            log.record(time, 2, &columns, &values)?;
        }
        let series = log
            .files_to_read()
            .query(&columns, 2, 6, 1, &AtomicBool::new(false))
            .ok_or_else(|| io::Error::other("cancelled"))?;
        assert_eq!(series[43].values, [Some(50.)]);
        assert_eq!(series[43].statistics, Some([20., 80., 40.]));
        assert_eq!(series[0].statistics, Some([2., 6., 4.]));
        assert_eq!(series[1].statistics, None);
        Ok(())
    }
}
