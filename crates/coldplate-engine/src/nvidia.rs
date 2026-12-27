use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::io;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_ipc::i18n::trf;
use libloading::Library;

use crate::host::{READ_DEADLINE, rest_for};

const LIBRARY_NAME: &str = "libnvidia-ml.so.1";
const SUCCESS: c_int = 0;
const TEMPERATURE_GPU: c_int = 0;
const NAME_BUFFER_LEN: usize = 96;
pub const LIST_WAIT: Duration = Duration::from_millis(500);
const SHORT_REST: Duration = Duration::from_secs(1);
const QUIET: Duration = Duration::from_secs(60);

type Handle = *mut c_void;
type Init = unsafe extern "C" fn() -> c_int;
type Shutdown = unsafe extern "C" fn() -> c_int;
type GetCount = unsafe extern "C" fn(*mut c_uint) -> c_int;
type GetHandle = unsafe extern "C" fn(c_uint, *mut Handle) -> c_int;
type GetName = unsafe extern "C" fn(Handle, *mut c_char, c_uint) -> c_int;
type GetTemperature = unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int;
type GetNumber = unsafe extern "C" fn(Handle, *mut c_uint) -> c_int;
type GetUtilization = unsafe extern "C" fn(Handle, *mut Utilization) -> c_int;
type GetClock = unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int;
type GetMemory = unsafe extern "C" fn(Handle, *mut Memory) -> c_int;
const CLOCK_GRAPHICS: c_int = 0;
const CLOCK_MEMORY: c_int = 2;
const MEGABYTE: u64 = 1024 * 1024;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reading {
    Temperature,
    Load,
    Fan,
    Power,
    CoreClock,
    MemoryClock,
    MemoryUsed,
    MemoryTotal,
}

const READINGS: [Reading; 8] = [
    Reading::Temperature,
    Reading::Load,
    Reading::Fan,
    Reading::Power,
    Reading::CoreClock,
    Reading::MemoryClock,
    Reading::MemoryUsed,
    Reading::MemoryTotal,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub index: u32,
    pub name: String,
    pub readings: Vec<Reading>,
}

struct Nvml {
    shutdown: Shutdown,
    get_count: GetCount,
    get_handle: GetHandle,
    get_name: GetName,
    get_temperature: GetTemperature,
    get_utilization: Option<GetUtilization>,
    get_fan_speed: Option<GetNumber>,
    get_power_usage: Option<GetNumber>,
    get_clock: Option<GetClock>,
    get_memory: Option<GetMemory>,
    _library: Library,
}

struct Card {
    gpu: Gpu,
    handle: Handle,
}

struct Busy {
    index: u32,
    name: String,
    since: Instant,
    rested: bool,
}

#[derive(Clone, Copy)]
struct Rest {
    until: Instant,
    full: Instant,
    timeouts: u32,
}

impl Rest {
    fn after(last: Option<Self>, asked: Instant, now: Instant, short: bool) -> Self {
        if let Some(last) = last.filter(|last| asked < last.full) {
            return Self {
                until: last.full,
                ..last
            };
        }
        let timeouts = last.map_or(0, |last| last.timeouts) + 1;
        let full = now + rest_for(timeouts);
        let quiet = last.is_none_or(|last| last.timeouts == 0 && asked >= last.full + QUIET);
        Self {
            until: if short && quiet {
                now + SHORT_REST
            } else {
                full
            },
            full,
            timeouts,
        }
    }

    fn in_time(&mut self, asked: Instant) {
        if asked >= self.full {
            self.timeouts = 0;
        }
    }
}

struct Shared {
    lists_asked: u64,
    lists_done: u64,
    close: Option<u64>,
    gpus: Vec<Gpu>,
    users: usize,
    listing_since: Option<Instant>,
    wanted: Vec<(u32, Reading)>,
    asked: u64,
    done: u64,
    values: BTreeMap<(u32, Reading), (i32, Instant)>,
    reading: Option<Busy>,
    resting: BTreeMap<u32, Rest>,
    stalled: Vec<(String, u64)>,
}

static LINK: (Mutex<Shared>, Condvar) = (
    Mutex::new(Shared {
        lists_asked: 0,
        lists_done: 0,
        close: None,
        gpus: Vec::new(),
        users: 0,
        listing_since: None,
        wanted: Vec::new(),
        asked: 0,
        done: 0,
        values: BTreeMap::new(),
        reading: None,
        resting: BTreeMap::new(),
        stalled: Vec::new(),
    }),
    Condvar::new(),
);
static STARTED: OnceLock<bool> = OnceLock::new();
thread_local! {
    static HANDED: RefCell<Option<Handed>> = const { RefCell::new(None) };
}

struct Handed(Vec<Gpu>);

impl Handed {
    fn new() -> Self {
        lock().users += 1;
        Self(Vec::new())
    }
}

impl Drop for Handed {
    fn drop(&mut self) {
        let mut shared = lock();
        shared.users -= 1;
        if shared.users == 0 {
            shared.close = Some(shared.lists_asked);
            LINK.1.notify_all();
        }
    }
}

fn lock() -> MutexGuard<'static, Shared> {
    LINK.0.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wait_until(
    mut shared: MutexGuard<'static, Shared>,
    until: Instant,
    done: impl Fn(&Shared) -> bool,
) -> MutexGuard<'static, Shared> {
    while !done(&shared) {
        let now = Instant::now();
        if now >= until {
            break;
        }
        shared = LINK
            .1
            .wait_timeout(shared, until - now)
            .map_or_else(|poisoned| poisoned.into_inner().0, |(shared, _)| shared);
    }
    shared
}

fn start() -> bool {
    *STARTED.get_or_init(|| {
        thread::Builder::new()
            .name("nvidia".to_string())
            .spawn(serve)
            .is_ok()
    })
}

fn running() -> bool {
    STARTED.get().copied().unwrap_or(false)
}

fn stuck(shared: &Shared, now: Instant) -> bool {
    let late = |since: Instant| now.saturating_duration_since(since) > READ_DEADLINE;
    shared
        .reading
        .as_ref()
        .is_some_and(|busy| busy.rested || late(busy.since))
        || shared.listing_since.is_some_and(late)
}

fn unnamed(index: u32) -> String {
    // i18n: what a graphics card is called that gives no name; {0} is its number
    trf("NVIDIA GPU {0}", &[&index])
}

pub struct Listing {
    asked: Option<u64>,
    until: Instant,
}

pub fn list(wait: Duration) -> Listing {
    let now = Instant::now();
    if !start() {
        return Listing {
            asked: None,
            until: now,
        };
    }
    HANDED.with_borrow_mut(|handed| {
        handed.get_or_insert_with(Handed::new);
    });
    let mut shared = lock();
    let stuck = shared.lists_done < shared.lists_asked || stuck(&shared, now);
    shared.lists_asked += 1;
    LINK.1.notify_all();
    Listing {
        asked: Some(shared.lists_asked),
        until: if stuck { now } else { now + wait },
    }
}

impl Listing {
    pub fn answers_within(&self, wait: Duration) -> bool {
        let until = self.until.min(Instant::now() + wait);
        let done = |shared: &Shared| self.asked.is_none_or(|asked| shared.lists_done >= asked);
        done(&wait_until(lock(), until, done)) || Instant::now() >= self.until
    }

    pub fn gpus(self) -> Vec<Gpu> {
        let Some(asked) = self.asked else {
            return Vec::new();
        };
        let gpus = wait_until(lock(), self.until, |shared| shared.lists_done >= asked)
            .gpus
            .clone();
        HANDED.with_borrow_mut(|handed| {
            if let Some(handed) = handed {
                handed.0.clone_from(&gpus);
            }
        });
        gpus
    }
}

pub fn close() {
    HANDED.take();
}

pub fn forget() {
    if running() {
        lock().values.clear();
    }
}

pub fn ask(wanted: &[(u32, Reading)]) -> Option<u64> {
    if wanted.is_empty() || !running() {
        return None;
    }
    let mut shared = lock();
    if shared.wanted != wanted {
        shared.wanted = wanted.to_vec();
    }
    shared.asked += 1;
    LINK.1.notify_all();
    Some(shared.asked)
}

#[derive(Default)]
pub struct Values {
    values: BTreeMap<(u32, Reading), (i32, Instant)>,
    pub stalled: Vec<(String, u64)>,
    pub changed: bool,
}

impl Values {
    pub fn get(&self, index: u32, reading: Reading) -> Option<(i32, Instant)> {
        self.values.get(&(index, reading)).copied()
    }
}

pub fn take(asked: Option<u64>, until: Instant) -> Values {
    if !running() {
        return Values::default();
    }
    let mut shared = lock();
    if let Some(asked) = asked
        && !stuck(&shared, Instant::now())
    {
        shared = wait_until(shared, until, |shared| shared.done >= asked);
    }
    let now = Instant::now();
    let late = shared.reading.as_mut().and_then(|busy| {
        let late = !busy.rested && now.saturating_duration_since(busy.since) > READ_DEADLINE;
        busy.rested |= late;
        late.then(|| (busy.index, busy.name.clone(), busy.since))
    });
    if let Some((index, name, asked)) = late {
        rest(&mut shared, index, name, asked, now, false);
    }
    Values {
        values: shared.values.clone(),
        stalled: std::mem::take(&mut shared.stalled),
        changed: HANDED
            .with_borrow(|handed| handed.as_ref().is_some_and(|given| given.0 != shared.gpus)),
    }
}

pub fn read_one(index: u32, reading: Reading) -> io::Result<i32> {
    let asked = ask(&[(index, reading)])
        .ok_or_else(|| io::Error::other("the NVIDIA library is not loaded"))?;
    take(Some(asked), Instant::now() + READ_DEADLINE)
        .get(index, reading)
        .map(|(value, _)| value)
        .ok_or_else(|| io::Error::other("the graphics card gave no value in time"))
}

fn rest(shared: &mut Shared, index: u32, name: String, asked: Instant, now: Instant, short: bool) {
    let rest = Rest::after(shared.resting.get(&index).copied(), asked, now, short);
    let pause = rest.until.saturating_duration_since(now);
    shared.resting.insert(index, rest);
    shared.values.retain(|(card, _), _| *card != index);
    shared.stalled.push((name, pause.as_secs().max(1)));
}

fn serve() {
    let mut nvml: Option<Nvml> = None;
    let mut cards: Vec<Card> = Vec::new();
    let (mut listed, mut done) = (0, 0);
    loop {
        let (list, round, close) = {
            let mut shared = lock();
            while shared.close.is_none() && shared.lists_asked == listed && shared.asked == done {
                shared = LINK.1.wait(shared).unwrap_or_else(PoisonError::into_inner);
            }
            let close = shared.close.take();
            if let Some(upto) = close {
                shared.gpus.clear();
                shared.values.clear();
                shared.resting.clear();
                shared.lists_done = shared.lists_done.max(upto);
                listed = listed.max(upto);
                LINK.1.notify_all();
            }
            (shared.lists_asked, shared.asked, close.is_some())
        };
        if close {
            cards.clear();
            nvml = None;
            continue;
        }
        if list != listed {
            lock().listing_since = Some(Instant::now());
            if nvml.is_none() {
                nvml = Nvml::load();
            }
            let found = nvml
                .as_ref()
                .and_then(list_cards)
                .filter(|found| !found.is_empty());
            if found.is_none() {
                nvml = None;
            }
            cards = found.unwrap_or_default();
            let gpus: Vec<Gpu> = cards.iter().map(|card| card.gpu.clone()).collect();
            let mut shared = lock();
            shared.listing_since = None;
            shared
                .values
                .retain(|(index, _), _| gpus.iter().any(|gpu| gpu.index == *index));
            shared.gpus = gpus;
            shared.lists_done = list;
            listed = list;
            LINK.1.notify_all();
        }
        if round != done {
            if let Some(nvml) = &nvml {
                read_round(nvml, &cards);
            }
            let mut shared = lock();
            shared.done = round;
            done = round;
            LINK.1.notify_all();
        }
    }
}

fn list_cards(nvml: &Nvml) -> Option<Vec<Card>> {
    let mut cards = Vec::new();
    let present = nvml.cards()?;
    let alone = present.len() == 1;
    for (index, handle, name) in present {
        let (mut readings, probe, started) = {
            let mut shared = lock();
            let now = Instant::now();
            let known = shared
                .gpus
                .iter()
                .find(|gpu| gpu.index == index && gpu.name == name)
                .map(|gpu| gpu.readings.clone())
                .unwrap_or_default();
            let resting = shared
                .resting
                .get(&index)
                .is_some_and(|rest| rest.full > now);
            let probe = !resting && known.len() < READINGS.len();
            if probe {
                shared.reading = Some(Busy {
                    index,
                    name: name.clone(),
                    since: now,
                    rested: false,
                });
            }
            (known, probe, now)
        };
        if probe {
            let memory = OnceCell::new();
            let found: Vec<Reading> = READINGS
                .into_iter()
                .filter(|reading| !readings.contains(reading))
                .filter(|reading| nvml.read(handle, *reading, &memory).is_ok())
                .collect();
            let took = started.elapsed();
            let mut shared = lock();
            let rested = shared.reading.take().is_some_and(|busy| busy.rested);
            if !rested && took > READ_DEADLINE {
                rest(
                    &mut shared,
                    index,
                    name.clone(),
                    started,
                    Instant::now(),
                    alone,
                );
            }
            readings.extend(found);
            readings.sort_unstable();
        }
        cards.push(Card {
            gpu: Gpu {
                index,
                name,
                readings,
            },
            handle,
        });
    }
    Some(cards)
}

fn read_round(nvml: &Nvml, cards: &[Card]) {
    for card in cards {
        let index = card.gpu.index;
        let (wanted, started) = {
            let mut shared = lock();
            let now = Instant::now();
            if shared
                .resting
                .get(&index)
                .is_some_and(|rest| rest.until > now)
            {
                shared.values.retain(|(card, _), _| *card != index);
                continue;
            }
            let wanted: Vec<Reading> = shared
                .wanted
                .iter()
                .filter(|(card, _)| *card == index)
                .map(|(_, reading)| *reading)
                .collect();
            if wanted.is_empty() {
                continue;
            }
            shared.reading = Some(Busy {
                index,
                name: card.gpu.name.clone(),
                since: now,
                rested: false,
            });
            (wanted, now)
        };
        let memory = OnceCell::new();
        let read: Vec<(Reading, io::Result<i32>)> = wanted
            .into_iter()
            .map(|reading| (reading, nvml.read(card.handle, reading, &memory)))
            .collect();
        let took = started.elapsed();
        let mut shared = lock();
        if shared.reading.take().is_some_and(|busy| busy.rested) {
            continue;
        }
        let at = Instant::now();
        if took > READ_DEADLINE {
            let name = card.gpu.name.clone();
            rest(&mut shared, index, name, started, at, cards.len() == 1);
            continue;
        }
        if let Some(rest) = shared.resting.get_mut(&index) {
            rest.in_time(started);
        }
        for (reading, value) in read {
            match value {
                Ok(value) => {
                    shared.values.insert((index, reading), (value, at));
                }
                Err(_) => {
                    shared.values.remove(&(index, reading));
                }
            }
        }
    }
}

impl Nvml {
    fn load() -> Option<Self> {
        // SAFETY: loading NVIDIA's library runs its initialisers, which is what
        // every program using NVML does. The signatures below are those of
        // nvml.h. Only the thread that loads it calls it.
        unsafe {
            let library = Library::new(LIBRARY_NAME).ok()?;
            let init: Init = *library.get(b"nvmlInit_v2\0").ok()?;
            let shutdown: Shutdown = *library.get(b"nvmlShutdown\0").ok()?;
            let get_count: GetCount = *library.get(b"nvmlDeviceGetCount_v2\0").ok()?;
            let get_handle: GetHandle = *library.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let get_name: GetName = *library.get(b"nvmlDeviceGetName\0").ok()?;
            let get_temperature: GetTemperature =
                *library.get(b"nvmlDeviceGetTemperature\0").ok()?;
            let get_utilization = library
                .get::<GetUtilization>(b"nvmlDeviceGetUtilizationRates\0")
                .ok()
                .map(|function| *function);
            let get_fan_speed = library
                .get::<GetNumber>(b"nvmlDeviceGetFanSpeed\0")
                .ok()
                .map(|function| *function);
            let get_power_usage = library
                .get::<GetNumber>(b"nvmlDeviceGetPowerUsage\0")
                .ok()
                .map(|function| *function);
            let get_clock = library
                .get::<GetClock>(b"nvmlDeviceGetClockInfo\0")
                .ok()
                .map(|function| *function);
            let get_memory = library
                .get::<GetMemory>(b"nvmlDeviceGetMemoryInfo\0")
                .ok()
                .map(|function| *function);
            if init() != SUCCESS {
                return None;
            }
            Some(Self {
                shutdown,
                get_count,
                get_handle,
                get_name,
                get_temperature,
                get_utilization,
                get_fan_speed,
                get_power_usage,
                get_clock,
                get_memory,
                _library: library,
            })
        }
    }

    fn cards(&self) -> Option<Vec<(u32, Handle, String)>> {
        let mut count: c_uint = 0;
        // SAFETY: the library is loaded and initialised while `self` lives;
        // every pointer passed is to a live value of the type nvml.h states.
        if unsafe { (self.get_count)(&mut count) } != SUCCESS {
            return None;
        }
        let mut cards = Vec::new();
        for index in 0..count {
            let mut handle: Handle = std::ptr::null_mut();
            // SAFETY: as above; `handle` is written by the call.
            if unsafe { (self.get_handle)(index, &mut handle) } != SUCCESS {
                continue;
            }
            let mut buffer = [0 as c_char; NAME_BUFFER_LEN];
            // SAFETY: as above; the buffer holds NAME_BUFFER_LEN bytes, and its
            // last byte is set to 0 before it is read as a C string.
            let name = unsafe {
                if (self.get_name)(handle, buffer.as_mut_ptr(), NAME_BUFFER_LEN as c_uint)
                    == SUCCESS
                {
                    buffer[NAME_BUFFER_LEN - 1] = 0;
                    Some(
                        CStr::from_ptr(buffer.as_ptr())
                            .to_string_lossy()
                            .into_owned(),
                    )
                } else {
                    None
                }
            };
            cards.push((index, handle, name.unwrap_or_else(|| unnamed(index))));
        }
        Some(cards)
    }

    fn read(
        &self,
        handle: Handle,
        reading: Reading,
        memory: &OnceCell<(c_int, Memory)>,
    ) -> io::Result<i32> {
        let missing = || io::Error::other("this NVIDIA library cannot report that");
        let mut number: c_uint = 0;
        // SAFETY: the handle came from this library instance, which `self`
        // keeps loaded and initialised; every pointer passed is to a live
        // value of the type nvml.h states for the call.
        let (result, hundredths) = unsafe {
            match reading {
                Reading::Temperature => {
                    let result = (self.get_temperature)(handle, TEMPERATURE_GPU, &mut number);
                    (result, number.min(300) * 100)
                }
                Reading::Load => {
                    let function = self.get_utilization.ok_or_else(missing)?;
                    let mut utilization = Utilization::default();
                    let result = function(handle, &mut utilization);
                    (result, utilization.gpu.min(100) * 100)
                }
                Reading::Fan => {
                    let function = self.get_fan_speed.ok_or_else(missing)?;
                    let result = function(handle, &mut number);
                    (result, number.min(200) * 100)
                }
                Reading::Power => {
                    let function = self.get_power_usage.ok_or_else(missing)?;
                    let result = function(handle, &mut number);
                    (result, number.min(10_000_000) / 10)
                }
                Reading::CoreClock | Reading::MemoryClock => {
                    let function = self.get_clock.ok_or_else(missing)?;
                    let clock = if reading == Reading::CoreClock {
                        CLOCK_GRAPHICS
                    } else {
                        CLOCK_MEMORY
                    };
                    let result = function(handle, clock, &mut number);
                    (result, number.min(1_000_000) * 100)
                }
                Reading::MemoryUsed | Reading::MemoryTotal => {
                    let function = self.get_memory.ok_or_else(missing)?;
                    let (result, memory) = *memory.get_or_init(|| {
                        let mut memory = Memory::default();
                        (function(handle, &mut memory), memory)
                    });
                    let bytes = if reading == Reading::MemoryUsed {
                        memory.used
                    } else {
                        memory.total
                    };
                    let hundredths = (bytes.min(1 << 40) * 100 / MEGABYTE) as c_uint;
                    (result, hundredths)
                }
            }
        };
        if result != SUCCESS {
            return Err(io::Error::other(format!(
                "the NVIDIA library reported error {result}"
            )));
        }
        Ok(hundredths as i32)
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: the library is still loaded (it is dropped after this) and
        // was initialised when this value was created.
        unsafe { (self.shutdown)() };
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    #[test]
    fn every_service_hears_of_a_late_card_and_none_closes_the_driver_for_another() {
        let _ = STARTED.set(true);
        let step = Barrier::new(3);
        let hears = || {
            assert!(list(Duration::ZERO).gpus().is_empty());
            assert!(!take(None, Instant::now()).changed);
            step.wait();
            step.wait();
            assert!(take(None, Instant::now()).changed);
            assert_eq!(list(Duration::ZERO).gpus().len(), 1);
            assert!(!take(None, Instant::now()).changed);
        };
        thread::scope(|scope| {
            scope.spawn(|| {
                hears();
                close();
                step.wait();
            });
            scope.spawn(|| {
                hears();
                step.wait();
                assert!(lock().close.is_none());
                close();
                assert!(lock().close.is_some());
            });
            step.wait();
            lock().gpus = vec![Gpu {
                index: 0,
                name: unnamed(0),
                readings: Vec::new(),
            }];
            step.wait();
            step.wait();
        });
    }

    const SECOND: Duration = Duration::from_secs(1);
    const SLOW: Duration = Duration::from_millis(700);

    #[test]
    fn a_card_slow_once_a_minute_at_most_rests_shortly() {
        let start = Instant::now();
        let first = Rest::after(None, start, start + SLOW, true);
        assert_eq!(first.until, start + SLOW + SHORT_REST);
        assert_eq!(first.full, start + SLOW + rest_for(1));
        let silent = Rest::after(None, start, start + SECOND, false);
        assert_eq!(silent.until, start + SECOND + rest_for(1));
        let mut early = first;
        early.in_time(first.until);
        let next = Rest::after(Some(early), first.full, first.full + SLOW, true);
        assert_eq!(next.timeouts, 2);

        let mut rest = first;
        for (asked, short) in [(60, false), (130, false), (201, true)] {
            let asked = start + Duration::from_secs(asked);
            rest.in_time(asked - SECOND);
            rest = Rest::after(Some(rest), asked, asked + SLOW, true);
            assert_eq!(rest.timeouts, 1);
            assert_eq!(rest.until < rest.full, short);
        }

        let mut worse = Rest::after(Some(rest), rest.until, rest.until + SLOW, true);
        assert_eq!((worse.until, worse.full), (rest.full, rest.full));
        for timeouts in 2..=4 {
            let asked = worse.full + QUIET;
            worse = Rest::after(Some(worse), asked, asked + SLOW, true);
            assert_eq!(worse.timeouts, timeouts);
            assert_eq!(worse.until, asked + SLOW + rest_for(timeouts));
        }
    }

    #[test]
    fn the_short_rest_loses_no_reading_and_costs_one_slow_answer_at_most() {
        let start = Instant::now();
        let watch = |slow: u32, short: bool| {
            let (mut rest, mut held, mut late): (Option<Rest>, _, _) = (None, false, 0);
            let shown: Vec<bool> = (0..60)
                .map(|second| {
                    let now = start + SECOND * second;
                    if rest.is_some_and(|rest| rest.until > now) {
                        held = false;
                    } else if second < 14 && (slow >> second) & 1 == 1 {
                        rest = Some(Rest::after(rest, now, now + SLOW, short));
                        late += 1;
                        return std::mem::take(&mut held);
                    } else {
                        if let Some(rest) = &mut rest {
                            rest.in_time(now);
                        }
                        held = true;
                    }
                    held
                })
                .collect();
            (shown, late)
        };
        for slow in 0..1 << 14 {
            let ((before, late_before), (after, late_after)) =
                (watch(slow, false), watch(slow, true));
            assert!(
                before
                    .iter()
                    .zip(&after)
                    .all(|(before, after)| !before || *after)
            );
            assert!(late_after <= late_before + 1);
        }
        let missing = |short| watch(2, short).0.iter().filter(|shown| !**shown).count();
        assert_eq!((missing(false), missing(true)), (10, 1));
    }

    #[test]
    fn one_round_asks_for_a_cards_memory_once() {
        static ASKED: AtomicU32 = AtomicU32::new(0);
        extern "C" fn nothing() -> c_int {
            SUCCESS
        }
        extern "C" fn count(_: *mut c_uint) -> c_int {
            1
        }
        extern "C" fn handle(_: c_uint, _: *mut Handle) -> c_int {
            1
        }
        extern "C" fn name(_: Handle, _: *mut c_char, _: c_uint) -> c_int {
            1
        }
        extern "C" fn temperature(_: Handle, _: c_int, _: *mut c_uint) -> c_int {
            1
        }
        unsafe extern "C" fn memory(_: Handle, memory: *mut Memory) -> c_int {
            ASKED.fetch_add(1, Ordering::Relaxed);
            // SAFETY: `Nvml::read` passes a pointer to a live `Memory`.
            unsafe {
                (*memory).total = 32 * 1024 * MEGABYTE;
                (*memory).used = 3 * MEGABYTE / 2;
            }
            SUCCESS
        }
        let nvml = Nvml {
            shutdown: nothing,
            get_count: count,
            get_handle: handle,
            get_name: name,
            get_temperature: temperature,
            get_utilization: None,
            get_fan_speed: None,
            get_power_usage: None,
            get_clock: None,
            get_memory: Some(memory),
            _library: libloading::os::unix::Library::this().into(),
        };
        for round in 1..=2 {
            let answer = OnceCell::new();
            let read = |reading| nvml.read(std::ptr::null_mut(), reading, &answer).unwrap();
            assert_eq!(read(Reading::MemoryUsed), 150);
            assert_eq!(read(Reading::MemoryTotal), 3_276_800);
            assert_eq!(ASKED.load(Ordering::Relaxed), round);
        }
    }
}
