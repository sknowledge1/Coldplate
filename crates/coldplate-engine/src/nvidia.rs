use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fmt;
use std::io;
use std::rc::Rc;

use coldplate_ipc::i18n::trf;
use libloading::Library;

const LIBRARY_NAME: &str = "libnvidia-ml.so.1";
const SUCCESS: c_int = 0;
const TEMPERATURE_GPU: c_int = 0;
const NAME_BUFFER_LEN: usize = 96;

type Handle = *mut c_void;
type Shutdown = unsafe extern "C" fn() -> c_int;
type GetTemperature = unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int;
type GetNumber = unsafe extern "C" fn(Handle, *mut c_uint) -> c_int;
type GetUtilization = unsafe extern "C" fn(Handle, *mut Utilization) -> c_int;
type GetClock = unsafe extern "C" fn(Handle, c_int, *mut c_uint) -> c_int;
type GetMemory = unsafe extern "C" fn(Handle, *mut Memory) -> c_int;
const CLOCK_GRAPHICS: c_int = 0;
const CLOCK_MEMORY: c_int = 2;
const MEGABYTE: u64 = 1024 * 1024;

#[repr(C)]
#[derive(Default)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

pub struct Nvml {
    shutdown: Shutdown,
    get_temperature: GetTemperature,
    get_utilization: Option<GetUtilization>,
    get_fan_speed: Option<GetNumber>,
    get_power_usage: Option<GetNumber>,
    get_clock: Option<GetClock>,
    get_memory: Option<GetMemory>,
    _library: Library,
}

impl fmt::Debug for Nvml {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Nvml").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct Gpu {
    pub index: u32,
    pub name: String,
    handle: Handle,
    nvml: Rc<Nvml>,
}

pub fn gpus() -> Vec<Gpu> {
    load().unwrap_or_default()
}

fn load() -> Option<Vec<Gpu>> {
    // SAFETY: loading NVIDIA's library runs its initialisers, which is what
    // every program using NVML does. The signatures below are those of
    // nvml.h; each function is called with valid pointers of the stated type.
    unsafe {
        let library = Library::new(LIBRARY_NAME).ok()?;
        let init: unsafe extern "C" fn() -> c_int = *library.get(b"nvmlInit_v2\0").ok()?;
        let shutdown: Shutdown = *library.get(b"nvmlShutdown\0").ok()?;
        let get_count: unsafe extern "C" fn(*mut c_uint) -> c_int =
            *library.get(b"nvmlDeviceGetCount_v2\0").ok()?;
        let get_handle: unsafe extern "C" fn(c_uint, *mut Handle) -> c_int =
            *library.get(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
        let get_name: unsafe extern "C" fn(Handle, *mut c_char, c_uint) -> c_int =
            *library.get(b"nvmlDeviceGetName\0").ok()?;
        let get_temperature: GetTemperature = *library.get(b"nvmlDeviceGetTemperature\0").ok()?;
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
        let nvml = Rc::new(Nvml {
            shutdown,
            get_temperature,
            get_utilization,
            get_fan_speed,
            get_power_usage,
            get_clock,
            get_memory,
            _library: library,
        });

        let mut count: c_uint = 0;
        if get_count(&mut count) != SUCCESS {
            return None;
        }
        let mut gpus = Vec::new();
        for index in 0..count {
            let mut handle: Handle = std::ptr::null_mut();
            if get_handle(index, &mut handle) != SUCCESS {
                continue;
            }
            let mut buffer = [0 as c_char; NAME_BUFFER_LEN];
            let name =
                if get_name(handle, buffer.as_mut_ptr(), NAME_BUFFER_LEN as c_uint) == SUCCESS {
                    buffer[NAME_BUFFER_LEN - 1] = 0;
                    CStr::from_ptr(buffer.as_ptr())
                        .to_string_lossy()
                        .into_owned()
                } else {
                    // i18n: what a graphics card is called that gives no name; {0} is its number
                    trf("NVIDIA GPU {0}", &[&index])
                };
            gpus.push(Gpu {
                index,
                name,
                handle,
                nvml: Rc::clone(&nvml),
            });
        }
        Some(gpus)
    }
}

impl Gpu {
    pub fn read(&self, reading: Reading) -> io::Result<i32> {
        let missing = || io::Error::other("this NVIDIA library cannot report that");
        let mut number: c_uint = 0;
        // SAFETY: the handle came from this library instance, which `nvml`
        // keeps loaded and initialised; every pointer passed is to a live
        // value of the type nvml.h states for the call.
        let (result, hundredths) = unsafe {
            match reading {
                Reading::Temperature => {
                    let result =
                        (self.nvml.get_temperature)(self.handle, TEMPERATURE_GPU, &mut number);
                    (result, number.min(300) * 100)
                }
                Reading::Load => {
                    let function = self.nvml.get_utilization.ok_or_else(missing)?;
                    let mut utilization = Utilization::default();
                    let result = function(self.handle, &mut utilization);
                    (result, utilization.gpu.min(100) * 100)
                }
                Reading::Fan => {
                    let function = self.nvml.get_fan_speed.ok_or_else(missing)?;
                    let result = function(self.handle, &mut number);
                    (result, number.min(200) * 100)
                }
                Reading::Power => {
                    let function = self.nvml.get_power_usage.ok_or_else(missing)?;
                    let result = function(self.handle, &mut number);
                    (result, number.min(10_000_000) / 10)
                }
                Reading::CoreClock | Reading::MemoryClock => {
                    let function = self.nvml.get_clock.ok_or_else(missing)?;
                    let clock = if reading == Reading::CoreClock {
                        CLOCK_GRAPHICS
                    } else {
                        CLOCK_MEMORY
                    };
                    let result = function(self.handle, clock, &mut number);
                    (result, number.min(1_000_000) * 100)
                }
                Reading::MemoryUsed | Reading::MemoryTotal => {
                    let function = self.nvml.get_memory.ok_or_else(missing)?;
                    let mut memory = Memory::default();
                    let result = function(self.handle, &mut memory);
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
