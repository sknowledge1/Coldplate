use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

use super::not_a_number;

type ProcessorTimes = HashMap<Option<usize>, (u64, u64)>;

pub(super) struct Round<'a> {
    file: &'a dyn Fn(&Path) -> io::Result<String>,
    stat: OnceCell<io::Result<ProcessorTimes>>,
    meminfo: OnceCell<io::Result<String>>,
    clocks: RefCell<HashMap<&'a Path, Option<f64>>>,
}

impl<'a> Round<'a> {
    pub(super) fn system() -> Self {
        Self::new(&|path| fs::read_to_string(path))
    }

    fn new(file: &'a dyn Fn(&Path) -> io::Result<String>) -> Self {
        Self {
            file,
            stat: OnceCell::new(),
            meminfo: OnceCell::new(),
            clocks: RefCell::default(),
        }
    }

    pub(super) fn processor_times(&self, cpus: &[usize]) -> io::Result<(u64, u64)> {
        let times = self
            .stat
            .get_or_init(|| (self.file)(Path::new("/proc/stat")).map(|stat| times_in(&stat)))
            .as_ref()
            .map_err(again)?;
        let sum = if cpus.is_empty() {
            times.get(&None).copied()
        } else {
            cpus.iter().try_fold((0, 0), |(busy, total), &cpu| {
                let (more_busy, more_total) = times.get(&Some(cpu))?;
                Some((busy + more_busy, total + more_total))
            })
        };
        sum.ok_or_else(|| not_a_number("/proc/stat"))
    }

    pub(super) fn meminfo(&self) -> io::Result<&str> {
        self.meminfo
            .get_or_init(|| (self.file)(Path::new("/proc/meminfo")))
            .as_deref()
            .map_err(again)
    }

    pub(super) fn kilohertz(&self, file: &'a Path) -> Option<f64> {
        *self
            .clocks
            .borrow_mut()
            .entry(file)
            .or_insert_with(|| (self.file)(file).ok()?.trim().parse().ok())
    }
}

fn again(error: &io::Error) -> io::Error {
    io::Error::new(error.kind(), error.to_string())
}

fn times_in(stat: &str) -> ProcessorTimes {
    stat.lines()
        .filter_map(|line| {
            let mut fields = line.strip_prefix("cpu")?.split(' ');
            let cpu = match fields.next()? {
                "" => None,
                number => Some(number.parse().ok()?),
            };
            let mut times = [0; 8];
            let mut known = 0;
            for (time, field) in times
                .iter_mut()
                .zip(fields.filter(|field| !field.is_empty()))
            {
                let Ok(value) = field.parse::<u64>() else {
                    break;
                };
                *time = value;
                known += 1;
            }
            let total: u64 = times.iter().sum();
            (known > 3).then(|| (cpu, (total - times[3] - times[4], total)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::{HostSensor, Reader, memory_sensors, processor_sensors};
    use super::*;

    const MEMINFO: &str =
        "MemTotal: 1000 kB\nMemAvailable: 250 kB\nSwapTotal: 1000 kB\nSwapFree: 1000 kB\n";

    fn stat(cpus: std::ops::Range<u64>, seconds: u64) -> String {
        let line = |name: String, busy: u64| {
            let (busy, idle, waiting) = (busy * seconds, (90 - busy) * seconds, 10 * seconds);
            format!("{name} {busy} 0 0 {idle} {waiting} 0 0 0 7 7\n")
        };
        let mut text = line("cpu ".to_string(), 25);
        for cpu in cpus {
            text += &line(format!("cpu{cpu}"), cpu + 1);
        }
        text + "intr 5 0 0\nctxt 9\n"
    }

    fn sensors(cores: usize) -> (tempfile::TempDir, Vec<HostSensor>) {
        let root = tempfile::tempdir().unwrap();
        for cpu in 0..cores {
            let topology = root.path().join(format!("cpu{cpu}/topology"));
            fs::create_dir_all(&topology).unwrap();
            fs::write(topology.join("physical_package_id"), "0").unwrap();
            fs::write(topology.join("core_id"), (cpu / 2).to_string()).unwrap();
        }
        let mut sensors = processor_sensors(root.path(), &[]);
        sensors.retain(|sensor| !sensor.id.ends_with("power"));
        sensors.extend(memory_sensors());
        (root, sensors)
    }

    fn values(sensors: &[HostSensor], round: &str, stat: &str) -> HashMap<String, i64> {
        let reads: RefCell<HashMap<PathBuf, u32>> = RefCell::default();
        let file = |path: &Path| {
            *reads.borrow_mut().entry(path.to_path_buf()).or_default() += 1;
            match path.to_str() {
                Some("/proc/stat") => Ok(stat.to_string()),
                Some("/proc/meminfo") => Ok(MEMINFO.to_string()),
                Some(clock) if clock.contains("/cpu0/") => Ok("2000000\n".to_string()),
                Some(clock) if clock.contains("/cpu1/") => Ok("3000000\n".to_string()),
                _ => Err(io::ErrorKind::NotFound.into()),
            }
        };
        let host = Round::new(&file);
        let values = sensors
            .iter()
            .filter_map(|sensor| Some((sensor.id.clone(), sensor.read_in(&host).ok()?)))
            .collect();
        let reads = reads.borrow();
        assert!(
            reads.values().all(|&times| times == 1),
            "{round}: {reads:?}"
        );
        assert!(reads.len() > 2, "{round}: {reads:?}");
        values
    }

    #[test]
    fn a_round_reads_each_file_once_and_changes_no_value() {
        let (_root, sensors) = sensors(4);
        assert!(sensors.len() > 12);
        let first = values(&sensors, "first", &stat(0..4, 1));
        assert!(!first.contains_key("system/cpu-load"), "{first:?}");
        assert!(!first.contains_key("system/cpu-core-max"), "{first:?}");
        assert!(!first.contains_key("system/cpu-core1/load"), "{first:?}");
        assert_eq!(first["system/cpu-frequency"], 250_000);
        assert_eq!(first["system/cpu-core1/clock"], 250_000);
        assert!(!first.contains_key("system/cpu-core2/clock"));

        let second = values(&sensors, "second", &stat(0..4, 2));
        assert_eq!(second["system/cpu-load"], 2500);
        assert_eq!(second["system/cpu-core-max"], 350);
        assert_eq!(second["system/cpu-core1/load"], 150);
        assert_eq!(second["system/cpu-core2/load"], 350);
        assert_eq!(second["system/memory"], 7500);
        assert_eq!(second["system/virtual-memory"], 3750);

        let offline = values(&sensors, "offline", &stat(0..3, 3));
        assert_eq!(offline["system/cpu-core1/load"], 150);
        assert!(!offline.contains_key("system/cpu-core2/load"));
        assert!(!offline.contains_key("system/cpu-core-max"));

        let back = values(&sensors, "back", &stat(0..4, 4));
        assert_eq!(back["system/cpu-core2/load"], 350);
        assert_eq!(back["system/cpu-core-max"], 350);
    }

    #[test]
    fn the_service_reads_the_processor_and_memory_files_once_a_round() {
        let bytes_read = || {
            let counters = fs::read_to_string("/proc/thread-self/io").unwrap();
            let read = counters
                .lines()
                .find_map(|line| line.strip_prefix("rchar: "));
            read.unwrap().parse::<usize>().unwrap()
        };
        let (_root, sensors) = sensors(4);
        let mut reader = Reader::default();
        reader.set(&sensors);
        let stat = fs::read_to_string("/proc/stat").unwrap().len();
        let meminfo = fs::read_to_string("/proc/meminfo").unwrap().len();
        let before = bytes_read();
        reader.read(&sensors);
        let read = bytes_read() - before;
        assert!(read >= meminfo, "{read} of {stat} and {meminfo}");
        assert!(
            read < stat + meminfo + stat.min(meminfo),
            "{read} of {stat} and {meminfo}"
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_gives_its_own_error_to_every_sensor() {
        let refused = |_: &Path| Err(io::Error::from_raw_os_error(libc::EACCES));
        let host = Round::new(&refused);
        for _ in 0..2 {
            let error = host.processor_times(&[]).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
            assert!(error.to_string().contains("os error 13"), "{error}");
            assert!(host.meminfo().is_err());
        }
    }
}
