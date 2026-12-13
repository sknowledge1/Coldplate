use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::CString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::{tr, tr_static, trc, trf};
use coldplate_ipc::{AUDIO_BANDS, Audio, Monitor, Unit};

use crate::aquaero::{Latest, Slot};
use crate::audio::{Levels, Part};
use crate::nvidia;
use crate::readings::{SpeedInput, serial_id};

pub const HWMON_ROOT: &str = "/sys/class/hwmon";
const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone)]
pub struct HostSensor {
    pub id: String,
    pub name: String,
    pub unit: Unit,
    pub folder: Vec<String>,
    source: Source,
    group: Group,
    drive: Option<String>,
    hwmon: Option<Chip>,
}

#[derive(Debug, Clone)]
struct Chip {
    name: String,
    hidraw: Option<String>,
    hid: Option<std::ffi::OsString>,
}

#[derive(Debug, Clone)]
enum Source {
    Hwmon {
        input: PathBuf,
        multiply: i64,
        divide: i64,
        wraps_below_zero: bool,
        tachometer: bool,
        none: Option<i64>,
    },
    Nvidia(u32, nvidia::Reading),
    ProcessorLoad {
        cpus: Vec<usize>,
        previous: Cell<Option<(u64, u64)>>,
    },
    BusiestCore {
        cores: Vec<Vec<usize>>,
        previous: RefCell<Vec<Option<(u64, u64)>>>,
    },
    Memory(MemoryPart),
    ProcessorFrequency(Vec<PathBuf>),
    Energy {
        counter: PathBuf,
        range: u64,
        previous: Cell<Option<(u64, Instant)>>,
    },
    Space(Vec<PathBuf>, SpacePart),
    Clock(ClockPart),
    Network {
        counter: PathBuf,
        previous: Cell<Option<(u64, Instant)>>,
    },
    Total(PathBuf),
    Utilization {
        interface: PathBuf,
        wifi: Option<u32>,
        previous: Cell<Option<(u64, Instant)>>,
    },
    Audio(Arc<Levels>, Part),
    Aquaero(Latest, Slot),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemoryPart {
    Percent { swap: bool },
    Used { swap: bool },
    Available { swap: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SpacePart {
    UsedPercent,
    Free,
    Total,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockPart {
    Hour,
    Minute,
    Weekday,
    DayMinutes,
    Second { utc: bool },
    Minutes { utc: bool },
    Hours { utc: bool },
    Day { utc: bool },
    DayOfWeek { utc: bool },
    DayOfYear { utc: bool },
    Month { utc: bool },
    Year { utc: bool },
    UnixTime,
    Uptime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Processor,
    Graphics,
    Memory,
    Drives,
    Network,
    Boards,
    PowerSupplies,
    Time,
    Audio,
    Aquaero,
}

fn group_of(chip: &str, device: Option<&Path>) -> Group {
    let starts = |names: &[&str]| names.iter().any(|name| chip.starts_with(name));
    if starts(&[
        "k10temp",
        "coretemp",
        "zenpower",
        "zenergy",
        "cpu_thermal",
        "fam15h_power",
        "amd_energy",
    ]) {
        Group::Processor
    } else if starts(&["amdgpu", "nouveau", "radeon", "i915", "xe"]) {
        Group::Graphics
    } else if starts(&["nvme", "drivetemp"]) {
        Group::Drives
    } else if starts(&[
        "iwlwifi", "mt7", "r8169", "ath", "rtw", "igc", "igb", "e1000", "atlantic", "enp", "wlp",
    ]) {
        Group::Network
    } else if starts(&["corsairpsu", "nzxt-smart"])
        || device.is_some_and(|device| {
            device
                .components()
                .any(|part| part.as_os_str() == "power_supply")
        })
    {
        Group::PowerSupplies
    } else {
        Group::Boards
    }
}

fn wanted(group: Group, monitor: Monitor) -> bool {
    match group {
        Group::Processor => monitor.processor,
        Group::Graphics => monitor.graphics,
        Group::Memory => monitor.memory,
        Group::Drives => monitor.drives,
        Group::Network => monitor.network,
        Group::Boards => monitor.boards,
        Group::PowerSupplies => monitor.power_supplies,
        Group::Aquaero => monitor.aquaero,
        Group::Time | Group::Audio => true,
    }
}

fn group_folder(group: Group) -> String {
    match group {
        // i18n: a folder of values: the processor
        Group::Processor => tr("Processor"),
        // i18n: a folder of values: the graphics cards
        Group::Graphics => tr("Graphics card"),
        // i18n: the computer's working memory (RAM), one of the parts the hardware monitor reads
        Group::Memory => trc("hardware monitor", "Memory"),
        Group::Drives => tr("Drives"),
        Group::Network => tr("Network"),
        Group::Boards => tr("Mainboard"),
        Group::PowerSupplies => tr("Power supplies"),
        // i18n: a folder of values: the time of day and the date
        Group::Time => tr("Time"),
        // i18n: a folder of values: what the audio analysis finds in what the computer plays
        Group::Audio => tr("Audio"),
        Group::Aquaero => crate::aquaero::folder_name(),
    }
}

pub fn band_name(band: usize) -> String {
    let hertz = AUDIO_BANDS[band.min(23)];
    if hertz < 1000.0 {
        format!("{hertz} Hz")
    } else {
        format!("{:.1} kHz", hertz / 1000.0)
    }
}

pub fn audio_sensors(audio: &Audio, levels: &Arc<Levels>) -> Vec<HostSensor> {
    let folder = vec![group_folder(Group::Audio)];
    let sensor = |part: Part, name: String, folder: Vec<String>| HostSensor {
        id: part.id(),
        name,
        unit: Unit::Percent,
        folder,
        source: Source::Audio(Arc::clone(levels), part),
        group: Group::Audio,
        drive: None,
        hwmon: None,
    };
    let mut sensors = vec![
        // i18n: a value of the audio analysis: how loud the left channel is
        sensor(Part::Left, tr("Level left"), folder.clone()),
        // i18n: a value of the audio analysis: how loud the right channel is
        sensor(Part::Right, tr("Level right"), folder.clone()),
    ];
    for filter in &audio.filters {
        sensors.push(sensor(
            Part::Filter(filter.id),
            filter.name.clone(),
            folder.clone(),
        ));
    }
    // i18n: a folder of values: the bands of the audio analysis
    let spectrum = vec![group_folder(Group::Audio), tr("Spectrum")];
    for band in 0..24 {
        sensors.push(sensor(
            Part::Band(band as u8),
            band_name(band),
            spectrum.clone(),
        ));
    }
    sensors
}

pub fn aquaero_sensors(latest: &Latest, slots: &[Slot]) -> Vec<HostSensor> {
    slots
        .iter()
        .map(|&slot| {
            let info = crate::aquaero::info(slot);
            HostSensor {
                id: info.id,
                name: info.name,
                unit: info.unit,
                folder: info.folder,
                source: Source::Aquaero(Arc::clone(latest), slot),
                group: Group::Aquaero,
                drive: None,
                hwmon: None,
            }
        })
        .collect()
}

pub(crate) fn aquaero_slots(sensors: &[HostSensor]) -> impl Iterator<Item = (usize, Slot)> {
    sensors
        .iter()
        .enumerate()
        .filter_map(|(index, sensor)| match &sensor.source {
            Source::Aquaero(_, slot) => Some((index, *slot)),
            _ => None,
        })
}

pub fn is_aquaero(sensor: &HostSensor) -> bool {
    sensor.group == Group::Aquaero
}

const HWMON_KINDS: [(&str, Unit, i64, i64); 6] = [
    ("temp", Unit::Celsius, 1, 10),
    ("fan", Unit::Rpm, 100, 1),
    ("power", Unit::Watt, 1, 10_000),
    ("energy", Unit::Watt, 1, 1),
    ("in", Unit::Volt, 1, 10),
    ("curr", Unit::Ampere, 1, 10),
];

const FLOW_IN_TENTHS: [&str; 9] = [
    "quadro",
    "octo",
    "aquaero",
    "highflownext",
    "leakshield",
    "aquastreamultimate",
    "highflow",
    "poweradjust3",
    "d5next",
];
const FLOW_LABEL_END: &str = "[dL/h]";
const NO_FLOW: i64 = 0x7FFF;
const IN_OWN_UNITS: [(&str, &str, &str, Unit, i64, i64); 6] = [
    (
        "aquastreamultimate",
        "Pressure [mbar]",
        "pressure",
        Unit::Millibar,
        100,
        1,
    ),
    (
        "highflownext",
        "Water quality [%]",
        "quality",
        Unit::Percent,
        1,
        1,
    ),
    (
        "highflownext",
        "Conductivity [nS/cm]",
        "conductivity",
        Unit::Rational,
        10,
        1,
    ),
    (
        "leakshield",
        "Pressure [ubar]",
        "pressure",
        Unit::Millibar,
        1,
        10,
    ),
    (
        "leakshield",
        "Reservoir Volume [ml]",
        "volume",
        Unit::Number,
        100,
        1,
    ),
    (
        "leakshield",
        "Reservoir Filled [ml]",
        "filled",
        Unit::Number,
        100,
        1,
    ),
];
const ERRNO_AS_U32: std::ops::RangeInclusive<i64> = (1 << 32) - 4095..=(1 << 32) - 1;
const TEMPERATURES_READ_UNSIGNED: [&str; 9] = [
    "d5next",
    "farbwerk",
    "farbwerk360",
    "octo",
    "quadro",
    "highflownext",
    "leakshield",
    "aquaero",
    "aquastreamultimate",
];
const TEMPERATURE_NO_VALUE: i64 = 327_680;
const TEMPERATURE_WRAPPED: std::ops::RangeInclusive<i64> = 327_690..=655_350;

fn text_of(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn processor_model(cpuinfo: &str) -> Option<String> {
    cpuinfo
        .lines()
        .find_map(|line| line.strip_prefix("model name"))
        .and_then(|rest| rest.split_once(':'))
        .map(|(_, model)| model.trim().to_string())
        .filter(|model| !model.is_empty())
}

fn cores_in(cpu_root: &Path) -> Vec<Vec<usize>> {
    let Ok(entries) = fs::read_dir(cpu_root) else {
        return Vec::new();
    };
    let mut by_core: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(number) = name
            .strip_prefix("cpu")
            .and_then(|number| number.parse::<usize>().ok())
        else {
            continue;
        };
        let topology = entry.path().join("topology");
        let read = |file: &str| text_of(&topology.join(file)).and_then(|text| text.parse().ok());
        let (Some(package), Some(core)) = (read("physical_package_id"), read("core_id")) else {
            continue;
        };
        by_core.entry((package, core)).or_default().push(number);
    }
    let mut cores: Vec<Vec<usize>> = by_core
        .into_values()
        .map(|mut cpus| {
            cpus.sort_unstable();
            cpus
        })
        .collect();
    cores.sort_by_key(|cpus| cpus[0]);
    cores
}

pub fn discover_all(monitor: Monitor) -> Vec<HostSensor> {
    discover_waiting(monitor, nvidia::LIST_WAIT)
}

pub fn discover_all_at_start(monitor: Monitor) -> Vec<HostSensor> {
    discover_waiting(monitor, STALE)
}

fn discover_waiting(monitor: Monitor, wait: Duration) -> Vec<HostSensor> {
    let listing = if monitor.graphics {
        Some(nvidia::list(wait))
    } else {
        nvidia::close();
        None
    };
    let mut sensors = Vec::new();
    let model = processor_model(&fs::read_to_string("/proc/cpuinfo").unwrap_or_default())
        .unwrap_or_else(|| group_folder(Group::Processor));
    let processor = vec![group_folder(Group::Processor), model];
    if monitor.processor {
        sensors.extend(processor_sensors(
            Path::new("/sys/devices/system/cpu"),
            &processor,
        ));
    }
    if monitor.memory {
        sensors.extend(memory_sensors());
    }
    sensors.retain(|sensor| match &sensor.source {
        Source::ProcessorLoad { .. } | Source::BusiestCore { .. } => processor_times().is_ok(),
        Source::Energy { counter, .. } => fs::read_to_string(counter).is_ok(),
        _ => sensor.read().is_ok(),
    });
    sensors.extend(
        discover(Path::new(HWMON_ROOT))
            .into_iter()
            .filter(|sensor| wanted(sensor.group, monitor))
            .map(|mut sensor| {
                if sensor.group == Group::Processor {
                    sensor.folder.clone_from(&processor);
                }
                sensor
            }),
    );
    if let Some(listing) = listing {
        for gpu in listing.gpus() {
            let readings = [
                (
                    nvidia::Reading::Temperature,
                    "temperature",
                    Unit::Celsius,
                    GpuWords::Core,
                ),
                (nvidia::Reading::Load, "load", Unit::Percent, GpuWords::Core),
                (nvidia::Reading::Fan, "fan", Unit::Percent, GpuWords::Fan),
                (nvidia::Reading::Power, "power", Unit::Watt, GpuWords::Power),
                (
                    nvidia::Reading::CoreClock,
                    "core-clock",
                    Unit::Megahertz,
                    GpuWords::CoreClock,
                ),
                (
                    nvidia::Reading::MemoryClock,
                    "memory-clock",
                    Unit::Megahertz,
                    GpuWords::MemoryClock,
                ),
                (
                    nvidia::Reading::MemoryUsed,
                    "memory-used",
                    Unit::Megabyte,
                    GpuWords::MemoryUsed,
                ),
                (
                    nvidia::Reading::MemoryTotal,
                    "memory-total",
                    Unit::Megabyte,
                    GpuWords::MemoryTotal,
                ),
            ];
            for (reading, key, unit, words) in readings {
                if !gpu.readings.contains(&reading) {
                    continue;
                }
                let name = gpu_words(words);
                sensors.push(HostSensor {
                    id: format!("nvidia/gpu{}/{key}", gpu.index),
                    name,
                    unit,
                    folder: vec![group_folder(Group::Graphics), gpu.name.clone()],
                    source: Source::Nvidia(gpu.index, reading),
                    group: Group::Graphics,
                    drive: None,
                    hwmon: None,
                });
            }
        }
    }
    if monitor.drives {
        sensors.extend(drive_space(
            Path::new("/sys/block"),
            &fs::read_to_string("/proc/self/mounts").unwrap_or_default(),
        ));
    }
    if monitor.network {
        sensors.extend(network(Path::new(NET_ROOT)));
    }
    tell_drives_apart(&mut sensors);
    if monitor.processor {
        package_from_the_processors_count(&mut sensors, &processor);
    }
    sensors.extend(time_sensors());
    let order = |sensor: &HostSensor| sensor.group as u8;
    sensors.sort_by_key(order);
    sensors
}

fn tell_drives_apart(sensors: &mut [HostSensor]) {
    let mut drives_of_model: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    for sensor in sensors.iter() {
        if let (Some(drive), Some(model)) = (&sensor.drive, sensor.folder.last()) {
            drives_of_model
                .entry(model.clone())
                .or_default()
                .insert(drive.clone());
        }
    }
    for sensor in sensors.iter_mut() {
        let (Some(drive), Some(model)) = (&sensor.drive, sensor.folder.last_mut()) else {
            continue;
        };
        if drives_of_model
            .get(model.as_str())
            .is_some_and(|drives| drives.len() > 1)
        {
            *model = format!("{model} ({drive})");
        }
    }
}

fn package_from_the_processors_count(sensors: &mut Vec<HostSensor>, folder: &[String]) {
    if sensors
        .iter()
        .any(|sensor| sensor.id == "system/cpu-package-power")
    {
        return;
    }
    let counted = sensors.iter().find(|sensor| {
        let Source::Energy { counter, .. } = &sensor.source else {
            return false;
        };
        let label = counter
            .to_str()
            .and_then(|counter| counter.strip_suffix("_input"))
            .map(|stem| PathBuf::from(format!("{stem}_label")))
            .and_then(|label| text_of(&label));
        sensor.group == Group::Processor && label.as_deref() == Some("Esocket0")
    });
    let Some(Source::Energy { counter, .. }) = counted.map(|sensor| sensor.source.clone()) else {
        return;
    };
    sensors.push(HostSensor {
        id: "system/cpu-package-power".to_string(),
        name: tr("Package"),
        unit: Unit::Watt,
        folder: folder.to_vec(),
        source: Source::Energy {
            counter,
            range: 0,
            previous: Cell::new(None),
        },
        group: Group::Processor,
        drive: None,
        hwmon: None,
    });
}

fn processor_sensors(cpu_root: &Path, folder: &[String]) -> Vec<HostSensor> {
    let sensor = |id: &str, name: String, unit: Unit, source: Source| HostSensor {
        id: format!("system/{id}"),
        name,
        unit,
        folder: folder.to_vec(),
        source,
        group: Group::Processor,
        drive: None,
        hwmon: None,
    };
    let cores = cores_in(cpu_root);
    let mut sensors = vec![sensor(
        "cpu-load",
        // i18n: a sensor of the computer: how busy the processor is, all of its cores together
        tr("CPU Total"),
        Unit::Percent,
        Source::ProcessorLoad {
            cpus: Vec::new(),
            previous: Cell::new(None),
        },
    )];
    if !cores.is_empty() {
        sensors.push(sensor(
            "cpu-core-max",
            // i18n: a sensor of the computer: how busy the busiest core of the processor is
            tr("CPU Core Max"),
            Unit::Percent,
            Source::BusiestCore {
                previous: RefCell::new(vec![None; cores.len()]),
                cores: cores.clone(),
            },
        ));
    }
    for (index, cpus) in cores.iter().enumerate() {
        let number = index + 1;
        sensors.push(sensor(
            &format!("cpu-core{number}/load"),
            // i18n: a sensor of the computer: how busy one core of the processor is; {0} is its number
            trf("CPU Core #{0}", &[&number]),
            Unit::Percent,
            Source::ProcessorLoad {
                cpus: cpus.clone(),
                previous: Cell::new(None),
            },
        ));
    }
    let clock_of = |cpu: usize| {
        cpu_root
            .join(format!("cpu{cpu}"))
            .join("cpufreq/scaling_cur_freq")
    };
    let all_clocks: Vec<PathBuf> = cores.iter().flatten().map(|&cpu| clock_of(cpu)).collect();
    sensors.push(sensor(
        "cpu-frequency",
        // i18n: a sensor of the computer: the mean clock of the processor's cores
        tr("Cores (Average)"),
        Unit::Megahertz,
        Source::ProcessorFrequency(all_clocks),
    ));
    for (index, cpus) in cores.iter().enumerate() {
        let number = index + 1;
        sensors.push(sensor(
            &format!("cpu-core{number}/clock"),
            // i18n: a sensor of the computer: the clock of one core of the processor; {0} is its number
            trf("Core #{0}", &[&number]),
            Unit::Megahertz,
            Source::ProcessorFrequency(cpus.iter().map(|&cpu| clock_of(cpu)).collect()),
        ));
    }
    let rapl = Path::new("/sys/class/powercap/intel-rapl:0");
    if let Some(range) = text_of(&rapl.join("max_energy_range_uj")).and_then(|t| t.parse().ok()) {
        sensors.push(sensor(
            "cpu-package-power",
            // i18n: a sensor of the computer: the power the whole processor takes
            tr("Package"),
            Unit::Watt,
            Source::Energy {
                counter: rapl.join("energy_uj"),
                range,
                previous: Cell::new(None),
            },
        ));
    }
    sensors
}

fn memory_sensors() -> Vec<HostSensor> {
    let mut sensors = Vec::new();
    // i18n: a folder of values: the working memory alone
    let total = tr("Total Memory");
    // i18n: a folder of values: the working memory and the swap space together
    let virtual_memory = tr("Virtual Memory");
    for (swap, folder, prefix) in [
        (false, total, "memory"),
        (true, virtual_memory, "virtual-memory"),
    ] {
        let parts = [
            (
                "",
                // i18n: also the name of a sensor of the computer: the share of its memory in use
                trc("hardware monitor", "Memory"),
                Unit::Percent,
                MemoryPart::Percent { swap },
            ),
            (
                "-used",
                // i18n: a sensor of the computer: how much of its memory is in use, in gibibytes
                tr("Memory Used"),
                Unit::Gigabyte,
                MemoryPart::Used { swap },
            ),
            (
                "-available",
                // i18n: a sensor of the computer: how much of its memory is to be had, in gibibytes
                tr("Memory Available"),
                Unit::Gigabyte,
                MemoryPart::Available { swap },
            ),
        ];
        for (suffix, name, unit, part) in parts {
            sensors.push(HostSensor {
                id: format!("system/{prefix}{suffix}"),
                name,
                unit,
                folder: vec![group_folder(Group::Memory), folder.clone()],
                source: Source::Memory(part),
                group: Group::Memory,
                drive: None,
                hwmon: None,
            });
        }
    }
    sensors
}

pub fn time_sensors() -> Vec<HostSensor> {
    let local = vec![group_folder(Group::Time)];
    let utc = vec![group_folder(Group::Time), "UTC".to_string()];
    let mut parts = vec![
        (
            "hour".to_string(),
            // i18n: a sensor of the computer: the hour of the time of day
            tr_static("Hour"),
            ClockPart::Hour,
            &local,
        ),
        (
            "minute".to_string(),
            // i18n: a sensor of the computer: the minute of the time of day
            tr_static("Minute"),
            ClockPart::Minute,
            &local,
        ),
        (
            "weekday".to_string(),
            // i18n: a sensor of the computer: 1 for Monday to 7 for Sunday. "Day of Week" is
            // i18n: another, 0 for Sunday to 6 for Saturday; the two names should not look alike
            tr_static("Day of the week (1 = Monday)"),
            ClockPart::Weekday,
            &local,
        ),
        (
            "day-minutes".to_string(),
            // i18n: a sensor of the computer
            tr_static("Minutes since midnight"),
            ClockPart::DayMinutes,
            &local,
        ),
    ];
    for (utc_part, prefix, folder) in [(false, "", &local), (true, "utc/", &utc)] {
        let named = [
            (
                "second",
                // i18n: a sensor of the computer: the second of the time of day
                tr_static("Second"),
                ClockPart::Second { utc: utc_part },
            ),
            (
                "minutes",
                tr_static("Minute"),
                ClockPart::Minutes { utc: utc_part },
            ),
            (
                "hours",
                tr_static("Hour"),
                ClockPart::Hours { utc: utc_part },
            ),
            // i18n: a sensor of the computer: the day of the month
            ("day", tr_static("Day"), ClockPart::Day { utc: utc_part }),
            (
                "day-of-week",
                // i18n: a sensor of the computer: 0 for Sunday to 6 for Saturday
                tr_static("Day of Week"),
                ClockPart::DayOfWeek { utc: utc_part },
            ),
            (
                "day-of-year",
                // i18n: a sensor of the computer: 1 for the first of January
                tr_static("Day of Year"),
                ClockPart::DayOfYear { utc: utc_part },
            ),
            (
                "month",
                // i18n: a sensor of the computer: 1 for January to 12 for December
                tr_static("Month"),
                ClockPart::Month { utc: utc_part },
            ),
            // i18n: a sensor of the computer: the year
            ("year", tr_static("Year"), ClockPart::Year { utc: utc_part }),
        ];
        for (key, name, part) in named {
            if !utc_part && matches!(key, "minutes" | "hours") {
                continue;
            }
            parts.push((format!("{prefix}{key}"), name, part, folder));
        }
    }
    let mut sensors: Vec<HostSensor> = parts
        .into_iter()
        .map(|(key, name, part, folder)| HostSensor {
            id: format!("time/{key}"),
            name: name.to_string(),
            unit: Unit::Number,
            folder: folder.clone(),
            source: Source::Clock(part),
            group: Group::Time,
            drive: None,
            hwmon: None,
        })
        .collect();
    sensors.push(HostSensor {
        id: "time/unix".to_string(),
        // i18n: a sensor of the computer: seconds since the first of January 1970, UTC
        name: tr("Unix time"),
        unit: Unit::Number,
        folder: local.clone(),
        source: Source::Clock(ClockPart::UnixTime),
        group: Group::Time,
        drive: None,
        hwmon: None,
    });
    sensors.push(HostSensor {
        id: "time/uptime".to_string(),
        // i18n: a sensor of the computer: seconds since it started
        name: tr("System uptime"),
        unit: Unit::Second,
        folder: local,
        source: Source::Clock(ClockPart::Uptime),
        group: Group::Time,
        drive: None,
        hwmon: None,
    });
    sensors
}

const NET_ROOT: &str = "/sys/class/net";

pub fn network(root: &Path) -> Vec<HostSensor> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut interfaces: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("device").exists())
        .collect();
    interfaces.sort();
    let mut sensors = Vec::new();
    for interface in interfaces {
        let Some(name) = interface.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let folder = vec![group_folder(Group::Network), name.to_string()];
        let sensor = |key: &str, title: String, unit: Unit, source: Source| HostSensor {
            id: format!("net/{name}/{key}"),
            name: title,
            unit,
            folder: folder.clone(),
            source,
            group: Group::Network,
            drive: None,
            hwmon: None,
        };
        let counters = interface.join("statistics");
        let readable = |file: &str| fs::read_to_string(counters.join(file)).is_ok();
        let wifi = interface
            .join("wireless")
            .exists()
            .then(|| text_of(&interface.join("ifindex")).and_then(|index| index.parse().ok()))
            .flatten();
        if (wifi.is_some() || fs::read_to_string(interface.join("speed")).is_ok())
            && readable("rx_bytes")
            && readable("tx_bytes")
        {
            sensors.push(sensor(
                "utilization",
                // i18n: a sensor of the computer: how much of what a network connection can carry it carries
                tr("Network Utilization"),
                Unit::Percent,
                Source::Utilization {
                    interface: interface.clone(),
                    wifi,
                    previous: Cell::new(None),
                },
            ));
        }
        for (key, file, title) in [
            // i18n: a sensor of the computer: what a network connection sent since it came up
            ("sent", "tx_bytes", tr("Data Uploaded")),
            // i18n: a sensor of the computer: what a network connection received since it came up
            ("received", "rx_bytes", tr("Data Downloaded")),
        ] {
            if readable(file) {
                sensors.push(sensor(
                    key,
                    title,
                    Unit::Gigabyte,
                    Source::Total(counters.join(file)),
                ));
            }
        }
        for (key, file, title) in [
            // i18n: a sensor of the computer: how fast a network connection sends
            ("up", "tx_bytes", tr("Upload Speed")),
            // i18n: a sensor of the computer: how fast a network connection receives
            ("down", "rx_bytes", tr("Download Speed")),
        ] {
            if readable(file) {
                sensors.push(sensor(
                    key,
                    title,
                    Unit::MegabytePerSecond,
                    Source::Network {
                        counter: counters.join(file),
                        previous: Cell::new(None),
                    },
                ));
            }
        }
    }
    sensors
}

fn not_a_drive(name: &str) -> bool {
    ["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn drives_of(block_root: &Path, device: &str, depth: u8) -> Vec<String> {
    if depth > 4 {
        return Vec::new();
    }
    if block_root.join(device).exists() {
        if !device.starts_with("dm-") && !device.starts_with("md") {
            return vec![device.to_string()];
        }
        let slaves = fs::read_dir(block_root.join(device).join("slaves"))
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        return slaves
            .iter()
            .flat_map(|slave| drives_of(block_root, slave, depth + 1))
            .collect();
    }
    let Ok(entries) = fs::read_dir(block_root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|drive| block_root.join(drive).join(device).exists())
        .collect()
}

fn drive_space(block_root: &Path, mounts: &str) -> Vec<HostSensor> {
    let mut mounted: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut seen = HashSet::new();
    for line in mounts.lines() {
        let mut fields = line.split_ascii_whitespace();
        let (Some(source), Some(target)) = (fields.next(), fields.next()) else {
            continue;
        };
        let Some(source) = source.strip_prefix("/dev/") else {
            continue;
        };
        if !seen.insert(source.to_string()) {
            continue;
        }
        let device = fs::canonicalize(Path::new("/dev").join(source))
            .ok()
            .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| source.to_string());
        for drive in drives_of(block_root, &device, 0) {
            mounted
                .entry(drive)
                .or_default()
                .push(PathBuf::from(target.replace("\\040", " ")));
        }
    }
    mounted.retain(|drive, _| !not_a_drive(drive));
    let probes: Vec<_> = mounted
        .values()
        .map(|targets| probe_space(targets))
        .collect();
    let until = Instant::now() + READ_DEADLINE;
    let mut sensors = Vec::new();
    for ((drive, targets), probe) in mounted.into_iter().zip(probes) {
        let sums = probe.and_then(|answer| {
            answer
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .ok()
        });
        let model = text_of(&block_root.join(&drive).join("device/model")).unwrap_or(drive.clone());
        let folder = vec![group_folder(Group::Drives), model];
        let parts = [
            (
                "used-space",
                // i18n: a sensor of the computer: the share of a drive that is in use
                tr("Used Space"),
                Unit::Percent,
                SpacePart::UsedPercent,
            ),
            (
                "free-space",
                // i18n: a sensor of the computer: what is free on a drive, in gibibytes
                tr("Free Space"),
                Unit::Gigabyte,
                SpacePart::Free,
            ),
            (
                "total-space",
                // i18n: a sensor of the computer: how much a drive holds, in gibibytes
                tr("Total Space"),
                Unit::Gigabyte,
                SpacePart::Total,
            ),
        ];
        for (key, name, unit, part) in parts {
            let sensor = HostSensor {
                id: format!("drive/{drive}/{key}"),
                name,
                unit,
                folder: folder.clone(),
                source: Source::Space(targets.clone(), part),
                group: Group::Drives,
                drive: Some(drive.clone()),
                hwmon: None,
            };
            let readable = match &sums {
                Some(Ok(sums)) => space_part(*sums, part).is_ok(),
                Some(Err(_)) => false,
                None => true,
            };
            if readable {
                sensors.push(sensor);
            }
        }
    }
    sensors
}

fn probe_space(targets: &[PathBuf]) -> Option<mpsc::Receiver<io::Result<(f64, f64, f64)>>> {
    let (sender, answer) = mpsc::channel();
    let targets = targets.to_vec();
    thread::Builder::new()
        .name("drive probe".into())
        .spawn(move || {
            let _ = sender.send(space_sums(&targets));
        })
        .ok()?;
    Some(answer)
}

pub struct Roots {
    pub block: PathBuf,
    pub net: PathBuf,
    pub board: Option<String>,
}

impl Roots {
    pub fn system() -> Self {
        Self {
            block: PathBuf::from("/sys/block"),
            net: PathBuf::from(NET_ROOT),
            board: text_of(Path::new("/sys/class/dmi/id/board_name")),
        }
    }
}

fn measures_memory(chip: &str) -> bool {
    ["spd5118", "jc42", "ee1004"]
        .iter()
        .any(|name| chip.starts_with(name))
}

fn drive_on(block_root: &Path, device: &Path) -> Option<String> {
    let mut drives: Vec<String> = fs::read_dir(block_root)
        .ok()?
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|drive| !not_a_drive(drive))
        .filter(|drive| {
            fs::canonicalize(block_root.join(drive).join("device")).is_ok_and(|path| path == device)
        })
        .collect();
    drives.sort();
    drives.into_iter().next()
}

fn interfaces_in(net_root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(net_root) else {
        return Vec::new();
    };
    let mut interfaces: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let device = fs::canonicalize(entry.path().join("device")).ok()?;
            Some((entry.file_name().to_string_lossy().into_owned(), device))
        })
        .collect();
    interfaces.sort();
    interfaces
}

fn kind_words(kind: &str, number: u32, alone: bool) -> String {
    match (kind, alone) {
        // i18n: a value of the hardware monitor: the only temperature a piece of hardware reports
        ("temp", true) => trc("hardware monitor", "Temperature"),
        // i18n: a value of the hardware monitor; {0} is its number
        ("temp", false) => trf("Temperature #{0}", &[&number]),
        // i18n: a value of the hardware monitor: the only fan speed a piece of hardware reports
        ("fan", true) => trc("hardware monitor", "Fan"),
        // i18n: a value of the hardware monitor: a fan's speed; {0} is its number
        ("fan", false) => trf("Fan #{0}", &[&number]),
        // i18n: a value of the hardware monitor: the only power in watts a piece of hardware reports
        ("power" | "energy", true) => trc("hardware monitor", "Power"),
        // i18n: a value of the hardware monitor: a power in watts; {0} is its number
        ("power" | "energy", false) => trf("Power #{0}", &[&number]),
        // i18n: a value of the hardware monitor: the only voltage a piece of hardware reports
        ("in", true) => trc("hardware monitor", "Voltage"),
        // i18n: a value of the hardware monitor; {0} is its number
        ("in", false) => trf("Voltage #{0}", &[&number]),
        // i18n: a value of the hardware monitor: the only electric current a piece of hardware reports
        ("curr", true) => trc("hardware monitor", "Current"),
        // i18n: a value of the hardware monitor: an electric current; {0} is its number
        ("curr", false) => trf("Current #{0}", &[&number]),
        _ => format!("{kind}{number}"),
    }
}

#[derive(Debug, Clone, Copy)]
enum GpuWords {
    Core,
    HotSpot,
    Memory,
    Fan,
    Power,
    CoreClock,
    MemoryClock,
    MemoryUsed,
    MemoryTotal,
}

fn gpu_words(words: GpuWords) -> String {
    match words {
        // i18n: a value of a graphics card: the temperature or the load of its chip
        GpuWords::Core => tr("GPU Core"),
        // i18n: a value of a graphics card: the hottest spot of its chip
        GpuWords::HotSpot => tr("GPU Hot Spot"),
        // i18n: a value of a graphics card: the temperature of its memory
        GpuWords::Memory => tr("GPU Memory"),
        // i18n: a value of a graphics card: how fast its fan turns
        GpuWords::Fan => tr("GPU Fan"),
        // i18n: a value of a graphics card: the power it takes, in watts
        GpuWords::Power => tr("GPU Power"),
        // i18n: a value of a graphics card: the clock of its chip
        GpuWords::CoreClock => tr("GPU Core Clock"),
        // i18n: a value of a graphics card: the clock of its memory
        GpuWords::MemoryClock => tr("GPU Memory Clock"),
        // i18n: a value of a graphics card: how much of its memory is in use, in mebibytes
        GpuWords::MemoryUsed => tr("GPU Memory Used"),
        // i18n: a value of a graphics card: how much memory it has, in mebibytes
        GpuWords::MemoryTotal => tr("GPU Memory Total"),
    }
}

fn input_words(chip: &str, kind: &str, number: u32, label: Option<&str>, alone: bool) -> String {
    let numbered =
        |label: &str, prefix: &str| -> Option<u32> { label.strip_prefix(prefix)?.parse().ok() };
    if chip.starts_with("amdgpu") {
        match (kind, label) {
            ("temp", Some("edge")) => return gpu_words(GpuWords::Core),
            ("temp", Some("junction")) => return gpu_words(GpuWords::HotSpot),
            ("temp", Some("mem")) => return gpu_words(GpuWords::Memory),
            ("fan", _) if alone => return gpu_words(GpuWords::Fan),
            ("power", Some("PPT")) => return gpu_words(GpuWords::Power),
            _ => {}
        }
    }
    let Some(label) = label else {
        return kind_words(kind, number, alone);
    };
    if chip.starts_with("k10temp") || chip.starts_with("zenpower") {
        if label == "Tctl" {
            // i18n: a temperature of an AMD processor, what its control works with
            return tr("Core (Tctl/Tdie)");
        }
        if label == "Tdie" {
            // i18n: a temperature of an AMD processor
            return tr("Core (Tdie)");
        }
        if let Some(ccd) = numbered(label, "Tccd") {
            // i18n: a temperature of an AMD processor: of one of its core dies; {0} is its number
            return trf("CCD{0} (Tdie)", &[&ccd]);
        }
    }
    if chip.starts_with("zenergy") || chip.starts_with("amd_energy") {
        if let Some(core) = numbered(label, "Ecore") {
            // i18n: the power one core of the processor takes, as the processor itself counts it; {0}
            // i18n: is the core's number
            return trf("Core #{0} (SMU)", &[&(core + 1)]);
        }
        if numbered(label, "Esocket").is_some() {
            // i18n: the power the whole processor takes, as the processor itself counts it
            return tr("Package (SMU)");
        }
    }
    if chip.starts_with("nvme") {
        if label == "Composite" {
            return kind_words(kind, number, true);
        }
        if let Some(sensor) = numbered(label, "Sensor ") {
            return kind_words(kind, sensor, false);
        }
    }
    label.to_string()
}

fn tachometer(chip: &str, number: u32, label: Option<&str>) -> bool {
    if label.is_some_and(|label| label.ends_with(FLOW_LABEL_END)) {
        return false;
    }
    match chip {
        "highflow" | "highflownext" | "leakshield" => false,
        "poweradjust3" => number == 1,
        "d5next" | "aquastreamultimate" | "aquastreamxt" => (1..=2).contains(&number),
        "aquaero" | "quadro" => (1..=4).contains(&number),
        "octo" => (1..=8).contains(&number),
        _ => true,
    }
}

pub fn discover(hwmon_root: &Path) -> Vec<HostSensor> {
    discover_in(hwmon_root, &Roots::system())
}

pub fn discover_in(hwmon_root: &Path, roots: &Roots) -> Vec<HostSensor> {
    let Ok(entries) = fs::read_dir(hwmon_root) else {
        return Vec::new();
    };
    let mut chips: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    chips.sort();
    let interfaces = interfaces_in(&roots.net);
    let mut modules: Vec<String> = chips
        .iter()
        .filter(|chip| text_of(&chip.join("name")).is_some_and(|name| measures_memory(&name)))
        .filter_map(|chip| fs::canonicalize(chip.join("device")).ok())
        .map(|device| device.display().to_string())
        .collect();
    modules.sort();

    let chip_ids = chip_ids(&chips);
    let mut sensors = Vec::new();
    for (chip, chip_id) in chips.into_iter().zip(&chip_ids) {
        let Ok(name) = fs::read_to_string(chip.join("name")) else {
            continue;
        };
        let name = name.trim();
        let device_path = fs::canonicalize(chip.join("device")).ok();
        let hidraw = device_path.as_ref().and_then(|path| {
            fs::read_dir(path.join("hidraw"))
                .ok()?
                .flatten()
                .find_map(|entry| entry.file_name().into_string().ok())
        });
        let interface = device_path.as_ref().and_then(|path| {
            interfaces
                .iter()
                .find(|(_, device)| path.starts_with(device))
                .map(|(interface, _)| interface.clone())
        });
        let module = device_path
            .as_ref()
            .filter(|_| measures_memory(name))
            .and_then(|path| {
                let path = path.display().to_string();
                modules.iter().position(|module| *module == path)
            });
        let group = if interface.is_some() {
            Group::Network
        } else if module.is_some() {
            Group::Memory
        } else {
            group_of(name, device_path.as_deref())
        };
        let model = || {
            text_of(&chip.join("device/model"))
                .or_else(|| text_of(&chip.join("device/product_name")))
        };
        let aqua_computer_product = device_path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|device| device.to_str())
            .and_then(usb_hid_parts)
            .filter(|(vendor, _)| {
                u16::from_str_radix(vendor, 16) == Ok(coldplate_proto::devices::USB_VENDOR_ID)
            })
            .map(|(_, product)| product);
        let unique = chip_ids.iter().filter(|id| *id == chip_id).count() == 1;
        let temperatures_wrap =
            aqua_computer_product.is_some() && TEMPERATURES_READ_UNSIGNED.contains(&name);
        let hwmon = Chip {
            name: name.to_owned(),
            hidraw,
            hid: device_path
                .as_deref()
                .filter(|_| aqua_computer_product.is_some())
                .and_then(Path::file_name)
                .map(ToOwned::to_owned),
        };
        let cooling = aqua_computer_product
            .and_then(|product| u16::from_str_radix(product, 16).ok())
            .and_then(coldplate_proto::devices::lookup)
            .map(|known| {
                if let Some((model, code)) = chip_code(chip_id)
                    && chip_ids
                        .iter()
                        .any(|id| id != chip_id && id.starts_with(model))
                {
                    format!("{} {code}", known.name)
                } else {
                    known.name.to_owned()
                }
            });
        let (hardware, own) = match (group, &interface, module) {
            (Group::Network, Some(interface), _) => (Some(interface.clone()), true),
            // i18n: a memory module, as a folder of values; {0} is its number
            (Group::Memory, _, Some(module)) => (Some(trf("DIMM #{0}", &[&(module + 1)])), true),
            (Group::Drives | Group::Graphics, _, _) => (model(), true),
            (Group::Processor, _, _) => (None, true),
            (Group::Boards, _, _) if cooling.is_some() => (cooling, true),
            (Group::Boards, _, _) => (roots.board.clone(), false),
            _ => (None, false),
        };
        let own = own && (hardware.is_some() || group == Group::Processor);
        let folder = vec![
            group_folder(group),
            hardware.unwrap_or_else(|| name.to_string()),
        ];
        let drive = device_path
            .as_ref()
            .filter(|_| group == Group::Drives)
            .and_then(|path| drive_on(&roots.block, path));

        for (kind, unit, multiply, divide) in HWMON_KINDS {
            let numbers = inputs(&chip, kind);
            let alone = numbers.len() == 1;
            for number in numbers {
                let label = fs::read_to_string(chip.join(format!("{kind}{number}_label")))
                    .ok()
                    .map(|label| label.trim().to_string())
                    .filter(|label| !label.is_empty());
                let words = if own {
                    input_words(name, kind, number, label.as_deref(), alone)
                } else {
                    match &label {
                        Some(label) => format!("{name} {label}"),
                        None => format!("{name} {kind}{number}"),
                    }
                };
                let input = chip.join(format!("{kind}{number}_input"));
                let none = label
                    .as_deref()
                    .filter(|label| kind == "fan" && label.ends_with(FLOW_LABEL_END))
                    .map(|_| NO_FLOW);
                let corrected = label
                    .as_deref()
                    .filter(|_| kind == "fan")
                    .and_then(|label| {
                        if let Some(words) = label
                            .strip_suffix(FLOW_LABEL_END)
                            .filter(|_| FLOW_IN_TENTHS.contains(&name))
                        {
                            return Some(("flow", words.trim_end(), Unit::LitrePerHour, 10, 1));
                        }
                        IN_OWN_UNITS
                            .iter()
                            .find(|row| row.0 == name && row.1 == label)
                            .map(|row| {
                                let words = match row.2 {
                                    "conductivity" => tr_static("Conductivity"),
                                    _ => row.1.split_once(" [").map_or(row.1, |(words, _)| words),
                                };
                                (row.2, words, row.3, row.4, row.5)
                            })
                    })
                    .map(|(stem, label, unit, multiply, divide)| HostSensor {
                        id: format!("hwmon/{chip_id}/{stem}{number}"),
                        name: if own {
                            label.to_string()
                        } else {
                            format!("{name} {label}")
                        },
                        unit,
                        folder: folder.clone(),
                        source: Source::Hwmon {
                            input: input.clone(),
                            multiply,
                            divide,
                            wraps_below_zero: false,
                            tachometer: false,
                            none,
                        },
                        group,
                        drive: drive.clone(),
                        hwmon: Some(hwmon.clone()),
                    });
                sensors.push(HostSensor {
                    id: format!("hwmon/{chip_id}/{kind}{number}"),
                    name: words,
                    unit,
                    folder: folder.clone(),
                    source: if kind == "energy" {
                        Source::Energy {
                            counter: input,
                            range: 0,
                            previous: Cell::new(None),
                        }
                    } else {
                        Source::Hwmon {
                            input,
                            multiply,
                            divide,
                            wraps_below_zero: temperatures_wrap && kind == "temp",
                            tachometer: kind == "fan"
                                && unique
                                && corrected.is_none()
                                && tachometer(name, number, label.as_deref()),
                            none,
                        }
                    },
                    group,
                    drive: drive.clone(),
                    hwmon: Some(hwmon.clone()),
                });
                sensors.extend(corrected);
            }
        }
    }
    sensors
}

pub fn corrected_of(id: &str, ids: &[&str]) -> Option<String> {
    corrected(id, ids, coldplate_ipc::values::software_sensor_unit)
}

pub fn raw_duplicate(id: &str, ids: &[&str]) -> bool {
    corrected(id, ids, |_| true).is_some()
}

fn corrected(id: &str, ids: &[&str], include: fn(Unit) -> bool) -> Option<String> {
    let (chip, input) = id.strip_prefix("hwmon/")?.rsplit_once('/')?;
    let number = input.strip_prefix("fan")?;
    std::iter::once("flow")
        .chain(
            IN_OWN_UNITS
                .iter()
                .filter(|row| include(row.3))
                .map(|row| row.2),
        )
        .map(|stem| format!("hwmon/{chip}/{stem}{number}"))
        .find(|corrected| ids.contains(&corrected.as_str()))
}

fn inputs(chip: &Path, kind: &str) -> Vec<u32> {
    let Ok(entries) = fs::read_dir(chip) else {
        return Vec::new();
    };
    let mut numbers: Vec<u32> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            name.strip_prefix(kind)?
                .strip_suffix("_input")?
                .parse()
                .ok()
        })
        .collect();
    numbers.sort_unstable();
    numbers
}

fn usb_hid_parts(device: &str) -> Option<(&str, &str)> {
    let (ids, counter) = device.split_once('.')?;
    let mut parts = ids.split(':');
    let (bus, vendor, product) = (parts.next()?, parts.next()?, parts.next()?);
    let hex = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_hexdigit());
    (parts.next().is_none()
        && bus == "0003"
        && vendor.len() == 4
        && product.len() == 4
        && hex(vendor)
        && hex(product)
        && hex(counter))
    .then_some((vendor, product))
}

pub fn chip_code(id: &str) -> Option<(&str, &str)> {
    id.split_once("-sn").or_else(|| id.split_once("-port"))
}

fn lasting_chip_id(name: &str, device: &Path, by_port: bool) -> Option<String> {
    let (vendor, product) = usb_hid_parts(device.file_name()?.to_str()?)?;
    let serial = text_of(&device.join("uevent")).and_then(|uevent| {
        uevent
            .lines()
            .find_map(|line| line.strip_prefix("HID_UNIQ="))
            .map(str::trim)
            .filter(|serial| !serial.is_empty())
            .map(str::to_string)
    });
    if let (Some(serial), false) = (serial, by_port) {
        return Some(format!(
            "{name}@usb-{vendor}:{product}-sn{:08x}",
            coldplate_ipc::short_hash(&serial)
        ));
    }
    let interface = device.parent()?.file_name()?.to_str()?;
    let (port, _) = interface.split_once(':')?;
    Some(format!("{name}@usb-{vendor}:{product}-port{port}"))
}

fn chip_ids(chips: &[PathBuf]) -> Vec<String> {
    let described: Vec<(String, Option<PathBuf>)> = chips
        .iter()
        .map(|chip| {
            (
                text_of(&chip.join("name")).unwrap_or_default(),
                fs::canonicalize(chip.join("device")).ok(),
            )
        })
        .collect();
    let lasting = |by_port: bool| -> Vec<Option<String>> {
        described
            .iter()
            .map(|(name, device)| {
                device
                    .as_deref()
                    .and_then(|device| lasting_chip_id(name, device, by_port))
            })
            .collect()
    };
    let (by_serial, by_port) = (lasting(false), lasting(true));
    let unique = |ids: &[Option<String>], index: usize| {
        ids[index]
            .clone()
            .filter(|id| ids.iter().flatten().filter(|other| *other == id).count() == 1)
    };
    described
        .iter()
        .enumerate()
        .map(|(index, (name, device))| {
            unique(&by_serial, index)
                .or_else(|| unique(&by_port, index))
                .unwrap_or_else(|| match device.as_deref().and_then(Path::file_name) {
                    Some(device) => format!("{name}@{}", device.to_string_lossy()),
                    None => name.clone(),
                })
        })
        .collect()
}

pub fn renamed(old: &str, current: &[&str]) -> Option<String> {
    let (prefix, id) = match old.strip_prefix("host/") {
        Some(id) => ("host/", id),
        None => ("", old),
    };
    let (chip, input) = id.strip_prefix("hwmon/")?.split_once('/')?;
    let (name, device) = chip.rsplit_once('@')?;
    let (vendor, product) = usb_hid_parts(device)?;
    let start = format!("hwmon/{name}@usb-{vendor}:{product}-");
    let end = format!("/{input}");
    let mut found = current.iter().filter(|id| {
        id.len() > start.len() + end.len()
            && id.starts_with(&start)
            && id.ends_with(&end)
            && !id[start.len()..id.len() - end.len()].contains('/')
    });
    let first = found.next()?;
    found.next().is_none().then(|| format!("{prefix}{first}"))
}

pub fn rename_in_json(
    value: &mut serde_json::Value,
    rename: &dyn Fn(&str) -> Option<String>,
) -> bool {
    match value {
        serde_json::Value::String(text) => match rename(text) {
            Some(new) => {
                *text = new;
                true
            }
            None => false,
        },
        serde_json::Value::Array(items) => items.iter_mut().fold(false, |changed, item| {
            rename_in_json(item, rename) | changed
        }),
        serde_json::Value::Object(fields) => {
            let mut changed = false;
            let keys: Vec<String> = fields.keys().cloned().collect();
            for key in keys {
                let Some(mut item) = fields.remove(&key) else {
                    continue;
                };
                changed |= rename_in_json(&mut item, rename);
                let new_key = rename(&key);
                changed |= new_key.is_some();
                fields.insert(new_key.unwrap_or(key), item);
            }
            changed
        }
        _ => false,
    }
}

pub fn hwmon_layout(hwmon_root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(hwmon_root) else {
        return Vec::new();
    };
    let mut layout: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|entry| {
            let target = fs::read_link(entry.path()).unwrap_or_default();
            (entry.file_name().to_string_lossy().into_owned(), target)
        })
        .collect();
    layout.sort();
    layout
}

pub fn fan_programs(running: &HashSet<String>) -> Vec<String> {
    coldplate_ipc::FAN_PROGRAMS
        .iter()
        .filter(|program| running.contains(**program))
        .map(|program| (*program).to_string())
        .collect()
}

pub fn holders_of(node: &Path) -> Vec<String> {
    let own = std::process::id().to_string();
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut holders: Vec<String> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name != own && name.bytes().all(|byte| byte.is_ascii_digit())
        })
        .filter(|entry| {
            fs::read_dir(entry.path().join("fd")).is_ok_and(|fds| {
                fds.flatten()
                    .any(|fd| fs::read_link(fd.path()).is_ok_and(|target| target == node))
            })
        })
        .filter_map(|entry| text_of(&entry.path().join("comm")))
        .collect();
    holders.sort();
    holders.dedup();
    holders
}

fn not_a_number(what: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{what} does not hold a number"),
    )
}

fn processor_times_in(stat: &str, cpu: Option<usize>) -> Option<(u64, u64)> {
    let wanted = cpu.map_or_else(|| "cpu".to_string(), |cpu| format!("cpu{cpu}"));
    let mut fields = stat
        .lines()
        .map(str::split_ascii_whitespace)
        .find_map(|mut fields| (fields.next()? == wanted).then_some(fields))?;
    let times: Vec<u64> = fields
        .by_ref()
        .map_while(|field| field.parse().ok())
        .collect();
    let total: u64 = times.iter().take(8).sum();
    let idle = times.get(3)? + times.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

fn times_of(stat: &str, cpus: &[usize]) -> Option<(u64, u64)> {
    if cpus.is_empty() {
        return processor_times_in(stat, None);
    }
    cpus.iter().try_fold((0, 0), |(busy, total), &cpu| {
        let (more_busy, more_total) = processor_times_in(stat, Some(cpu))?;
        Some((busy + more_busy, total + more_total))
    })
}

fn processor_times() -> io::Result<(u64, u64)> {
    processor_times_in(&fs::read_to_string("/proc/stat")?, None)
        .ok_or_else(|| not_a_number("/proc/stat"))
}

fn busy_share(before: (u64, u64), now: (u64, u64)) -> Option<u64> {
    let busy = now.0.saturating_sub(before.0);
    let total = now.1.saturating_sub(before.1);
    (total > 0).then(|| busy * 10_000 / total)
}

fn meminfo_field(meminfo: &str, name: &str) -> Option<f64> {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
        .split_ascii_whitespace()
        .next()?
        .parse()
        .ok()
}

fn memory_in(meminfo: &str, part: MemoryPart) -> Option<f64> {
    let field = |name: &str| meminfo_field(meminfo, name);
    let swap = matches!(
        part,
        MemoryPart::Percent { swap: true }
            | MemoryPart::Used { swap: true }
            | MemoryPart::Available { swap: true }
    );
    let (mut total, mut available) = (field("MemTotal")?, field("MemAvailable")?);
    if swap {
        total += field("SwapTotal").unwrap_or(0.0);
        available += field("SwapFree").unwrap_or(0.0);
    }
    if total <= 0.0 {
        return None;
    }
    let gigabytes = |kilobytes: f64| kilobytes * 1024.0 / GIGABYTE;
    Some(match part {
        MemoryPart::Percent { .. } => (total - available) / total * 100.0,
        MemoryPart::Used { .. } => gigabytes(total - available),
        MemoryPart::Available { .. } => gigabytes(available),
    })
}

fn processor_frequency(files: &[PathBuf]) -> io::Result<f64> {
    let mut sum = 0.0;
    let mut count = 0u32;
    for file in files {
        if let Ok(text) = fs::read_to_string(file)
            && let Ok(kilohertz) = text.trim().parse::<f64>()
        {
            sum += kilohertz / 1000.0;
            count += 1;
        }
    }
    if count == 0 {
        return Err(io::Error::other("no processor reports its frequency"));
    }
    Ok(sum / f64::from(count))
}

fn space_of(path: &Path) -> io::Result<(f64, f64, f64)> {
    let text = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| io::Error::other("a path with a zero byte"))?;
    // SAFETY: `statvfs` is a plain C struct of integers, for which all zero
    // bytes are a valid value.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `statvfs` only writes into the struct handed to it, and the
    // path is a valid C string for the length of the call.
    if unsafe { libc::statvfs(text.as_ptr(), &raw mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let block = stat.f_frsize as f64;
    let size = stat.f_blocks as f64 * block;
    let used = (stat.f_blocks.saturating_sub(stat.f_bfree)) as f64 * block;
    let available = stat.f_bavail as f64 * block;
    Ok((size, used, available))
}

fn space_sums(targets: &[PathBuf]) -> io::Result<(f64, f64, f64)> {
    let (mut size, mut used, mut available) = (0.0, 0.0, 0.0);
    for target in targets {
        let (more_size, more_used, more_available) = space_of(target)?;
        size += more_size;
        used += more_used;
        available += more_available;
    }
    Ok((size, used, available))
}

fn space(targets: &[PathBuf], part: SpacePart) -> io::Result<f64> {
    space_part(space_sums(targets)?, part)
}

fn space_part((size, used, available): (f64, f64, f64), part: SpacePart) -> io::Result<f64> {
    match part {
        SpacePart::UsedPercent if used + available > 0.0 => Ok(used / (used + available) * 100.0),
        SpacePart::UsedPercent => Err(io::Error::other("the drive holds nothing")),
        SpacePart::Free => Ok(available / GIGABYTE),
        SpacePart::Total => Ok(size / GIGABYTE),
    }
}

fn per_second(
    count: u64,
    previous: &Cell<Option<(u64, Instant)>>,
    wraps_at: u64,
    now: Instant,
) -> io::Result<f64> {
    let Some((before, then)) = previous.replace(Some((count, now))) else {
        return Err(io::Error::other(
            "the rate is known from the second reading on",
        ));
    };
    let seconds = now.duration_since(then).as_secs_f64();
    if seconds <= 0.0 {
        return Err(io::Error::other(
            "no time has passed since the last reading",
        ));
    }
    let grown = if count >= before {
        count - before
    } else if wraps_at > 0 {
        wraps_at - before + count
    } else {
        0
    };
    Ok(grown as f64 / seconds)
}

fn utilization(bytes_a_second: f64, megabits: f64) -> f64 {
    (bytes_a_second * 8.0 / (megabits * 1.0e6) * 100.0).min(100.0)
}

fn number_in(path: &Path) -> io::Result<u64> {
    fs::read_to_string(path)?
        .trim()
        .parse()
        .map_err(|_| not_a_number(path.display()))
}

fn clock_part(part: ClockPart) -> io::Result<i64> {
    use chrono::{Datelike as _, Timelike as _};
    let local = chrono::Local::now();
    let utc = local.with_timezone(&chrono::Utc);
    let of = |utc_part: bool, local_part: u32, utc_value: u32| {
        i64::from(if utc_part { utc_value } else { local_part })
    };
    Ok(match part {
        ClockPart::Hour => i64::from(local.hour()),
        ClockPart::Minute => i64::from(local.minute()),
        ClockPart::Weekday => i64::from(local.weekday().number_from_monday()),
        ClockPart::DayMinutes => i64::from(local.hour() * 60 + local.minute()),
        ClockPart::Second { utc: u } => of(u, local.second(), utc.second()),
        ClockPart::Minutes { utc: u } => of(u, local.minute(), utc.minute()),
        ClockPart::Hours { utc: u } => of(u, local.hour(), utc.hour()),
        ClockPart::Day { utc: u } => of(u, local.day(), utc.day()),
        ClockPart::DayOfWeek { utc: u } => of(
            u,
            local.weekday().num_days_from_sunday(),
            utc.weekday().num_days_from_sunday(),
        ),
        ClockPart::DayOfYear { utc: u } => of(u, local.ordinal(), utc.ordinal()),
        ClockPart::Month { utc: u } => of(u, local.month(), utc.month()),
        ClockPart::Year { utc: u } => i64::from(if u { utc.year() } else { local.year() }),
        ClockPart::UnixTime => utc.timestamp(),
        ClockPart::Uptime => {
            let text = fs::read_to_string("/proc/uptime")?;
            let seconds: f64 = text
                .split_ascii_whitespace()
                .next()
                .and_then(|seconds| seconds.parse().ok())
                .ok_or_else(|| not_a_number("/proc/uptime"))?;
            seconds as i64
        }
    })
}

impl HostSensor {
    pub(crate) fn still_on_usb(&self, serial: &str) -> bool {
        let Source::Hwmon { input, .. } = &self.source else {
            return false;
        };
        let Some(chip) = input.parent() else {
            return false;
        };
        let Ok(hid) = fs::canonicalize(chip.join("device")) else {
            return false;
        };
        self.chip_on(&hid).is_some()
            && text_of(&hid.join("uevent")).is_some_and(|text| {
                text.lines()
                    .any(|line| line.strip_prefix("HID_UNIQ=") == Some(serial))
            })
    }

    pub(crate) fn chip_on(&self, hid: &Path) -> Option<&str> {
        if self.hwmon.as_ref()?.hid.as_deref()? != hid.file_name()? {
            return None;
        }
        Some(self.id.rsplit_once('/')?.0)
    }

    pub fn on_hidraw(&self, node: &Path) -> bool {
        let hidraw = self.hwmon.as_ref().and_then(|chip| chip.hidraw.as_deref());
        hidraw.is_some() && node.file_name().and_then(|name| name.to_str()) == hidraw
    }

    fn job(&self) -> Option<(ChipKey, String, Job)> {
        match &self.source {
            Source::Hwmon { input: file, .. } | Source::Energy { counter: file, .. } => {
                let dir = file.parent().unwrap_or(Path::new("/")).to_path_buf();
                let label = match &self.hwmon {
                    Some(chip) => chip.name.clone(),
                    None => dir.display().to_string(),
                };
                Some((ChipKey::Dir(dir), label, Job::File(file.clone())))
            }
            Source::Space(targets, part) => {
                let label = match &self.drive {
                    Some(drive) => drive.clone(),
                    None => targets
                        .first()
                        .map(|target| target.display().to_string())
                        .unwrap_or_default(),
                };
                Some((ChipKey::Drive(targets.clone()), label, Job::Space(*part)))
            }
            _ => None,
        }
    }

    fn read_text(&self, text: &str, at: Instant) -> io::Result<i64> {
        match &self.source {
            Source::Hwmon {
                input,
                multiply,
                divide,
                wraps_below_zero,
                none,
                ..
            } => {
                let mut raw: i64 = text
                    .trim()
                    .parse()
                    .map_err(|_| not_a_number(input.display()))?;
                if ERRNO_AS_U32.contains(&raw) {
                    return Err(io::Error::other(format!(
                        "{} holds the error number -{}",
                        input.display(),
                        (1 << 32) - raw
                    )));
                }
                if Some(raw) == *none {
                    return Err(io::Error::other(format!(
                        "{} holds {raw}, which marks no reading",
                        input.display()
                    )));
                }
                if *wraps_below_zero {
                    if [TEMPERATURE_NO_VALUE, -TEMPERATURE_NO_VALUE].contains(&raw) {
                        return Err(io::Error::other(format!(
                            "{} holds {raw}, the device's 0x8000: no reading",
                            input.display()
                        )));
                    }
                    if TEMPERATURE_WRAPPED.contains(&raw) {
                        raw -= 655_360;
                    }
                }
                Ok((raw * multiply + divide / 2).div_euclid(*divide))
            }
            Source::Energy {
                counter,
                range,
                previous,
            } => {
                let count = text
                    .trim()
                    .parse()
                    .map_err(|_| not_a_number(counter.display()))?;
                let microwatts = per_second(count, previous, *range, at)?;
                Ok((microwatts / 1.0e6 * 100.0).round() as i64)
            }
            Source::Space(..) => {
                let value: f64 = text.parse().map_err(|_| not_a_number("a drive's fill"))?;
                Ok((value * 100.0).round() as i64)
            }
            _ => self.read(),
        }
    }

    pub fn read(&self) -> io::Result<i64> {
        let hundredths = match &self.source {
            Source::Hwmon { input: file, .. } | Source::Energy { counter: file, .. } => {
                return self.read_text(&fs::read_to_string(file)?, Instant::now());
            }
            Source::Nvidia(index, reading) => i64::from(nvidia::read_one(*index, *reading)?),
            Source::ProcessorLoad { cpus, previous } => {
                let stat = fs::read_to_string("/proc/stat")?;
                let now = times_of(&stat, cpus).ok_or_else(|| not_a_number("/proc/stat"))?;
                let Some(before) = previous.replace(Some(now)) else {
                    return Err(io::Error::other(
                        "the load is known from the second reading on",
                    ));
                };
                busy_share(before, now)
                    .ok_or_else(|| io::Error::other("no time has passed since the last reading"))?
                    as i64
            }
            Source::BusiestCore { cores, previous } => {
                let stat = fs::read_to_string("/proc/stat")?;
                let mut previous = previous.borrow_mut();
                let mut busiest = None;
                for (cpus, before) in cores.iter().zip(previous.iter_mut()) {
                    let now = times_of(&stat, cpus).ok_or_else(|| not_a_number("/proc/stat"))?;
                    if let Some(share) = before
                        .replace(now)
                        .and_then(|before| busy_share(before, now))
                    {
                        busiest = busiest.max(Some(share));
                    }
                }
                busiest.ok_or_else(|| {
                    io::Error::other("the load is known from the second reading on")
                })? as i64
            }
            Source::Memory(part) => {
                let value = memory_in(&fs::read_to_string("/proc/meminfo")?, *part)
                    .ok_or_else(|| not_a_number("/proc/meminfo"))?;
                (value * 100.0).round() as i64
            }
            Source::ProcessorFrequency(files) => {
                (processor_frequency(files)? * 100.0).round() as i64
            }
            Source::Space(targets, part) => (space(targets, *part)? * 100.0).round() as i64,
            Source::Clock(part) => 100 * clock_part(*part)?,
            Source::Network { counter, previous } => {
                let bytes = per_second(number_in(counter)?, previous, 0, Instant::now())?;
                (bytes / 1.0e6 * 100.0).round() as i64
            }
            Source::Total(counter) => {
                (number_in(counter)? as f64 / GIGABYTE * 100.0).round() as i64
            }
            Source::Utilization {
                interface,
                wifi,
                previous,
            } => {
                let counters = interface.join("statistics");
                let bytes = number_in(&counters.join("rx_bytes"))?
                    .saturating_add(number_in(&counters.join("tx_bytes"))?);
                let rate = per_second(bytes, previous, 0, Instant::now())?;
                let speed = match wifi {
                    Some(index) => crate::wifi::speed(*index)?,
                    None => fs::read_to_string(interface.join("speed"))?
                        .trim()
                        .parse::<f64>()
                        .map_err(|_| not_a_number(interface.display()))?,
                };
                if speed <= 0.0 {
                    return Err(io::Error::other("the connection's speed is not known"));
                }
                (utilization(rate, speed) * 100.0).round() as i64
            }
            Source::Audio(levels, part) => {
                let percent = levels
                    .read(*part)
                    .ok_or_else(|| io::Error::other("nothing has been heard yet"))?;
                (percent * 100.0).round() as i64
            }
            Source::Aquaero(latest, slot) => {
                crate::aquaero::fresh(latest, *slot).ok_or_else(|| {
                    io::Error::other("the aquaero sent no reading of it in the last 10 s")
                })?
            }
        };
        Ok(hundredths)
    }
}

pub(crate) const READ_DEADLINE: Duration = Duration::from_millis(500);
const FRESH_WAIT: Duration = Duration::from_millis(100);
const FIRST_REST: Duration = Duration::from_secs(10);
const LONGEST_REST: Duration = Duration::from_secs(600);
const STALE: Duration = Duration::from_secs(10);

struct Rest {
    until: Instant,
    timeouts: u32,
}

#[derive(Default)]
struct Shared {
    generation: u64,
    asked: u64,
    done: u64,
    texts: Vec<Option<(String, Instant)>>,
    reading: Option<(usize, Instant)>,
    busy: HashSet<ChipKey>,
    resting: HashMap<ChipKey, Rest>,
    stalled: Vec<(Stalled, u64)>,
    moved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ChipKey {
    Dir(PathBuf),
    Drive(Vec<PathBuf>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Job {
    File(PathBuf),
    Space(SpacePart),
}

pub enum Stalled {
    Chip(String),
    Drive(String),
    Gpu(String),
}

struct ChipFiles {
    key: ChipKey,
    label: String,
    name: Option<String>,
    files: Vec<(usize, Job)>,
}

impl ChipFiles {
    fn read(&self) -> (Vec<Option<(String, Instant)>>, bool) {
        let named = match (&self.key, &self.name) {
            (ChipKey::Dir(dir), Some(name)) => text_of(&dir.join("name")).as_ref() == Some(name),
            _ => true,
        };
        let sums = match &self.key {
            ChipKey::Drive(targets) => space_sums(targets).ok(),
            ChipKey::Dir(_) => None,
        };
        let texts = self
            .files
            .iter()
            .map(|(_, job)| {
                let text = match job {
                    Job::File(file) => named.then(|| fs::read_to_string(file).ok()).flatten(),
                    Job::Space(part) => sums
                        .and_then(|sums| space_part(sums, *part).ok())
                        .map(|value| value.to_string()),
                };
                text.map(|text| (text, Instant::now()))
            })
            .collect();
        (texts, named)
    }
}

type Link = Arc<(Mutex<Shared>, Condvar)>;
type ChipTexts = (Vec<Option<(String, Instant)>>, Vec<(Stalled, u64)>, bool);

fn lock(link: &Link) -> std::sync::MutexGuard<'_, Shared> {
    link.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn rest_for(timeouts: u32) -> Duration {
    FIRST_REST
        .saturating_mul(1 << timeouts.saturating_sub(1).min(6))
        .min(LONGEST_REST)
}

fn rest(shared: &mut Shared, chip: &ChipFiles, now: Instant) {
    let timeouts = shared
        .resting
        .get(&chip.key)
        .map_or(0, |rest| rest.timeouts)
        + 1;
    let pause = rest_for(timeouts);
    shared.resting.insert(
        chip.key.clone(),
        Rest {
            until: now + pause,
            timeouts,
        },
    );
    for (slot, _) in &chip.files {
        shared.texts[*slot] = None;
    }
    let stalled = match chip.key {
        ChipKey::Dir(_) => Stalled::Chip(chip.label.clone()),
        ChipKey::Drive(_) => Stalled::Drive(chip.label.clone()),
    };
    shared.stalled.push((stalled, pause.as_secs()));
}

fn read_rounds(link: &Link, chips: &[ChipFiles], generation: u64) {
    let mut done = 0;
    loop {
        let round = {
            let mut shared = lock(link);
            while shared.generation == generation && shared.asked == done {
                shared = link.1.wait(shared).unwrap_or_else(PoisonError::into_inner);
            }
            if shared.generation != generation {
                return;
            }
            shared.asked
        };
        for (index, chip) in chips.iter().enumerate() {
            {
                let mut shared = lock(link);
                if shared.generation != generation {
                    return;
                }
                let now = Instant::now();
                if shared
                    .resting
                    .get(&chip.key)
                    .is_some_and(|rest| rest.until > now)
                {
                    for (slot, _) in &chip.files {
                        shared.texts[*slot] = None;
                    }
                    continue;
                }
                if !shared.busy.insert(chip.key.clone()) {
                    for (slot, _) in &chip.files {
                        shared.texts[*slot] = None;
                    }
                    continue;
                }
                shared.reading = Some((index, now));
            }
            let started = Instant::now();
            let (texts, named) = chip.read();
            let took = started.elapsed();
            let mut shared = lock(link);
            shared.busy.remove(&chip.key);
            if shared.generation != generation {
                return;
            }
            shared.reading = None;
            shared.moved |= !named;
            if took > READ_DEADLINE {
                rest(&mut shared, chip, Instant::now());
                continue;
            }
            shared.resting.remove(&chip.key);
            for ((slot, _), text) in chip.files.iter().zip(texts) {
                shared.texts[*slot] = text;
            }
        }
        let mut shared = lock(link);
        if shared.generation != generation {
            return;
        }
        shared.done = round;
        done = round;
        link.1.notify_all();
    }
}

pub struct Readings {
    pub values: Vec<Option<i64>>,
    pub stalled: Vec<(Stalled, u64)>,
    pub moved: bool,
}

#[derive(Default)]
pub struct Reader {
    link: Link,
    chips: Arc<Vec<ChipFiles>>,
    slots: Vec<Option<usize>>,
    last: Vec<(Option<Instant>, Option<i64>)>,
    speed_times: HashMap<String, Instant>,
    threadless: bool,
    gpus: Vec<(u32, nvidia::Reading)>,
}

impl Reader {
    pub fn set(&mut self, sensors: &[HostSensor]) {
        let mut chips: Vec<ChipFiles> = Vec::new();
        let mut slots = Vec::with_capacity(sensors.len());
        let mut count = 0;
        for sensor in sensors {
            let Some((key, label, job)) = sensor.job() else {
                slots.push(None);
                continue;
            };
            let name = sensor.hwmon.as_ref().map(|chip| chip.name.clone());
            let at = match chips.iter().position(|chip| chip.key == key) {
                Some(at) => at,
                None => {
                    chips.push(ChipFiles {
                        key,
                        label,
                        name,
                        files: Vec::new(),
                    });
                    chips.len() - 1
                }
            };
            chips[at].files.push((count, job));
            slots.push(Some(count));
            count += 1;
        }
        self.slots = slots;
        self.last = vec![(None, None); sensors.len()];
        self.gpus = sensors
            .iter()
            .filter_map(|sensor| match sensor.source {
                Source::Nvidia(index, reading) => Some((index, reading)),
                _ => None,
            })
            .collect();
        let old = std::mem::replace(&mut self.chips, Arc::new(chips));
        let generation = {
            let mut shared = lock(&self.link);
            let mut kept = HashMap::new();
            for chip in old.iter().filter(|chip| !shared.busy.contains(&chip.key)) {
                for (slot, job) in &chip.files {
                    if let Some(Some(text)) = shared.texts.get(*slot) {
                        kept.insert((&chip.key, &chip.name, job), text.clone());
                    }
                }
            }
            let mut texts = vec![None; count];
            for chip in self.chips.iter() {
                for (slot, job) in &chip.files {
                    texts[*slot] = kept.get(&(&chip.key, &chip.name, job)).cloned();
                }
            }
            shared.generation += 1;
            shared.asked = 1;
            shared.done = 0;
            shared.reading = None;
            shared.texts = texts;
            shared.resting.retain(|key, _| {
                let name = |chips: &[ChipFiles]| {
                    chips
                        .iter()
                        .find(|chip| chip.key == *key)
                        .map(|chip| chip.name.clone())
                };
                name(&old).is_some_and(|before| Some(before) == name(&self.chips))
            });
            self.link.1.notify_all();
            shared.generation
        };
        self.start(generation);
    }

    fn start(&mut self, generation: u64) {
        if self.chips.is_empty() {
            return;
        }
        let (link, chips) = (Arc::clone(&self.link), Arc::clone(&self.chips));
        self.threadless = thread::Builder::new()
            .name("host sensors".to_string())
            .spawn(move || read_rounds(&link, &chips, generation))
            .is_err();
    }

    pub fn read(&mut self, sensors: &[HostSensor]) -> Readings {
        if self.slots.len() != sensors.len() {
            self.set(sensors);
        }
        let until = Instant::now() + FRESH_WAIT;
        let round = nvidia::ask(&self.gpus);
        let threaded = !self.threadless && !self.chips.is_empty();
        let (texts, mut stalled, moved) = if threaded {
            self.chip_texts(until)
        } else {
            (Vec::new(), Vec::new(), false)
        };
        let mut cards = nvidia::take(round, until);
        stalled.extend(
            std::mem::take(&mut cards.stalled)
                .into_iter()
                .map(|(card, seconds)| (Stalled::Gpu(card), seconds)),
        );
        let now = Instant::now();
        let fresh = |at: &Instant| now.saturating_duration_since(*at) <= STALE;
        let values = sensors
            .iter()
            .zip(&self.slots)
            .zip(&mut self.last)
            .map(|((sensor, slot), last)| {
                if let Source::Nvidia(index, reading) = sensor.source {
                    return cards
                        .get(index, reading)
                        .filter(|(_, at)| fresh(at))
                        .map(|(value, _)| i64::from(value));
                }
                if let Source::Aquaero(latest, slot) = &sensor.source {
                    *last = crate::aquaero::timed(latest, *slot)
                        .map_or((None, None), |(at, value)| (Some(at), Some(value)));
                    return last.1;
                }
                let Some(slot) = slot.filter(|_| threaded) else {
                    return sensor.read().ok();
                };
                let Some((text, at)) = texts[slot].as_ref().filter(|(_, at)| fresh(at)) else {
                    *last = (None, None);
                    return None;
                };
                if last.0 != Some(*at) {
                    *last = (Some(*at), sensor.read_text(text, *at).ok());
                }
                last.1
            })
            .collect();
        Readings {
            values,
            stalled,
            moved: moved || cards.changed,
        }
    }

    pub(crate) fn speeds(
        &mut self,
        sensors: &[HostSensor],
        values: &[Option<i64>],
        aquaero: Option<&str>,
    ) -> Vec<SpeedInput> {
        let mut speeds = Vec::new();
        let mut times = HashMap::new();
        let aquaero = aquaero.filter(|s| !s.is_empty()).map(serial_id);
        for ((sensor, value), (at, _)) in sensors.iter().zip(values).zip(&self.last) {
            let id = match &sensor.source {
                Source::Hwmon {
                    tachometer: true, ..
                } => None,
                Source::Aquaero(_, slot) if sensor.unit == Unit::Rpm => {
                    let Some(serial) = &aquaero else { continue };
                    Some(format!("host/aquaero/{serial}/{}", slot.key()))
                }
                _ => continue,
            };
            let mut speed = SpeedInput::new(
                format!("host/{}", sensor.id),
                value.and_then(|v| u32::try_from(v / 100).ok()),
            );
            if let Some(id) = id {
                speed.key = id;
            }
            if let Some(at) = at {
                if self.speed_times.get(&speed.key) == Some(at) {
                    speed.rpm = None;
                }
                times.insert(speed.key.clone(), *at);
            }
            speeds.push(speed);
        }
        self.speed_times = times;
        speeds
    }

    fn chip_texts(&mut self, until: Instant) -> ChipTexts {
        let mut shared = lock(&self.link);
        shared.asked += 1;
        let round = shared.asked;
        self.link.1.notify_all();
        while shared.done < round {
            let now = Instant::now();
            if now >= until {
                break;
            }
            shared = self
                .link
                .1
                .wait_timeout(shared, until - now)
                .map_or_else(|poisoned| poisoned.into_inner().0, |(shared, _)| shared);
        }
        let now = Instant::now();
        let stuck = shared
            .reading
            .filter(|(_, since)| now.saturating_duration_since(*since) > READ_DEADLINE);
        let restart = if let Some((index, _)) = stuck {
            rest(&mut shared, &self.chips[index], now);
            shared.reading = None;
            shared.generation += 1;
            shared.asked = 1;
            shared.done = 0;
            Some(shared.generation)
        } else {
            None
        };
        let texts = shared.texts.clone();
        let stalled = std::mem::take(&mut shared.stalled);
        let moved = std::mem::take(&mut shared.moved);
        drop(shared);
        if let Some(generation) = restart {
            self.start(generation);
        }
        (texts, stalled, moved)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        lock(&self.link).generation += 1;
        self.link.1.notify_all();
    }
}
